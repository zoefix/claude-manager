//! Starting a held session from `terminal.attach` with `host`: the role is reserved and the
//! account started as for any session, but in a task of the host's, so that the client
//! leaving meanwhile leaves the start going. The client watches from the beginning.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    ApiError, BootPhase, ChatHostRole, ChatHostWait, ErrorCode, InstanceState, NoticeCode,
    SessionKind, SetupState, TtySize,
};
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::keeper::{self, Kept};
use super::lifecycle::{NewLog, Outcome, Reservation, Reserved};
use super::line_log::LineLog;
use super::roles::BridgeFile;
use super::screen::TerminalSize;
use super::terminal_log::TerminalLog;
use super::watch::Watching;
use crate::chat::claims::reads_a_record;
use crate::chat::{KeptRecord, Records, records_of};
use crate::instance::{InstanceHandle, OpenedSession, SessionOpen};
use crate::runtime::SessionInput;
use crate::team::SubSessionGuard;

/// How often it is looked whether an account's conversations are in place: the end of their move
/// changes nothing in the status its handle shows.
const RECORDS_LOOK: Duration = Duration::from_millis(200);
/// How long after its account's Linux opened a conversation that goes on waits for this
/// computer's to be mounted there, which that Linux tries again by itself.
pub(crate) const MOUNT_WAIT: Duration = Duration::from_secs(20);
/// And how much longer one that this computer holds, so that each start the person asks for has a
/// chance of its own: that Linux tries again every few seconds.
const LAST_CHANCE: Duration = Duration::from_secs(6);
/// Why nothing was started then.
pub(crate) const NOT_MOUNTED: &str = "this computer's folder of conversations is not mounted in the account's Linux yet, whose own copy of this conversation may be an old one";

/// A checked `terminal.attach` for a host's role.
pub(crate) struct HeldStart {
    pub(crate) handle: InstanceHandle,
    pub(crate) open: SessionOpen,
    pub(crate) clipboard: bool,
    pub(crate) sub_session: Option<SubSessionGuard>,
    /// The record it goes on from, when its command line names one.
    pub(crate) record: Option<KeptRecord>,
}

/// A role the daemon opened for itself: its input, in order with any viewer's, and its end.
pub(crate) struct Owned {
    pub(crate) generation: u64,
    pub(crate) input: mpsc::Sender<SessionInput>,
    pub(crate) stop: CancellationToken,
}

/// Reserves `role` and starts its session; the viewer returned watches it from its start.
/// A host the daemon runs opens its roles itself.
pub(crate) fn start(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
    viewer_id: u64,
) -> Result<Watching, ApiError> {
    if host.lock().is_daemons() {
        return Err(ApiError::invalid_request(
            "the daemon runs this chat's programs itself",
        ));
    }
    let (reserved, opening) = prepare(host, role, start, Some(viewer_id))?;
    let watching = reserved
        .watching
        .ok_or_else(|| ApiError::internal("the session has no viewer"))?;
    tokio::spawn(open(opening));
    Ok(watching)
}

/// Reserves `role` of a host the daemon runs and starts its session, with nobody watching.
pub(crate) fn start_owned(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
) -> Result<Owned, ApiError> {
    if !host.lock().is_daemons() {
        return Err(ApiError::invalid_request("the app runs this chat"));
    }
    let (reserved, opening) = prepare(host, role, start, None)?;
    tokio::spawn(open(opening));
    Ok(Owned {
        generation: reserved.generation,
        input: reserved.input,
        stop: reserved.stop,
    })
}

struct ReservedRole {
    generation: u64,
    input: mpsc::Sender<SessionInput>,
    stop: CancellationToken,
    watching: Option<Watching>,
}

