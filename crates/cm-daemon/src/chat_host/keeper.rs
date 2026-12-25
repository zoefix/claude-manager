//! Keeps a held session: reads its program's output whether or not anyone watches, records it
//! and hands it to the viewer, and owns what counts the session for its account (the activity,
//! a sub-session's slot) until the program ends. A terminal viewer whose queue is full holds
//! up reading for at most [`PAUSE_LIMIT`]; then it is let go as `lagged`.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{ApiError, ChatHostRole, Notice, NoticeCode};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::lifecycle::Outcome;
use super::outbox::{Queued, TERMINAL_QUEUE_BYTES};
use super::output::Full;
use super::roles::BridgeFile;
use super::tap::SizePace;
use super::turns;
use crate::instance::OpenedSession;
use crate::runtime::{SessionInput, SessionIo, SessionOutput};
use crate::team::SubSessionGuard;

/// How long a full terminal viewer may keep the program from writing.
pub(crate) const PAUSE_LIMIT: Duration = Duration::from_secs(5);

/// The session a keeper keeps.
pub(crate) struct Kept {
    pub(crate) host: Arc<Host>,
    pub(crate) role: ChatHostRole,
    pub(crate) generation: u64,
    pub(crate) opened: OpenedSession,
    pub(crate) inputs: mpsc::Receiver<SessionInput>,
    pub(crate) stop: CancellationToken,
    pub(crate) bridge: Option<BridgeFile>,
    pub(crate) sub_session: Option<SubSessionGuard>,
}

pub(crate) async fn keep(kept: Kept) {
    let Kept {
        host,
        role,
        generation,
        opened,
        inputs,
        stop,
        bridge,
        sub_session,
    } = kept;
    let OpenedSession {
        info,
        io:
            SessionIo {
                input,
                mut output,
                terminate,
                ..
            },
        mut ending,
        activity,
        terminate_on_drop,
    } = opened;
    let forwarding = tokio::spawn(forward(
        Arc::clone(&host),
        role,
        generation,
        inputs,
        input,
        stop.clone(),
    ));
    let mut account = None;
    let mut is_stopping = false;
    let mut full: Option<(Full, Instant)> = None;
    let outcome = loop {
        if let Some((waiting, deadline)) = full.take() {
            tokio::select! {
                is_lagged = room(&waiting.queued, deadline) => if is_lagged {
                    host.lag(role, generation, waiting.viewer_id);
                },
                reason = &mut ending, if account.is_none() => {
                    account = Some(went_with_account(&host, role, generation, reason, info.instance, &terminate));
                    full = Some((waiting, deadline));
                }
                () = stop.cancelled(), if !is_stopping => {
                    is_stopping = true;
                    terminate.cancel();
                    full = Some((waiting, deadline));
                }
            }
            continue;
        }
        tokio::select! {
            message = output.recv() => match message {
                Some(SessionOutput::Stdout(bytes)) => match &bridge {
                    None => {
                        full = host
                            .terminal_output(generation, &bytes)
                            .map(|waiting| (waiting, Instant::now() + PAUSE_LIMIT));
                    }
                    Some(file) => record_lines(&host, generation, file, bytes).await,
                },
                Some(SessionOutput::Stderr(bytes)) => host.stderr(role, generation, bytes),
                Some(SessionOutput::Clipboard(write)) => host.clipboard(role, generation, write),
                Some(SessionOutput::Exit(status)) => break Outcome::Exited(status),
                None => break Outcome::Failed(ApiError::internal("the session ended without an exit status")),
            },
            reason = &mut ending, if account.is_none() => {
                account = Some(went_with_account(&host, role, generation, reason, info.instance, &terminate));
            }
            () = stop.cancelled(), if !is_stopping => {
                is_stopping = true;
                terminate.cancel();
            }
        }
    };
    // The account says why before it ends the program; with both there, the end may have been
    // taken first.
    if account.is_none()
        && let Ok(reason) = ending.try_recv()
    {
        account = Some(went_with_account(
            &host,
            role,
            generation,
            Ok(reason),
            info.instance,
            &terminate,
        ));
    }
    forwarding.abort();
    // The program is gone; the account and the task limit stop counting it.
    drop(terminate_on_drop);
    drop(activity);
    drop(sub_session);
    let account = account.flatten();
    tracing::info!(host = %host.id, session = %info.id, ?role, "held session ended");
    host.session_ended(role, generation, outcome, account);
}

/// The account stops: the viewer is told, and the program ends with it.
fn went_with_account(
    host: &Host,
    role: ChatHostRole,
    generation: u64,
    reason: Result<NoticeCode, tokio::sync::oneshot::error::RecvError>,
    instance: cm_model::InstanceId,
    terminate: &CancellationToken,
) -> Option<NoticeCode> {
    let reason = reason.ok()?;
    host.notice(role, generation, Notice::new(reason, Some(instance)));
    terminate.cancel();
    Some(reason)
}

/// Waits until the viewer's queue has room again, or it went; true once `deadline` passed.
async fn room(queued: &Queued, deadline: Instant) -> bool {
    loop {
        let drained = queued.drained.notified();
        if queued.bytes() < TERMINAL_QUEUE_BYTES || queued.is_closed() {
            return false;
        }
        tokio::select! {
            () = drained => {}
            () = tokio::time::sleep_until(deadline) => return true,
        }
    }
}

