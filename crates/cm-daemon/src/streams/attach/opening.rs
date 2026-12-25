//! Before output flows: starting the account, waiting for a session that opens in the
//! background and for what its program needs, and keeping what the client types meanwhile.

use std::pin::pin;

use bytes::Bytes;
use cm_proto::{
    ApiError, BootPhase, CodexSetup, ErrorCode, Frame, FrameError, InstanceState, InstanceStatus,
    SetupState, StreamCommand, StreamEvent,
};
use futures::StreamExt;
use tokio::sync::oneshot;

use super::{Frames, Interrupted, Sink, send};
use crate::instance::InstanceHandle;

/// Input typed while the account starts is kept up to this size, then replayed.
const MAX_EARLY_INPUT: usize = 64 * 1024;

/// Client input that arrived before the session existed.
#[derive(Default)]
pub(super) struct EarlyInput {
    pub(super) data: Vec<Bytes>,
    size: usize,
    pub(super) resize: Option<cm_proto::TtySize>,
    pub(super) is_eof: bool,
    pub(super) rejected_images: Vec<u32>,
}

impl EarlyInput {
    fn push(&mut self, bytes: Bytes) {
        if self.size + bytes.len() <= MAX_EARLY_INPUT {
            self.size += bytes.len();
            self.data.push(bytes);
        }
    }
}

/// Starts the account if needed and waits for it to run, reporting phases as they change.
pub(super) async fn bring_up(
    handle: &InstanceHandle,
    sink: &mut Sink,
    frames: &mut Frames,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        handle.start(false).await.map_err(Interrupted::Failed)?;
    }
    let mut reported = None;
    loop {
        let state = status.borrow_and_update().state.clone();
        match state {
            InstanceState::Running => return Ok(()),
            InstanceState::Starting { phase } => {
                if reported != Some(phase) {
                    reported = Some(phase);
                    if send(sink, &StreamEvent::Progress { phase }).await.is_err() {
                        return Err(Interrupted::ClientLeft);
                    }
                }
            }
            InstanceState::Failed { error } => return Err(Interrupted::Failed(error)),
            InstanceState::Stopped
            | InstanceState::Stopping
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => {
                return Err(Interrupted::Failed(ApiError::new(
                    ErrorCode::Cancelled,
                    "the account stopped before the session could open",
                )));
            }
        }
        tokio::select! {
            changed = status.changed() => if changed.is_err() {
                return Err(gone());
            },
            frame = frames.next() => keep_early(frame, early)?,
        }
    }
}

/// Waits for a session that opens in the background. A `claude` session waits for Claude
/// Code's first-time setup, which is reported as that phase.
pub(super) async fn await_ready(
    ready: oneshot::Receiver<Result<(), ApiError>>,
    handle: &InstanceHandle,
    is_claude: bool,
    sink: &mut Sink,
    frames: &mut Frames,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    let opened = async {
        ready
            .await
            .unwrap_or_else(|_| Err(ApiError::internal("the session went away before it opened")))
    };
    let is_setting_up = |status: &InstanceStatus| {
        let is_under_way = matches!(
            status.setup,
            Some(SetupState::Pending | SetupState::Running { .. } | SetupState::Failed { .. })
        );
        is_claude && is_under_way
    };
    until(opened, is_setting_up, handle, sink, frames, early).await
}

/// Waits until the account's Codex is `ready` for its own program: installed, which the first
/// time is reported as that phase, and its service up, or the program would start one of its own.
/// What is wrong with that service or with Codex's settings, the program itself says best.
pub(super) async fn await_codex(
    ready: impl Future<Output = Result<(), ApiError>>,
    handle: &InstanceHandle,
    sink: &mut Sink,
    frames: &mut Frames,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    let is_setting_up = |status: &InstanceStatus| {
        let setup = status.codex.as_ref().map(|codex| &codex.setup);
        matches!(
            setup,
            Some(CodexSetup::Waiting | CodexSetup::Installing { .. })
        )
    };
    match until(ready, is_setting_up, handle, sink, frames, early).await {
        Err(Interrupted::Failed(error))
            if matches!(
                error.code,
                ErrorCode::CodexServerFailed | ErrorCode::CodexSettingsBroken
            ) =>
        {
            tracing::info!(code = ?error.code, "codex opens in a terminal all the same");
            Ok(())
        }
        waited => waited,
    }
}

/// Waits for `ready`, keeping what the client types; that the account `is_setting_up` for it is
/// reported once.
async fn until(
    ready: impl Future<Output = Result<(), ApiError>>,
    is_setting_up: impl Fn(&InstanceStatus) -> bool,
    handle: &InstanceHandle,
    sink: &mut Sink,
    frames: &mut Frames,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    let mut ready = pin!(ready);
    let mut status = handle.watch_status();
    let mut is_reported = false;
    loop {
        let is_first_time = is_setting_up(&status.borrow_and_update());
        if is_first_time && !is_reported {
            is_reported = true;
            let phase = BootPhase::FirstTimeSetup;
            if send(sink, &StreamEvent::Progress { phase }).await.is_err() {
                return Err(Interrupted::ClientLeft);
            }
        }
        tokio::select! {
            ready = &mut ready => return ready.map_err(Interrupted::Failed),
            changed = status.changed() => if changed.is_err() {
                return Err(gone());
            },
            frame = frames.next() => keep_early(frame, early)?,
        }
    }
}

/// Keeps what the client sends before the session runs, to replay it then.
fn keep_early(
    frame: Option<Result<Frame, FrameError>>,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    match frame {
        Some(Ok(Frame::Data(bytes))) => early.push(bytes),
        Some(Ok(Frame::Control(json))) => match serde_json::from_slice::<StreamCommand>(&json) {
            Ok(StreamCommand::Resize(size)) => early.resize = Some(size),
            Ok(StreamCommand::Eof {}) => early.is_eof = true,
            // Nothing holds this session, so leaving ends it.
            Ok(StreamCommand::Close {} | StreamCommand::Detach {}) => {
                return Err(Interrupted::ClientLeft);
            }
            // Only a held chat's terminal has a size a phone could have taken.
            Ok(StreamCommand::Signal(_) | StreamCommand::TakeSize {}) => {}
            Ok(StreamCommand::PasteImage { id, .. }) => {
                if early.rejected_images.len() >= 8 {
                    return Err(Interrupted::ClientLeft);
                }
                early.rejected_images.push(id);
            }
            Err(_) => {
                tracing::debug!("ignoring an unreadable stream command");
            }
        },
        Some(Ok(Frame::Stderr(_)) | Err(_)) | None => return Err(Interrupted::ClientLeft),
    }
    Ok(())
}

fn gone() -> Interrupted {
    Interrupted::Failed(ApiError::new(
        ErrorCode::NotFound,
        "the account no longer exists",
    ))
}
