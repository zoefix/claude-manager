//! One terminal session per handle, in an account or on a registered SSH server. Output goes
//! to the window as ArrayBuffers, which the window acknowledges once parsed (see `flow` for
//! how much may be on its way).
//!
//! Every message costs the app's main thread a script evaluation (and, for larger ones, a
//! fetch), so output that arrives in a burst goes out together: a flood becomes a few large
//! messages per frame instead of one per chunk, and the interface stays responsive.
//!
//! A session the daemon holds for a chat host (`docs/daemon-chat/hosting.md`) ends only when
//! the window closes it: a reloaded page or a quitting app just disconnects, and a detach
//! leaves it on purpose.

mod batch;
mod clipboard;
pub(crate) mod image;

use std::time::Duration;

use bytes::Bytes;
use cm_client::{ConnectOptions, HeldEvent, HeldSession, Session, SessionControl};
use cm_proto::{
    ApiError, AttachChatHost, AttachTerminal, ChatHostRole, OpenSshTerminal, Program, StreamEvent,
};
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use self::batch::{BATCH_WINDOW, EventSource, gather};
use super::flow::{Credit, Traffic};
use super::{Departure, Leave, Registry, send_bytes, send_json};

/// Sessions the window may have open at once.
const MAX_SESSIONS: usize = 64;

pub(crate) enum Input {
    Data(Bytes),
    Image(image::Request),
    CheckImage(oneshot::Sender<Result<(), ApiError>>),
    Resize {
        cols: u16,
        rows: u16,
    },
    /// The size of the last `Resize` back from a phone that has a held chat's terminal.
    TakeSize,
    /// The window rendered this many more bytes.
    Ack(u32),
}

/// What a terminal attaches to.
pub(crate) enum Target {
    /// A new session in an account; held for a chat host when its `host` says so.
    Account(Box<AttachTerminal>),
    /// A session held for a chat host, again.
    Held(AttachChatHost),
    /// A login shell on a registered SSH server; images can't be pasted into it.
    SshServer(OpenSshTerminal),
}

pub(crate) struct Terminals(Registry<Input>);

impl Terminals {
    pub(crate) fn new() -> Self {
        Self(Registry::new(MAX_SESSIONS))
    }

    pub(crate) fn open(
        &self,
        owner: &str,
        options: ConnectOptions,
        target: Target,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<u32, ApiError> {
        self.0.open(owner, |inputs, departure| {
            run(options, target, channel, inputs, departure)
        })
    }

    pub(crate) async fn send(
        &self,
        owner: &str,
        handle: u32,
        input: Input,
    ) -> Result<(), ApiError> {
        self.0.send(owner, handle, input).await
    }

    pub(crate) async fn check_image(&self, owner: &str, handle: u32) -> Result<(), ApiError> {
        let (checked, result) = oneshot::channel();
        let check = async {
            self.send(owner, handle, Input::CheckImage(checked)).await?;
            result.await.map_err(|_| ApiError::disconnected())?
        };
        tokio::time::timeout(Duration::from_secs(3), check)
            .await
            .map_err(|_| ApiError::disconnected())?
    }

    /// Detaches, which ends the session's program; with `Leave::Detach`, a held session's
    /// program goes on.
    pub(crate) fn close(&self, owner: &str, handle: u32, leave: Leave) {
        self.0.close(owner, handle, leave);
    }

    pub(crate) fn close_owned_by(&self, owner: &str) -> usize {
        self.0.close_owned_by(owner)
    }
}

/// A session's stream, plain or held.
enum Source {
    Plain(Session),
    Held(HeldSession),
}

impl Source {
    fn control(&self) -> SessionControl {
        match self {
            Self::Plain(session) => session.control(),
            Self::Held(session) => session.control(),
        }
    }