fn prepare(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
    viewer_id: Option<u64>,
) -> Result<(ReservedRole, Opening), ApiError> {
    let is_claude = start.open.kind == SessionKind::Claude;
    let log = match (role, &start.open.request.tty) {
        (ChatHostRole::Terminal, Some(tty)) => {
            let size = TtySize {
                cols: tty.cols,
                rows: tty.rows,
            };
            let size = TerminalSize::try_from(size)
                .map_err(|_| ApiError::invalid_request("invalid terminal size"))?;
            NewLog::Terminal(Box::new(TerminalLog::new(size)))
        }
        (ChatHostRole::Bridge, None) => NewLog::Bridge,
        _ => {
            return Err(ApiError::invalid_request(
                "a chat's terminal runs in a terminal, its bridge on pipes",
            ));
        }
    };
    let Reserved {
        generation,
        inputs,
        input,
        stop,
        bridge,
        watching,
    } = host.reserve(Reservation {
        role,
        log,
        clipboard: start.clipboard,
        accepts_images: role == ChatHostRole::Terminal && is_claude,
        viewer_id,
    })?;
    let reserved = ReservedRole {
        generation,
        input,
        stop: stop.clone(),
        watching,
    };
    let opening = Opening {
        host,
        role,
        generation,
        start,
        inputs,
        stop,
        bridge,
        is_claude,
    };
    Ok((reserved, opening))
}

struct Opening {
    host: Arc<Host>,
    role: ChatHostRole,
    generation: u64,
    start: HeldStart,
    inputs: mpsc::Receiver<SessionInput>,
    stop: CancellationToken,
    bridge: Option<BridgeFile>,
    is_claude: bool,
}

/// Why a session did not get to run.
enum Failure {
    Failed(ApiError),
    /// The account stopped before it could.
    AccountStopped,
    /// `close`, `chatHost.end`, or another session for the role.
    Stopped,
}

async fn open(opening: Opening) {
    let Opening {
        host,
        role,
        generation,
        start,
        inputs,
        stop,
        bridge,
        is_claude,
    } = opening;
    let HeldStart {
        handle,
        open,
        sub_session,
        record,
        ..
    } = start;
    let report = |phase| host.progress(role, generation, phase);
    let opening = async {
        if let Some(file) = &bridge {
            let folder = host.run_folder.join(format!("bridge-{generation}"));
            let log = tokio::task::spawn_blocking(move || LineLog::create(folder))
                .await
                .map_err(|_| {
                    Failure::Failed(ApiError::internal("could not keep the bridge's lines"))
                })?
                .map_err(|error| {
                    Failure::Failed(crate::errors::internal(
                        "could not keep the bridge's lines",
                        &error,
                    ))
                })?;
            *file.lock() = Some(log);
        }
        let may_start = !host.lock().is_rebuilding();
        boot(&handle, may_start, &report).await?;
        if reads_a_record(&open.request.program) {
            let told = |wait| host.waits_for(role, generation, wait);
            let is_there = records_in_place(&handle, record.as_ref(), &told).await;
            told(None);
            is_there?;
        }
        let mut opened = handle.open_session(open).await.map_err(Failure::Failed)?;
        if let Some(ready) = opened.io.ready.take() {
            wait_ready(ready, &handle, is_claude, &report).await?;
        }
        Ok::<OpenedSession, Failure>(opened)
    };
    let opened = tokio::select! {
        opened = opening => opened,
        () = stop.cancelled() => Err(Failure::Stopped),
    };
    let (error, account) = match opened {
        Ok(opened) => {
            if stop.is_cancelled() || !host.running(role, generation) {
                // Dropping the session ends it; whatever replaced it has the role now.
                drop(opened);
                host.session_ended(role, generation, Outcome::Failed(stopped()), None);
                return;
            }
            tracing::info!(host = %host.id, session = %opened.info.id, ?role, "held session opened");
            keeper::keep(Kept {
                host,
                role,
                generation,
                opened,
                inputs,
                stop,
                bridge,
                sub_session,
            })
            .await;
            return;
        }
        Err(Failure::Failed(error)) => (error, None),
        Err(Failure::AccountStopped) => (
            ApiError::new(
                ErrorCode::Cancelled,
                "the account stopped before the session could open",
            ),
            Some(NoticeCode::InstanceStopping),
        ),
        Err(Failure::Stopped) => (stopped(), None),
    };
    host.session_ended(role, generation, Outcome::Failed(error), account);
}

fn stopped() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "the session was stopped before it opened",
    )
}

