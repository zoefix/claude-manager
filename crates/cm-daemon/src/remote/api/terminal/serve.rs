//! A session's terminals (`chatTerminal.*`): opening one, following it, typing into it and
//! closing it. The dispatcher has read each request strictly, checked the five switches and the
//! rates, and holds the session to its terminals; what only the computer knows is checked here,
//! and again in the work that types, just before it does.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_proto::RemoteOutcome;
use cm_remote::Message;
use cm_remote::api::limits::{TERMINAL_BACKLOG_BYTES, TERMINAL_OPEN_LIMIT};
use cm_remote::api::{
    ApiError, ApiResponse, CHAT_TERMINAL, CHAT_TERMINAL_FIT, Done, Method, Missing, NOT_HOSTED,
    OpenChatTerminal, PhoneFeature, PressTerminalKeys, SendToTerminal, SizeChatTerminal, Streams,
    TerminalKey, TerminalOpening,
};
use sha2::{Digest, Sha256};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::backlog::{Backlog, Modes};
use super::fitting::{settle, tty};
use super::follower::Follower;
use super::input::{Typist, size_class};
use super::opening::Opening;
use crate::remote::api::chats::TerminalHost;
use crate::remote::api::deferred::audited;
use crate::remote::api::events::message_len;
use crate::remote::api::gate::{self, Action};
use crate::remote::api::session::{Session, allowed_now, given_now};
use crate::remote::api::work::Job;
use crate::remote::service::Answer;

/// Tells the openings of every phone apart in a host's list of them.
static NEXT_SEAT: AtomicU64 = AtomicU64::new(1);

struct Held {
    opening: Arc<Opening>,
    follower: AbortHandle,
}

/// The terminals one session follows, by id.
#[derive(Default)]
pub(crate) struct Openings {
    held: HashMap<String, Held>,
}

impl Openings {
    fn remove(&mut self, terminal: &str) {
        if let Some(held) = self.held.remove(terminal) {
            held.follower.abort();
            held.opening.backlog().close();
            held.opening.seat.release();
        }
    }
}

/// An opening the computer made, for the session to follow once the dispatcher numbered its
/// stream.
pub(crate) struct Ready {
    opening: Arc<Opening>,
    follower: Follower,
}

fn opening_of(opening: &Opening) -> TerminalOpening {
    let Modes {
        generation,
        cols,
        rows,
        is_desktop_watching,
        ..
    } = opening.backlog().modes;
    TerminalOpening {
        terminal: opening.terminal.clone(),
        generation,
        cols,
        rows,
        is_desktop_watching,
    }
}