/// Appends the bridge's output to its log, off the async threads, and reads what the
/// finished lines say about the conversation's work.
async fn record_lines(host: &Host, generation: u64, file: &BridgeFile, bytes: Bytes) {
    let file = file.clone();
    let provider = host.provider;
    let appended = tokio::task::spawn_blocking(move || {
        let mut log = file.lock();
        let log = log.as_mut()?;
        Some(log.append(&bytes).map(|lines| {
            let effects = turns::effects(provider, &lines.bytes);
            (lines, (log.first(), log.next()), effects)
        }))
    })
    .await;
    match appended {
        Ok(Some(Ok((lines, kept, effects)))) => host.bridge_lines(generation, lines, kept, effects),
        Ok(Some(Err(error))) => {
            tracing::warn!(host = %host.id, error = %crate::errors::Chain(&error), "could not keep the bridge's lines");
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(host = %host.id, error = %crate::errors::Chain(&error), "could not keep the bridge's lines");
        }
    }
}

/// Hands the viewers' input to the program; a resize is recorded in order with the output.
async fn forward(
    host: Arc<Host>,
    role: ChatHostRole,
    generation: u64,
    mut inputs: mpsc::Receiver<SessionInput>,
    session: mpsc::Sender<SessionInput>,
    stop: CancellationToken,
) {
    // A terminal the daemon reads resizes less (stage2.md, 畫面信任 2), and takes the size of
    // the window or of the phone that has it (`fit.rs`).
    let mut pace = (role == ChatHostRole::Terminal && host.tap.is_followed())
        .then(|| host.size_pace(generation));
    loop {
        if let Some(pace) = &mut pace {
            pace.take_ask();
        }
        // The window took the size back: what it types next goes at that size.
        let is_urgent = pace.as_ref().is_some_and(SizePace::is_urgent);
        let message = tokio::select! {
            biased;
            () = stop.cancelled() => None,
            size = paced(&mut pace) => Some(SessionInput::Resize(size)),
            message = inputs.recv(), if !is_urgent => match (message, &pace) {
                (Some(SessionInput::Resize(size)), Some(_)) => {
                    host.window_resized(size);
                    continue;
                }
                (message, _) => message,
            },
        };
        let Some(message) = message else {
            break;
        };
        let message = match message {
            SessionInput::Resize(size) if role == ChatHostRole::Terminal => {
                let resized = host.resize(generation, size);
                if let Some(pace) = &mut pace {
                    pace.applied(resized.unwrap_or(size));
                }
                match resized {
                    Some(size) => SessionInput::Resize(size),
                    None => continue,
                }
            }
            other => other,
        };
        if session.send(message).await.is_err() {
            break;
        }
    }
}

async fn paced(pace: &mut Option<SizePace>) -> cm_proto::TtySize {
    match pace {
        Some(pace) => pace.due().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ChatHostEndedBy;

    use super::*;
    use crate::chat_host::outbox::{Item, Outbox};
    use crate::chat_host::tap::fixture;

    #[tokio::test]
    async fn why_the_account_stopped_is_not_lost_when_the_program_ended_with_it() {
        // Which of the two is taken first is left to chance.
        for _ in 0..32 {
            let held = fixture::host();
            let host = Arc::clone(&held.host);
            let why = NoticeCode::DaemonStopping;
            let (_, inputs) = mpsc::channel(1);
            keep(Kept {
                role: ChatHostRole::Terminal,
                generation: fixture::terminal(&host, 80, 24),
                opened: OpenedSession::ended_with_its_account(host.instance, why),
                host,
                inputs,
                stop: CancellationToken::new(),
                bridge: None,
                sub_session: None,
            })
            .await;
            let ended = held.host.lock().ended;
            assert_eq!(ended, Some(ChatHostEndedBy::DaemonRestarted));
        }
    }

    /// A queue the writer never gets to.
    fn full() -> (Arc<Queued>, mpsc::UnboundedReceiver<Item>) {
        let (outbox, items) = Outbox::new();
        outbox.push(Item::Data(Bytes::from(vec![0; TERMINAL_QUEUE_BYTES])));
        (outbox.queued(), items)
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_queue_holds_reading_up_until_its_deadline() {
        let (queued, _items) = full();
        let started = Instant::now();
        assert!(room(&queued, started + PAUSE_LIMIT).await, "it lagged");
        assert_eq!(started.elapsed(), PAUSE_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn reading_goes_on_once_the_viewer_caught_up_or_went() {
        for is_gone in [false, true] {
            let (queued, _items) = full();
            let started = Instant::now();
            let waiting = Arc::clone(&queued);
            let writer = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if is_gone {
                    waiting.close();
                } else {
                    waiting.sent(TERMINAL_QUEUE_BYTES);
                }
            });
            assert!(!room(&queued, started + PAUSE_LIMIT).await);
            assert_eq!(started.elapsed(), Duration::from_secs(1));
            writer.await.unwrap();
        }
    }
}
