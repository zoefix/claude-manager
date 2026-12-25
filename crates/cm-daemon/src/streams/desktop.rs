//! `desktop.open`: a desktop app in an account's Linux (docs/claude-desktop.md): Claude
//! Desktop, or Google Chrome, the accounts' browser (docs/browser.md). Starts the account and
//! installs the app when needed, reporting both, then carries the display program's bytes both
//! ways without reading them. One of each app per account at a time: the app shows the windows
//! of the one that is open instead.

mod keyring;
mod link_gate;
mod relay;
mod sessions;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::DesktopButtons;
use cm_model::{Instance, Provider};
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, DesktopApp, DesktopAppOpened, DesktopInstallProgress, ErrorCode, Frame, FrameCodec,
    InstanceState, OpenDesktopApp, Response, StreamCommand, StreamEvent, provider,
};
use futures::StreamExt;
use futures::stream::{SplitSink, SplitStream};
use tokio::sync::{mpsc, watch};
use tokio_util::codec::Framed;

pub(crate) use self::keyring::forget as forget_keyring;
pub(crate) use self::keyring::is_well_formed as is_keyring_password;
use self::relay::{Diagnostics, Ended, Pending, WRITE_LIMIT};
use self::sessions::Claim;
pub(crate) use self::sessions::{DesktopSessions, Link, Shown, WaitingPage};
use super::send;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::instance::InstanceHandle;
use crate::resolve;
use crate::runtime::{Account, SessionInput, SessionIo};

type Sink = SplitSink<Framed<IpcStream, FrameCodec>, Frame>;
type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

/// How long a client that stopped reading gets to take the stream's last message.
const LAST_WORD_LIMIT: Duration = Duration::from_secs(5);
/// What the client may send before the app runs, passed on once it does.
const MAX_EARLY_BYTES: usize = 1024 * 1024;

/// The app's name in messages and logs.
fn name(app: DesktopApp) -> &'static str {
    match app {
        DesktopApp::Claude => "Claude Desktop",
        DesktopApp::Chrome => "Google Chrome",
    }
}

/// The Mac hides Claude Desktop's own window buttons behind its traffic lights; Windows'
/// frameless windows show them.
fn buttons() -> DesktopButtons {
    if cfg!(windows) {
        DesktopButtons::Default
    } else {
        DesktopButtons::Hidden
    }
}

struct Admitted {
    instance: Instance,
    app: DesktopApp,
    handle: InstanceHandle,
    _claim: Claim,
    /// This stream's links (sign-in returns, or web pages), taken when the app runs.
    links: Option<mpsc::Receiver<Link>>,
}

/// A running desktop app, and what keeps its account up meanwhile.
struct Opened {
    io: SessionIo,
    /// The account's activity guard, so the simulated runtime counts the session too.
    _hold: Option<Box<dyn Send>>,
}

/// What the client sent before the app ran.
#[derive(Default)]
struct Early {
    data: Vec<Bytes>,
    size: usize,
    is_eof: bool,
}

