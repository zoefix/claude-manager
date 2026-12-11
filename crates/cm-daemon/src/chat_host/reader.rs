//! A viewer's input, as `terminal.attach` takes it: DATA, `resize`, `eof`, `signal` (only
//! without a terminal) and `pasteImage`, into the role's input queue. `takeSize` takes the
//! terminal's size back from a phone, before anything after it goes in. `close` ends the
//! program; `detach` and a closed connection only leave.

use cm_proto::{ApiError, Frame, StreamCommand, StreamEvent};
use std::sync::Arc;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use tokio::sync::{mpsc, oneshot};

use super::host::Host;
use super::outbox::{Item, Outbox};
use super::watch::Frames;
use crate::runtime::{SessionInput, image};
use crate::streams::attach::clipboard::LastInput;

/// Image pastes one viewer may have in progress.
const MAX_PASTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leaving {
    /// `close`: the program ends.
    Closed,
    /// `detach`, or the connection ended.
    Left,
}

/// What a viewer's input reaches.
pub(crate) struct Reading {
    pub(crate) input: mpsc::Sender<SessionInput>,
    pub(crate) typed: LastInput,
    pub(crate) replies: Outbox,
    pub(crate) is_tty: bool,
    pub(crate) accepts_images: bool,
    /// The host whose terminal this is; none for the bridge.
    pub(crate) sized: Option<Arc<Host>>,
}

pub(crate) async fn read_client(mut frames: Frames, reading: Reading) -> Leaving {
    let Reading {
        input,
        typed,
        replies,
        is_tty,
        accepts_images,
        sized,
    } = reading;
    let mut is_session_reading = true;
    let mut completions = FuturesUnordered::new();
    loop {
        let frame = tokio::select! {
            frame = frames.next() => match frame { Some(frame) => frame, None => return Leaving::Left },
            Some((id, error)) = completions.next(), if !completions.is_empty() => {
                replies.push(Item::Event(StreamEvent::ImagePasted { id, error }));
                continue;
            }
        };
        let message = match frame {
            Ok(Frame::Data(bytes)) => {
                typed.touch();
                SessionInput::Data(bytes)
            }
            Ok(Frame::Control(json)) => match serde_json::from_slice::<StreamCommand>(&json) {
                Ok(StreamCommand::Resize(size)) => SessionInput::Resize(size),
                Ok(StreamCommand::PasteImage { id, png_base64 }) => {
                    let result =
                        if accepts_images && is_session_reading && completions.len() < MAX_PASTES {
                            image::prepare(id, png_base64).await
                        } else {
                            Err(ApiError::invalid_request(
                                "images need a ready Claude terminal",
                            ))
                        };
                    match result {
                        Ok(image) => {
                            typed.touch();
                            let (completed, completion) =
                                oneshot::channel::<Result<(), ApiError>>();
                            completions.push(async move {
                                let error = completion
                                    .await
                                    .unwrap_or_else(|_| Err(ApiError::disconnected()))
                                    .err();
                                (id, error)
                            });
                            SessionInput::PasteImage { image, completed }
                        }
                        Err(error) => {
                            replies.push(Item::Event(StreamEvent::ImagePasted {
                                id,
                                error: Some(error),
                            }));
                            continue;
                        }
                    }
                }
                Ok(StreamCommand::Eof {}) => SessionInput::Eof,
                Ok(StreamCommand::Signal(signal)) if !is_tty && signal.is_forwardable() => {
                    SessionInput::Signal(signal)
                }
                Ok(StreamCommand::Signal(_)) => continue,
                Ok(StreamCommand::TakeSize {}) => {
                    if let Some(host) = &sized {
                        host.window_takes_size();
                    }
                    continue;
                }
                Ok(StreamCommand::Close {}) => return Leaving::Closed,
                Ok(StreamCommand::Detach {}) => return Leaving::Left,
                Err(_) => {
                    tracing::debug!("ignoring an unreadable stream command");
                    continue;
                }
            },
            Ok(Frame::Stderr(_)) | Err(_) => return Leaving::Left,
        };
        // Once the program stops reading, further input is dropped until the client leaves.
        if is_session_reading && input.send(message).await.is_err() {
            is_session_reading = false;
        }
    }
}