    fn is_held(&self) -> bool {
        matches!(self, Self::Held(_))
    }
}

impl EventSource for Source {
    async fn next_event(&mut self) -> Option<HeldEvent> {
        match self {
            Self::Plain(session) => session.next_event().await.map(HeldEvent::from),
            Self::Held(session) => session.next_event().await,
        }
    }
}

async fn run(
    options: ConnectOptions,
    target: Target,
    channel: Channel<InvokeResponseBody>,
    inputs: mpsc::Receiver<Input>,
    departure: Departure,
) {
    // Checks that fail before the session starts (such as an unshared folder or an untrusted
    // host key) come back here.
    let (opened, accepts_images) = match target {
        Target::Account(params) => {
            let AttachTerminal { session, host } = *params;
            let accepts_images =
                session.tty.is_some() && matches!(&session.program, Program::Claude { .. });
            let opened = match host {
                Some(host) => cm_client::start_held(&options, session, host)
                    .await
                    .map(Source::Held),
                None => cm_client::attach(&options, session)
                    .await
                    .map(Source::Plain),
            };
            (opened, accepts_images)
        }
        Target::Held(params) => {
            let accepts_images = params.role == ChatHostRole::Terminal;
            let opened = cm_client::attach_chat_host(&options, params).await;
            (opened.map(Source::Held), accepts_images)
        }
        Target::SshServer(params) => (
            cm_client::attach_ssh_terminal(&options, params)
                .await
                .map(Source::Plain),
            false,
        ),
    };
    match opened {
        Ok(source) => pump(source, &channel, inputs, &departure, accepts_images).await,
        Err(error) => {
            send_json(&channel, &StreamEvent::Error(error));
        }
    }
}

async fn pump(
    mut source: Source,
    channel: &Channel<InvokeResponseBody>,
    mut inputs: mpsc::Receiver<Input>,
    departure: &Departure,
    accepts_images: bool,
) {
    let control = source.control();
    let mut credit = Credit::default();
    let mut traffic = Traffic::new();
    let mut last_output: Option<Instant> = None;
    // The event that ended a batch of output, handled next.
    let mut held: Option<Option<HeldEvent>> = None;
    let mut ready = false;
    let mut images = image::Pending::default();
    // How the window let go, when it did.
    let mut left = None;
    loop {
        let event = match held.take() {
            Some(event) => event,
            None => tokio::select! {
                input = inputs.recv() => {
                    match input {
                        // Failures to send show up as the session's own error event.
                        Some(Input::Data(bytes)) => { let _ = control.send_input(bytes).await; }
                        Some(Input::Image(request)) => {
                            if let Some((id, png)) = images.begin(request, ready && accepts_images)
                                && let Err(error) = control.paste_image(id, png).await
                            {
                                images.finish(id, Some(error));
                            }
                        }
                        Some(Input::CheckImage(checked)) => {
                            let result = if ready && accepts_images { Ok(()) } else {
                                Err(ApiError::invalid_request("images need a ready Claude terminal"))
                            };
                            let _ = checked.send(result);
                        }
                        Some(Input::Resize { cols, rows }) => { let _ = control.resize(cols, rows).await; }
                        Some(Input::TakeSize) => { let _ = control.take_size().await; }
                        Some(Input::Ack(bytes)) => credit.acknowledged(bytes),
                        None => {
                            left = Some(departure.leave());
                            break;
                        }
                    }
                    continue;
                }
                event = source.next_event(), if credit.has_room() => event,
                () = images.expired() => break,
            },
        };
        let (message, is_last) = match event {
            Some(HeldEvent::Stdout(bytes) | HeldEvent::Stderr(bytes)) => {
                // Output right behind the previous message is part of the same burst.
                let is_burst = last_output.is_some_and(|sent| sent.elapsed() < BATCH_WINDOW);
                let batch = gather(&mut source, &bytes, is_burst).await;
                held = batch.then;
                credit.sent(batch.output.len());
                traffic.sent(batch.output.len());
                if !send_bytes(channel, batch.output) {
                    break;
                }
                last_output = Some(Instant::now());
                continue;
            }
            Some(HeldEvent::Progress(phase)) => (StreamEvent::Progress { phase }, false),
            Some(HeldEvent::Ready) => {
                ready = true;
                (StreamEvent::Ready {}, false)
            }
            Some(HeldEvent::Replay(replay)) => (StreamEvent::Replay(replay), false),
            Some(HeldEvent::Resize(size)) => (StreamEvent::Resize(size), false),
            // A session attached again has no `ready`; it takes images once it is live.
            Some(HeldEvent::Live { next }) => {
                ready = true;
                (StreamEvent::Live { next }, false)
            }
            Some(HeldEvent::ImagePasted { id, error }) => {
                if !images.finish(id, error) {
                    break;
                }
                continue;
            }
            Some(HeldEvent::Notice(notice)) => (StreamEvent::Notice(notice), false),
            // Its `claude` ends: images wait for the next one, which is attached anew.
            Some(HeldEvent::Relaunching) => {
                ready = false;
                (StreamEvent::Relaunching {}, false)
            }
            // The window writes it through `clipboard_write`, which caps it like the daemon.
            Some(HeldEvent::Clipboard(text)) => (StreamEvent::Clipboard { text }, false),
            Some(HeldEvent::Detached(reason)) => (StreamEvent::Detached { reason }, true),
            Some(HeldEvent::Exit(status)) => (StreamEvent::Exit(status), true),
            Some(HeldEvent::Failed(error)) => (StreamEvent::Error(error), true),
            None => (StreamEvent::Error(ApiError::disconnected()), true),
        };
        if !send_json(channel, &message) || is_last {
            break;
        }
    }
    drop(images);
    let farewell = farewell(source.is_held(), left);
    let said = async {
        match farewell {
            Some(Farewell::Close) => control.close().await,
            Some(Farewell::Detach) => control.detach().await,
            None => Ok(()),
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), said).await;
    traffic.report(&credit);
}

/// What the shell tells the daemon as it lets go of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Farewell {
    Close,
    Detach,
}

/// A plain session always ends with its stream. A held one ends only when the window
/// closed it; otherwise its program goes on, and only a detach says so on purpose.
fn farewell(is_held: bool, left: Option<Leave>) -> Option<Farewell> {
    match (is_held, left) {
        (false, _) | (true, Some(Leave::Close)) => Some(Farewell::Close),
        (true, Some(Leave::Detach)) => Some(Farewell::Detach),
        (true, Some(Leave::Gone) | None) => None,
    }
}

#[cfg(test)]
mod tests;