impl Session {
    pub(in crate::remote::api) fn serve_open_terminal(
        &mut self,
        request: OpenChatTerminal,
    ) -> Result<TerminalOpening, ApiError> {
        let open = self
            .terminals
            .held
            .values()
            .find(|held| held.opening.chat == request.chat);
        if let Some(held) = open {
            if let Some(size) = request.size {
                held.opening.seat.claim(tty(size));
            }
            held.opening.resync();
            return Ok(opening_of(&held.opening));
        }
        let chats = Arc::clone(&self.shared.chats);
        let room = Arc::clone(&self.shared.terminals);
        let (allowed, given) = (Arc::clone(&self.allowed), Arc::clone(&self.given));
        let (keep, phone, name) = (self.keep.clone(), self.phone, self.name.clone());
        let wake = self.wake.clone();
        self.later(Job::Free(Box::pin(async move {
            let chat = request.chat;
            let made = async {
                gate::still_allowed(&allowed_now(&allowed), Method::OpenChatTerminal)?;
                if !given_now(&given).has_feature(PhoneFeature::ChatTerminal) {
                    return Err(ApiError::Unsupported {
                        what: CHAT_TERMINAL.to_owned(),
                    });
                }
                let host = match chats.terminal_host(&chat).await {
                    TerminalHost::Hosted(host) => host,
                    TerminalHost::NotHosted => {
                        return Err(ApiError::Unsupported {
                            what: NOT_HOSTED.to_owned(),
                        });
                    }
                    TerminalHost::NotLive => {
                        return Err(ApiError::NotFound {
                            what: Missing::Conversation,
                        });
                    }
                };
                let is_fit = given_now(&given).has_feature(PhoneFeature::ChatTerminalFit);
                if request.size.is_some() && !is_fit {
                    return Err(ApiError::Unsupported {
                        what: CHAT_TERMINAL_FIT.to_owned(),
                    });
                }
                let seat = room.take(phone)?;
                let on_host = host.phone_opened(
                    NEXT_SEAT.fetch_add(1, Ordering::Relaxed),
                    phone.to_string(),
                    &name,
                );
                // The phone's size first: its first screen is drawn for it.
                if let Some(size) = request.size {
                    on_host.claim(tty(size));
                    settle(&host, tty(size)).await;
                }
                let modes = {
                    let state = host.lock();
                    let terminal = state.terminal.as_ref();
                    let size = terminal.and_then(|role| role.status().size);
                    Modes {
                        generation: terminal.map_or(0, |role| role.generation),
                        cols: size.map_or(120, |size| size.cols),
                        rows: size.map_or(40, |size| size.rows),
                        is_desktop_watching: state.has_window(),
                        ..Modes::default()
                    }
                };
                let opening = Arc::new(Opening::new(
                    uuid::Uuid::new_v4().simple().to_string(),
                    chat.clone(),
                    Backlog::new(modes),
                    on_host,
                    (phone, keep.clone()),
                ));
                room.opened(phone, &opening);
                let lasts = room.open_limit().min(TERMINAL_OPEN_LIMIT);
                let follower =
                    Follower::new(Arc::clone(&opening), (wake, allowed, given), lasts, seat);
                Ok((opening_of(&opening), Ready { opening, follower }))
            };
            let (instance, conversation) = (chat.instance, chat.session.clone());
            let (opening, ready) = audited(
                &keep,
                phone,
                Action::TerminalOpen,
                Some(instance),
                Some(conversation),
                made.await,
            )
            .await?;
            Ok(Answer::TerminalOpened {
                chat,
                opening,
                ready: Box::new(ready),
            })
        })))
    }

    /// The dispatcher numbered the stream of an opening the computer made: follow it.
    pub(in crate::remote) fn attach_terminal(&mut self, ready: Ready) {
        let Ready { opening, follower } = ready;
        let earlier: Vec<String> = self
            .terminals
            .held
            .iter()
            .filter(|(_, held)| held.opening.chat == opening.chat)
            .map(|(terminal, _)| terminal.clone())
            .collect();
        for terminal in earlier {
            self.terminals.remove(&terminal);
        }
        let task = self.work.spawn(follower.run());
        self.terminals.held.insert(
            opening.terminal.clone(),
            Held {
                opening,
                follower: task,
            },
        );
    }

    pub(in crate::remote) fn close_terminals(&mut self, terminals: Vec<String>) {
        for terminal in terminals {
            self.terminals.remove(&terminal);
        }
    }

    pub(in crate::remote::api) fn serve_close_terminal(&mut self, terminal: &str) {
        self.terminals.remove(terminal);
    }

    pub(in crate::remote::api) fn serve_resync_terminal(
        &mut self,
        terminal: &str,
    ) -> Result<(), ApiError> {
        let held = self
            .terminals
            .held
            .get(terminal)
            .ok_or(ApiError::NotFound {
                what: Missing::Terminal,
            })?;
        held.opening.resync();
        Ok(())
    }

    /// `chatTerminal.size`: the terminal takes the phone's size, at the host's pace.
    pub(in crate::remote::api) fn serve_size_terminal(
        &mut self,
        request: &SizeChatTerminal,
    ) -> Result<(), ApiError> {
        let held = self
            .terminals
            .held
            .get(&request.terminal)
            .ok_or(ApiError::NotFound {
                what: Missing::Terminal,
            })?;
        if held.opening.backlog().is_closed() {
            return Err(ApiError::NotFound {
                what: Missing::Terminal,
            });
        }
        held.opening.seat.claim(tty(request.size()));
        Ok(())
    }

    /// `chatTerminal.release`: the phone lets go of the terminal's size.
    pub(in crate::remote::api) fn serve_release_terminal(&mut self, terminal: &str) {
        if let Some(held) = self.terminals.held.get(terminal) {
            held.opening.seat.release();
        }
    }