enum Interrupted {
    ClientLeft,
    TooMuch,
}

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: OpenDesktopApp,
) {
    let (mut sink, frames) = framed.split();
    let admitted = match admit(&daemon, &params.instance, params.app).await {
        Ok(admitted) => admitted,
        Err(error) => {
            tracing::debug!(app = %params.app, code = %error.code, "a desktop app was refused");
            let _ = send(&mut sink, &Response::new(id, Err(error))).await;
            return;
        }
    };
    let accepted = serde_json::to_value(DesktopAppOpened {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    run(&daemon, sink, frames, admitted).await;
}

/// Refused before anything starts: an unknown account, one without what the app is for, one whose
/// app is open, or one that may not start.
async fn admit(daemon: &Daemon, reference: &str, app: DesktopApp) -> Result<Admitted, ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    match app {
        DesktopApp::Claude => provider::require(&instance, Provider::Claude)?,
        DesktopApp::Chrome => {}
    }
    let (claim, links) = daemon.desktop.claim(instance.id, app).ok_or_else(|| {
        let error = ApiError::new(
            ErrorCode::Busy,
            format!("{} is already open for this account", name(app)),
        )
        .with_param("account", instance.command());
        match app {
            DesktopApp::Claude => error,
            DesktopApp::Chrome => error.with_param("app", app.as_str()),
        }
    })?;
    if handle.status().state != InstanceState::Running {
        // Starting it needs the sign-in; say so before the stream is accepted.
        daemon.auth.permit(&instance)?;
    }
    Ok(Admitted {
        instance,
        app,
        handle,
        _claim: claim,
        links: Some(links),
    })
}

async fn run(daemon: &Daemon, mut sink: Sink, mut frames: Frames, mut admitted: Admitted) {
    let mut early = Early::default();
    // Leaving meanwhile drops the opening; an installation goes on by itself.
    let opened = tokio::select! {
        opened = open(daemon, &admitted, &mut sink) => opened,
        interrupted = keep_early(&mut frames, &mut early) => match interrupted {
            Interrupted::ClientLeft => return,
            Interrupted::TooMuch => Err(ApiError::invalid_request(format!(
                "too much input before {} was ready",
                name(admitted.app)
            ))),
        },
        () = daemon.closing.cancelled() => Err(not_running(&admitted.instance)),
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) => {
            tracing::info!(instance = %admitted.instance.id, code = %error.code, "{} did not open", name(admitted.app));
            last_word(&mut sink, &StreamEvent::Error(error)).await;
            return;
        }
    };
    let links = admitted.links.take();
    relay_session(daemon, &admitted, sink, frames, opened, early, links).await;
}

/// Starts the account, installs the app when needed and opens its session, with the password
/// of the account's keyring in Linux as the first line: both apps keep their secrets there.
async fn open(daemon: &Daemon, admitted: &Admitted, sink: &mut Sink) -> Result<Opened, ApiError> {
    let instance = &admitted.instance;
    let app = admitted.app;
    // Before anything starts: a locked keychain is better found now than after a download.
    let password = keyring::password_line(&daemon.secrets, instance.id)
        .await
        .map_err(|error| match app {
            DesktopApp::Claude => error,
            DesktopApp::Chrome => error.with_param("app", app.as_str()),
        })?;
    bring_up(&admitted.handle, app, sink).await?;
    let hold = admitted
        .handle
        .hold()
        .await
        .ok()
        .map(|guard| Box::new(guard) as Box<dyn Send>);
    let account = admitted
        .handle
        .account()
        .cloned()
        .ok_or_else(|| not_running(instance))?;
    install(&account, app, sink).await?;
    let io = account.open_desktop(app, buttons()).await?;
    io.input
        .send(SessionInput::Data(Bytes::copy_from_slice(&password)))
        .await
        .map_err(|_| {
            let error = ApiError::new(
                ErrorCode::GuestUnreachable,
                format!("{} ended before it started", name(app)),
            )
            .with_param("account", instance.command());
            match app {
                DesktopApp::Claude => error,
                DesktopApp::Chrome => error.with_param("app", app.as_str()),
            }
        })?;
    Ok(Opened { io, _hold: hold })
}

/// Starts the account if needed and waits for it to run, reporting phases as they change.
async fn bring_up(
    handle: &InstanceHandle,
    app: DesktopApp,
    sink: &mut Sink,
) -> Result<(), ApiError> {
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        handle.start(false).await?;
    }
    let mut reported = None;
    loop {
        let state = status.borrow_and_update().state.clone();
        match state {
            InstanceState::Running => return Ok(()),
            InstanceState::Starting { phase } => {
                if reported != Some(phase) {
                    reported = Some(phase);
                    send(sink, &StreamEvent::Progress { phase })
                        .await
                        .map_err(|_| left())?;
                }
            }
            InstanceState::Failed { error } => return Err(error),
            InstanceState::Stopped
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {
                return Err(ApiError::new(
                    ErrorCode::Cancelled,
                    format!("the account stopped before {} could open", name(app)),
                ));
            }
        }
        if status.changed().await.is_err() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                "the account no longer exists",
            ));
        }
    }
}

