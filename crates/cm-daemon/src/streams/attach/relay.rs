//! Output to the client, input to the session, until the program exits or the client leaves.

use cm_proto::{ApiError, Frame, Notice, StreamCommand, StreamEvent};
use futures::stream::FuturesUnordered;
use futures::{SinkExt, StreamExt};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::clipboard::{ClipboardGate, Decision, LastInput};
use super::opening::EarlyInput;
use super::{Frames, Sink, send};
use crate::instance::OpenedSession;
use crate::runtime::{SessionInput, SessionIo, SessionOutput, image};

/// Copies output to the client and input to the session. Each direction has its own task so a
/// program that is busy writing never blocks on the client's input, and vice versa.
pub(super) async fn relay(
    mut sink: Sink,
    frames: Frames,
    opened: OpenedSession,
    early: EarlyInput,
    is_tty: bool,
    accepts_images: bool,
    mut clipboard: ClipboardGate,
) {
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
    let client_left = CancellationToken::new();
    let (image_replies, mut replies) = mpsc::channel(4);
    let reader = tokio::spawn(read_client(
        frames,
        Inputs {
            input,
            typed: clipboard.input(),
            image_replies,
        },
        early,
        is_tty,
        accepts_images,
        terminate.clone(),
        client_left.clone(),
    ));
    let mut is_ending_open = true;
    loop {
        tokio::select! {
            Some((id, error)) = replies.recv() => {
                if send(&mut sink, &StreamEvent::ImagePasted { id, error }).await.is_err() {
                    break;
                }
            }
            message = output.recv() => {
                let sent = match message {
                    Some(SessionOutput::Stdout(bytes)) => sink.send(Frame::Data(bytes)).await,
                    Some(SessionOutput::Stderr(bytes)) => sink.send(Frame::Stderr(bytes)).await,
                    Some(SessionOutput::Clipboard(write)) => match clipboard.decide(write) {
                        Decision::Copy(text) => {
                            send(&mut sink, &StreamEvent::Clipboard { text }).await
                        }
                        Decision::Show(raw) => sink.send(Frame::Data(raw)).await,
                        Decision::Drop => Ok(()),
                    },
                    Some(SessionOutput::Exit(status)) => {
                        let _ = send(&mut sink, &StreamEvent::Exit(status)).await;
                        break;
                    }
                    None => {
                        let error = ApiError::internal("the session ended without an exit status");
                        let _ = send(&mut sink, &StreamEvent::Error(error)).await;
                        break;
                    }
                };
                if sent.is_err() {
                    break;
                }
            }
            reason = &mut ending, if is_ending_open => {
                is_ending_open = false;
                if let Ok(reason) = reason {
                    let notice = Notice::new(reason, Some(info.instance));
                    let _ = send(&mut sink, &StreamEvent::Notice(notice)).await;
                    terminate.cancel();
                }
            }
            () = client_left.cancelled() => break,
        }
    }
    reader.abort();
    // End the program if it is still running, then let the account count it as gone.
    drop(terminate_on_drop);
    drop(activity);
}

/// Where the client's input goes, and when it last typed (for copies from Linux).
struct Inputs {
    input: mpsc::Sender<SessionInput>,
    typed: LastInput,
    image_replies: mpsc::Sender<(u32, Option<ApiError>)>,
}

async fn read_client(
    mut frames: Frames,
    inputs: Inputs,
    early: EarlyInput,
    is_tty: bool,
    accepts_images: bool,
    terminate: CancellationToken,
    client_left: CancellationToken,
) {
    let Inputs {
        input,
        typed,
        image_replies,
    } = inputs;
    for id in &early.rejected_images {
        let error = ApiError::invalid_request("images need a ready Claude terminal");
        if image_replies.send((*id, Some(error))).await.is_err() {
            return;
        }
    }
    let mut is_session_reading = replay(&input, early).await;
    let mut completions = FuturesUnordered::new();
    loop {
        let frame = tokio::select! {
            frame = frames.next() => match frame { Some(frame) => frame, None => break },
            Some((id, error)) = completions.next(), if !completions.is_empty() => {
                if image_replies.send((id, error)).await.is_err() { break; }
                continue;
            }
        };
        let message = match frame {
            Ok(Frame::Data(bytes)) => {
                // Keys, pastes and mouse reports alike.
                typed.touch();
                SessionInput::Data(bytes)
            }
            Ok(Frame::Control(json)) => match serde_json::from_slice::<StreamCommand>(&json) {
                Ok(StreamCommand::Resize(size)) => SessionInput::Resize(size),
                Ok(StreamCommand::PasteImage { id, png_base64 }) => {
                    let result = if accepts_images && is_session_reading && completions.len() < 8 {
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
                            if image_replies.send((id, Some(error))).await.is_err() {
                                break;
                            }
                            continue;
                        }
                    }
                }
                Ok(StreamCommand::Eof {}) => SessionInput::Eof,
                Ok(StreamCommand::Signal(signal)) if !is_tty && signal.is_forwardable() => {
                    SessionInput::Signal(signal)
                }
                // Only a held chat's terminal has a size a phone could have taken.
                Ok(StreamCommand::Signal(_) | StreamCommand::TakeSize {}) => continue,
                // Nothing holds this session, so leaving ends it.
                Ok(StreamCommand::Close {} | StreamCommand::Detach {}) => {
                    terminate.cancel();
                    break;
                }
                Err(_) => {
                    tracing::debug!("ignoring an unreadable stream command");
                    continue;
                }
            },
            Ok(Frame::Stderr(_)) | Err(_) => break,
        };
        // Once the program stops reading, further input is dropped until the client leaves.
        if is_session_reading && input.send(message).await.is_err() {
            is_session_reading = false;
        }
    }
    client_left.cancel();
}

async fn replay(input: &mpsc::Sender<SessionInput>, early: EarlyInput) -> bool {
    let mut messages: Vec<SessionInput> = Vec::new();
    messages.extend(early.resize.map(SessionInput::Resize));
    messages.extend(early.data.into_iter().map(SessionInput::Data));
    if early.is_eof {
        messages.push(SessionInput::Eof);
    }
    for message in messages {
        if input.send(message).await.is_err() {
            return false;
        }
    }
    true
}