    fn typist(&self, terminal: &str) -> Result<Typist, ApiError> {
        let held = self
            .terminals
            .held
            .get(terminal)
            .ok_or(ApiError::NotFound {
                what: Missing::Terminal,
            })?;
        Ok(Typist {
            opening: Arc::clone(&held.opening),
            allowed: Arc::clone(&self.allowed),
            given: Arc::clone(&self.given),
        })
    }

    /// In the order they came, after the commands before them.
    pub(in crate::remote::api) fn serve_press_terminal_keys(
        &mut self,
        request: PressTerminalKeys,
    ) -> Result<(), ApiError> {
        let typist = self.typist(&request.terminal)?;
        self.later(Job::Ordered(Box::pin(async move {
            let opening = Arc::clone(&typist.opening);
            match typist.press(&request).await {
                Ok(0) => {}
                Ok(count) => {
                    opening.pressed(count).await;
                    if request.keys.contains(&TerminalKey::Interrupt) {
                        opening
                            .record(Action::TerminalInterrupt, RemoteOutcome::Succeeded, None)
                            .await;
                    }
                }
                Err(error) => {
                    let count = request.keys.len() as u64;
                    opening
                        .record(Action::TerminalKeys, outcome_of(&error), Some(count))
                        .await;
                    return Err(error);
                }
            }
            Ok(Answer::ready(ApiResponse::PressTerminalKeys(Done {})))
        })))
    }

    /// Once per `key`: sent again within the hour, it gets the first answer back and pastes
    /// nothing again.
    pub(in crate::remote::api) fn serve_send_to_terminal(
        &mut self,
        request: SendToTerminal,
    ) -> Result<(), ApiError> {
        let typist = self.typist(&request.terminal)?;
        let shared = Arc::clone(&self.shared);
        let key = (self.phone, request.key.clone());
        let of = sent_digest(&request);
        self.later(Job::Ordered(Box::pin(async move {
            let opening = Arc::clone(&typist.opening);
            let size = size_class(&request.text);
            let work = async move {
                let sent = typist.send(&request).await;
                let outcome = match &sent {
                    Ok(()) => RemoteOutcome::Succeeded,
                    Err(error) => outcome_of(error),
                };
                opening
                    .record(Action::TerminalSend, outcome, Some(size))
                    .await;
                sent
            };
            shared
                .answers
                .terminal_sent
                .answer_of(key, of, work)
                .await?;
            Ok(Answer::ready(ApiResponse::SendToTerminal(Done {})))
        })))
    }

    /// What the terminals' followers have for the phone now, numbered through `streams`, while
    /// the channel holds less than [`TERMINAL_BACKLOG_BYTES`]. An opening whose stream ended goes.
    pub(in crate::remote::api) fn take_terminal_events(
        &mut self,
        streams: &mut Streams,
        queued_bytes: usize,
    ) -> Vec<Message> {
        let now = Instant::now();
        let mut messages = Vec::new();
        let mut over = Vec::new();
        for (terminal, held) in &self.terminals.held {
            let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
            let room = TERMINAL_BACKLOG_BYTES.saturating_sub(queued);
            for event in held.opening.backlog().take(now, room) {
                let is_ended = event.is_ended();
                match streams.terminal_event(terminal, &event) {
                    Ok(Some(message)) => messages.push(message),
                    Ok(None) => {
                        over.push(terminal.clone());
                        break;
                    }
                    Err(error) => tracing::warn!(%error, "a terminal's event did not fit"),
                }
                if is_ended {
                    over.push(terminal.clone());
                }
            }
        }
        for terminal in over {
            self.terminals.remove(&terminal);
        }
        messages
    }
}

/// What the audit log says of a refused or failed key or paste.
fn outcome_of(error: &ApiError) -> RemoteOutcome {
    match error {
        ApiError::NotAllowed { .. }
        | ApiError::Unsupported { .. }
        | ApiError::Invalid { .. }
        | ApiError::Busy { .. }
        | ApiError::NotFound { .. } => RemoteOutcome::Refused,
        _ => RemoteOutcome::Failed,
    }
}

/// What a `chatTerminal.send` asks, so that its key never pastes another text.
fn sent_digest(request: &SendToTerminal) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"cm-terminal-send v1\0");
    hash.update(request.terminal.as_bytes());
    hash.update([0]);
    hash.update(request.generation.to_be_bytes());
    hash.update([u8::from(request.enter)]);
    hash.update(request.text.as_bytes());
    hash.finalize().into()
}