/// Installs the app when needed, passing on how far the download is.
async fn install(account: &Account, app: DesktopApp, sink: &mut Sink) -> Result<(), ApiError> {
    let (progress, mut changes) = watch::channel(None::<DesktopInstallProgress>);
    let mut report = |found| {
        progress.send_replace(Some(found));
    };
    let preparing = account.prepare_desktop(app, &mut report);
    tokio::pin!(preparing);
    loop {
        tokio::select! {
            result = &mut preparing => return result,
            Ok(()) = changes.changed() => {
                let found = *changes.borrow_and_update();
                if let Some(found) = found {
                    send(sink, &StreamEvent::DesktopInstalling(found))
                        .await
                        .map_err(|_| left())?;
                }
            }
        }
    }
}

/// Keeps what the client sends before the app runs; resolves when it leaves.
async fn keep_early(frames: &mut Frames, early: &mut Early) -> Interrupted {
    loop {
        match frames.next().await {
            Some(Ok(Frame::Data(bytes))) => {
                early.size += bytes.len();
                if early.size > MAX_EARLY_BYTES {
                    return Interrupted::TooMuch;
                }
                early.data.push(bytes);
            }
            Some(Ok(Frame::Control(json))) => {
                match serde_json::from_slice::<StreamCommand>(&json) {
                    Ok(StreamCommand::Eof {}) => early.is_eof = true,
                    Ok(StreamCommand::Close {} | StreamCommand::Detach {}) => {
                        return Interrupted::ClientLeft;
                    }
                    Ok(_) | Err(_) => {}
                }
            }
            Some(Ok(Frame::Stderr(_)) | Err(_)) | None => return Interrupted::ClientLeft,
        }
    }
}

async fn relay_session(
    daemon: &Daemon,
    admitted: &Admitted,
    mut sink: Sink,
    mut frames: Frames,
    opened: Opened,
    early: Early,
    links: Option<mpsc::Receiver<Link>>,
) {
    let Opened { io, _hold } = opened;
    let SessionIo {
        input,
        mut output,
        terminate,
        ..
    } = io;
    // However the relay ends, the session ends with it; the app stops in Linux.
    let _end = terminate.drop_guard();
    let instance = &admitted.instance;
    let app = admitted.app;
    tracing::info!(instance = %instance.id, "{} opened", name(app));
    if send(&mut sink, &StreamEvent::Ready {}).await.is_err() {
        return;
    }
    daemon.desktop.running(instance.id, app);
    let (sent, received) = (AtomicU64::new(0), AtomicU64::new(0));
    let pending = Pending::new(early.data, early.is_eof);
    let mut diagnostics = Diagnostics::new(instance.id);
    let mut links = relay::Links { receiver: links };
    let ended = tokio::select! {
        biased;
        () = daemon.closing.cancelled() => None,
        ended = relay::to_linux(&mut frames, &input, pending, &sent, WRITE_LIMIT) => Some(ended),
        ended = relay::from_linux(&mut output, &mut sink, &mut diagnostics, &received, &mut links) => Some(ended),
    };
    let is_running = admitted.handle.status().state == InstanceState::Running;
    let last = match ended {
        Some(Ended::ClientLeft) => None,
        Some(Ended::GuestStuck) => {
            tracing::warn!(instance = %instance.id, "{}'s display program stopped taking input", name(app));
            Some(StreamEvent::Error(
                ApiError::new(
                    ErrorCode::GuestUnreachable,
                    format!("{} stopped taking input", name(app)),
                )
                .with_param("account", instance.command()),
            ))
        }
        Some(Ended::Exited(status)) if is_running => Some(StreamEvent::Exit(status)),
        // Linux going away ends the session too, sometimes before the account says so.
        Some(Ended::Exited(_)) | None => Some(StreamEvent::Error(not_running(instance))),
    };
    if let Some(last) = last {
        last_word(&mut sink, &last).await;
    }
    tracing::info!(
        instance = %instance.id,
        sent = sent.load(Ordering::Relaxed),
        received = received.load(Ordering::Relaxed),
        "{} closed",
        name(app)
    );
}

/// Never waited for longer: the stream's place has to come back.
async fn last_word(sink: &mut Sink, event: &StreamEvent) {
    let _ = tokio::time::timeout(LAST_WORD_LIMIT, send(sink, event)).await;
}

fn not_running(instance: &Instance) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", instance.command())
}

fn left() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "the client left")
}