/// Starts the account if needed and waits for it to run, reporting each phase. A session nobody
/// asked for, of a conversation the daemon takes up again by itself, starts none.
async fn boot(
    handle: &InstanceHandle,
    may_start: bool,
    report: &impl Fn(BootPhase),
) -> Result<(), Failure> {
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        if !may_start {
            return Err(Failure::Failed(ApiError::new(
                ErrorCode::InstanceNotRunning,
                "the account is not running",
            )));
        }
        handle.start(false).await.map_err(Failure::Failed)?;
    }
    let mut reported = None;
    loop {
        let state = status.borrow_and_update().state.clone();
        match state {
            InstanceState::Running => return Ok(()),
            InstanceState::Starting { phase } => {
                if reported != Some(phase) {
                    reported = Some(phase);
                    report(phase);
                }
            }
            InstanceState::Failed { error } => return Err(Failure::Failed(error)),
            InstanceState::Stopped
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {
                return Err(Failure::AccountStopped);
            }
        }
        if status.changed().await.is_err() {
            return Err(Failure::Failed(gone()));
        }
    }
}

/// Waits until the account's conversations are in place, saying what for. Before that its Claude
/// Code may go on from a part of one, and the rest would never come back into it: from its
/// beginning, while the account's own are still moved to this computer, or from an old copy on its
/// Linux's disk, while this computer's are not mounted there. The move always ends; who cannot
/// wait that long ends the host. For the mount it waits so long, and then goes on with what that
/// Linux has, unless this computer holds the conversation: nothing is started for that one.
async fn records_in_place(
    handle: &InstanceHandle,
    record: Option<&KeptRecord>,
    told: &impl Fn(Option<ChatHostWait>),
) -> Result<(), Failure> {
    let since = || {
        handle
            .with_status(|status| (status.state == InstanceState::Running).then_some(status.since))
    };
    let records = || {
        let account = handle.account().filter(|_| since().is_some());
        account.map(records_of).unwrap_or_default()
    };
    let first = records();
    if waits_for(first).is_none() {
        return Ok(());
    }
    tracing::info!(session = record.map(KeptRecord::session), records = ?first, "a conversation goes on once its account's are in place");
    let left = since().map_or(Duration::ZERO, |since| mount_wait(since, Timestamp::now()));
    let mut is_there = in_place(&records, Instant::now() + left, told).await;
    if !is_there {
        let is_held = match record {
            Some(record) => record.is_here().await,
            None => false,
        };
        // Else only that Linux may have it: its Claude Code looks for it as ever.
        is_there = !is_held || in_place(&records, Instant::now() + LAST_CHANCE, told).await;
    }
    if since().is_none() {
        return Err(Failure::AccountStopped);
    }
    if is_there {
        return Ok(());
    }
    tracing::warn!(
        session = record.map(KeptRecord::session),
        "a conversation is not gone on with: this computer's are not mounted in its account's Linux"
    );
    Err(Failure::Failed(ApiError::new(
        ErrorCode::ConversationsNotMounted,
        NOT_MOUNTED,
    )))
}

/// What is left of [`MOUNT_WAIT`] in a Linux that opened at `since`.
fn mount_wait(since: Timestamp, now: Timestamp) -> Duration {
    // Before it opened, as the clock was set back: as if it opened just now.
    let open_for = Duration::try_from(now.duration_since(since)).unwrap_or_default();
    MOUNT_WAIT.saturating_sub(open_for)
}

/// What a conversation whose account's are as `records` waits for before it goes on.
fn waits_for(records: Records) -> Option<ChatHostWait> {
    match records {
        Records::Moving => Some(ChatHostWait::ConversationsMoving),
        Records::Apart => Some(ChatHostWait::ConversationsNotMounted),
        Records::Joined | Records::Joining | Records::Own | Records::Unsaid => None,
    }
}

/// Waits while `records` are still moved and, until `bound`, not mounted: whether they are in
/// place then.
async fn in_place(
    records: &impl Fn() -> Records,
    bound: Instant,
    told: &impl Fn(Option<ChatHostWait>),
) -> bool {
    while let Some(wait) = waits_for(records()) {
        if wait == ChatHostWait::ConversationsNotMounted && Instant::now() >= bound {
            return false;
        }
        told(Some(wait));
        tokio::time::sleep(RECORDS_LOOK).await;
    }
    true
}

/// Waits for a session that opens in the background, reporting Claude Code's first-time setup.
async fn wait_ready(
    mut ready: oneshot::Receiver<Result<(), ApiError>>,
    handle: &InstanceHandle,
    is_claude: bool,
    report: &impl Fn(BootPhase),
) -> Result<(), Failure> {
    let mut status = handle.watch_status();
    let mut is_reported = false;
    loop {
        let is_setting_up = matches!(
            status.borrow_and_update().setup,
            Some(SetupState::Pending | SetupState::Running { .. } | SetupState::Failed { .. })
        );
        if is_claude && is_setting_up && !is_reported {
            is_reported = true;
            report(BootPhase::FirstTimeSetup);
        }
        tokio::select! {
            opened = &mut ready => return match opened {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Failure::Failed(error)),
                Err(_) => Err(Failure::Failed(ApiError::internal("the session went away before it opened"))),
            },
            changed = status.changed() => if changed.is_err() {
                return Err(Failure::Failed(gone()));
            },
        }
    }
}

