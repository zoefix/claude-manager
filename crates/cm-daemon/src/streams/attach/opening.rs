//! Before output flows: starting the account, waiting for a session that opens in the
//! background, and keeping what the client types meanwhile.

use bytes::Bytes;
use cm_proto::{
    ApiError, BootPhase, ErrorCode, Frame, FrameError, InstanceState, SetupState, StreamCommand,
    StreamEvent,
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
            InstanceState::Stopped | InstanceState::Stopping | InstanceState::Deleting => {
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
    mut ready: oneshot::Receiver<Result<(), ApiError>>,
    handle: &InstanceHandle,
    is_claude: bool,
    sink: &mut Sink,
    frames: &mut Frames,
    early: &mut EarlyInput,
) -> Result<(), Interrupted> {
    let mut status = handle.watch_status();
    let mut is_reported = false;
    loop {
        let is_setting_up = matches!(
            status.borrow_and_update().setup,
            Some(SetupState::Pending | SetupState::Running { .. } | SetupState::Failed { .. })
        );
        if is_claude && is_setting_up && !is_reported {
            is_reported = true;
            let phase = BootPhase::FirstTimeSetup;
            if send(sink, &StreamEvent::Progress { phase }).await.is_err() {
                return Err(Interrupted::ClientLeft);
            }
        }
        tokio::select! {
            opened = &mut ready => return match opened {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Interrupted::Failed(error)),
                Err(_) => Err(Interrupted::Failed(ApiError::internal(
                    "the session went away before it opened",
                ))),
            },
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