fn gone() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "the account no longer exists")
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "opening_account_tests.rs"]
mod account_tests;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use jiff::SignedDuration;

    use super::Records::{Apart, Joined, Joining, Moving, Own, Unsaid};
    use super::*;

    const MOVED: ChatHostWait = ChatHostWait::ConversationsMoving;
    const MOUNTED: ChatHostWait = ChatHostWait::ConversationsNotMounted;

    /// How long one waits, `left` at most for the mount, whose account's conversations are as
    /// `steps` say, each from that second on; whether they are in place then, and what it said it
    /// waits for.
    async fn waited(
        left: Duration,
        steps: &[(u64, Records)],
    ) -> (Duration, bool, Vec<ChatHostWait>) {
        let began = Instant::now();
        let records = || {
            let second = began.elapsed().as_secs();
            let begun = steps.iter().take_while(|(from, _)| *from <= second);
            begun.last().map_or(Unsaid, |(_, records)| *records)
        };
        let said = Mutex::new(Vec::new());
        let told = |wait: Option<ChatHostWait>| said.lock().unwrap().extend(wait);
        let is_there = in_place(&records, began + left, &told).await;
        let mut said = said.into_inner().unwrap();
        said.dedup();
        (began.elapsed(), is_there, said)
    }

    #[tokio::test(start_paused = true)]
    async fn a_conversation_waits_for_the_whole_move_and_only_so_long_for_the_mount() {
        let seconds = Duration::from_secs;
        for records in [Joined, Joining, Own, Unsaid] {
            let at_once = (Duration::ZERO, true, Vec::new());
            assert_eq!(
                waited(MOUNT_WAIT, &[(0, records)]).await,
                at_once,
                "{records:?}"
            );
        }
        assert_eq!(
            waited(MOUNT_WAIT, &[(0, Moving), (3600, Joined)]).await,
            (seconds(3600), true, vec![MOVED])
        );
        assert_eq!(
            waited(MOUNT_WAIT, &[(0, Apart), (7, Joined)]).await,
            (seconds(7), true, vec![MOUNTED])
        );
        assert_eq!(
            waited(MOUNT_WAIT, &[(0, Apart)]).await,
            (MOUNT_WAIT, false, vec![MOUNTED])
        );
        // Mounted, what is still moved is waited for as ever.
        let mounted = [(0, Apart), (19, Moving), (90, Joined)];
        assert_eq!(
            waited(MOUNT_WAIT, &mounted).await,
            (seconds(90), true, vec![MOUNTED, MOVED])
        );
        // Lost again long after that Linux opened: no wait of its own.
        let lost = [(0, Moving), (60, Apart)];
        assert_eq!(
            waited(MOUNT_WAIT, &lost).await,
            (seconds(60), false, vec![MOVED])
        );
        let stopped = [(0, Apart), (2, Unsaid)];
        assert_eq!(
            waited(MOUNT_WAIT, &stopped).await,
            (seconds(2), true, vec![MOUNTED])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn where_the_mount_never_comes_only_the_first_waits_the_whole_time() {
        let opened = Timestamp::UNIX_EPOCH;
        let after = |seconds| mount_wait(opened, opened + SignedDuration::from_secs(seconds));
        assert_eq!(after(0), MOUNT_WAIT);
        assert_eq!(after(13), Duration::from_secs(7));
        for long in [20, 21, 86_400] {
            assert_eq!(after(long), Duration::ZERO, "{long}");
        }
        assert_eq!(after(-5), MOUNT_WAIT, "a clock set back");
        assert_eq!(
            waited(after(3600), &[(0, Apart)]).await,
            (Duration::ZERO, false, Vec::new())
        );
        // What is still moved keeps every one waiting.
        assert_eq!(
            waited(after(3600), &[(0, Moving), (30, Joined)]).await,
            (Duration::from_secs(30), true, vec![MOVED])
        );
    }
}
