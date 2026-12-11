//! One recording at a time, from the press to the text in place: idle → recording →
//! transcribing → (polishing) → inserting → done, or failed / cancelled. A single task owns
//! the state; the hotkey, the commands, the microphone thread, the daemon calls and the paste
//! all report to it as [`Command`]s.
//!
//! Recording starts at once and its chunks wait in memory while `voice.start` connects. A
//! press of a single modifier stays tentative for [`CONFIRM_AFTER`]: a shortcut such as
//! Option+E within that time leaves no trace (no sound, no muting, no capsule, no daemon
//! call).

mod course;
mod inputs;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use cm_proto::{ApiError, VoiceResult};
use tauri::Emitter;
use tauri::async_runtime::JoinHandle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::Inner;
use super::capture::{self, Capture};
use super::hotkey::{self, Action, SessionView};
use super::insert::{Refusal, Target};
use super::overlay::{CapsuleAction, Look};
use super::settings::Settings;
use super::state::{Failure, Phase, Reason, STATE_EVENT, TargetKind, VoiceState};
use crate::window;

const CONFIRM_AFTER: Duration = Duration::from_millis(150);
/// No samples at all this long after the start: the microphone delivers nothing.
const SILENCE_LIMIT: Duration = Duration::from_secs(3);
/// How often to look whether the hotkey's hook still hears the keyboard.
const HEALTH_EVERY: Duration = Duration::from_secs(5);
/// The daemon refuses audio past ten minutes; stopping a little before leaves room for the
/// last chunks.
const LENGTH_LIMIT: Duration = Duration::from_secs(10 * 60 - 2);
const DONE_LINGER: Duration = Duration::from_millis(1_200);
const CANCELLED_LINGER: Duration = Duration::from_millis(600);
/// A failure with no text to copy shows this long in the capsule.
const FAILURE_LINGER: Duration = Duration::from_millis(2_500);
pub(crate) const MAX_TAB_CHARS: usize = 128;

pub(crate) enum Command {
    Hotkey(Action),
    /// The composer's microphone button.
    Toggle {
        tab: Option<String>,
        reply: oneshot::Sender<Result<VoiceState, cm_proto::ApiError>>,
    },
    Cancel,
    Capsule(CapsuleAction),
    Settings(Settings),
    /// The app's language or appearance, for the capsule.
    Look(Look),
    Partial {
        session: String,
        text: String,
    },
    Polishing {
        session: String,
        text: String,
    },
    Capture {
        session: Uuid,
        event: capture::Event,
    },
    UploadFailed {
        session: Uuid,
        error: ApiError,
    },
    Finished {
        session: Uuid,
        outcome: Result<VoiceResult, ApiError>,
    },
    Inserted {
        session: Uuid,
        outcome: Result<(), Refusal>,
    },
}

/// The recording under way.
struct Active {
    id: Uuid,
    name: String,
    target: Option<Target>,
    kind: TargetKind,
    tab: Option<String>,
    started: Instant,
    capture: Option<Capture>,
    /// Chunks waiting for the upload, until the recording is confirmed.
    chunks: Option<UnboundedReceiver<Vec<u8>>>,
    upload: Option<JoinHandle<Result<(), ApiError>>>,
    cancelled: Arc<AtomicBool>,
    /// While tentative: when it counts.
    confirm_at: Option<Instant>,
    /// Nothing is recorded; the reason shows once confirmed.
    blocked: Option<Reason>,
    /// The microphone delivered samples, silent or not.
    has_samples: bool,
    /// Since when the text has been going in, and the flag that tells a paste the session
    /// gave up on it.
    inserting_since: Option<Instant>,
    abandoned: Arc<AtomicBool>,
    /// The app to give the focus back to after the card.
    pid: Option<i32>,
}

pub(crate) async fn run(inner: Arc<Inner>, mut commands: UnboundedReceiver<Command>) {
    let mut actor = Actor {
        inner,
        settings: Settings::default(),
        active: None,
        state: VoiceState::idle(),
        linger_until: None,
        ended_at: None,
        card_pid: None,
        health_at: None,
    };
    loop {
        let command = match actor.next_deadline() {
            Some(at) => tokio::select! {
                command = commands.recv() => command,
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => {
                    actor.on_deadline(Instant::now());
                    continue;
                }
            },
            None => commands.recv().await,
        };
        let Some(command) = command else {
            break;
        };
        actor.handle(command);
    }
}

struct Actor {
    inner: Arc<Inner>,
    settings: Settings,
    active: Option<Active>,
    state: VoiceState,
    /// When a finished state goes back to idle, or a failure's capsule hides.
    linger_until: Option<Instant>,
    ended_at: Option<u64>,
    /// The app the failure card's text was for.
    card_pid: Option<i32>,
    /// When to look again whether the hotkey's hook still hears the keyboard.
    health_at: Option<Instant>,
}

impl Actor {
    fn handle(&mut self, command: Command) {
        match command {
            Command::Hotkey(Action::Start { is_tentative }) => {
                if self.settings.is_enabled {
                    let target = course::hotkey_target(&self.inner.app);
                    self.start(target, None, is_tentative);
                }
            }
            Command::Hotkey(Action::Stop) => self.stop(),
            Command::Hotkey(Action::Cancel) => self.cancel(),
            Command::Hotkey(Action::Abort) => self.abort(),
            Command::Toggle { tab, reply } => {
                let _ = reply.send(self.toggle(tab));
            }
            Command::Cancel => {
                if self.active.is_some() {
                    self.cancel();
                } else if self.state.phase == Phase::Failed {
                    self.dismiss();
                }
            }
            Command::Capsule(action) => self.on_capsule(action),
            Command::Settings(settings) => self.apply_settings(settings),
            Command::Look(look) => self.inner.capsule.set_look(&self.inner.app, look),
            Command::Partial { session, text } => {
                if self.is_current(&session)
                    && matches!(self.state.phase, Phase::Recording | Phase::Transcribing)
                {
                    self.state.text = Some(text);
                    self.publish();
                }
            }
            Command::Polishing { session, text } => {
                if self.is_current(&session)
                    && matches!(self.state.phase, Phase::Transcribing | Phase::Polishing)
                {
                    self.state.phase = Phase::Polishing;
                    self.state.text = Some(text);
                    self.publish();
                }
            }
            Command::Capture { session, event } => self.on_capture(session, event),
            Command::UploadFailed { session, error } => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.id == session)
                    && self.state.phase == Phase::Recording
                {
                    self.fail(Failure::service(error), None);
                }
            }
            Command::Finished { session, outcome } => {
                let is_waiting = matches!(self.state.phase, Phase::Transcribing | Phase::Polishing);
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.id == session)
                    && is_waiting
                {
                    match outcome {
                        Ok(result) => self.insert(result),
                        Err(error) => self.fail(Failure::service(error), None),
                    }
                }
            }
            Command::Inserted { session, outcome } => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.id == session)
                    && self.state.phase == Phase::Inserting
                {
                    match outcome {
                        Ok(()) => self.done(),
                        Err(refusal) => {
                            let text = self.state.text.clone();
                            self.fail(Failure::new(refusal.reason()), text);
                        }
                    }
                }
            }
        }
    }

    fn is_current(&self, session: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.name == session)
    }

    fn toggle(&mut self, tab: Option<String>) -> Result<VoiceState, ApiError> {
        if !self.settings.is_enabled {
            return Err(ApiError::invalid_request("voice input is off"));
        }
        if tab
            .as_ref()
            .is_some_and(|tab| tab.chars().count() > MAX_TAB_CHARS)
        {
            return Err(ApiError::invalid_request("the tab is too long"));
        }
        match self.state.phase {
            Phase::Recording => self.stop(),
            phase if phase.is_busy() => {}
            _ if self.active.is_some() => self.stop(),
            _ => {
                let tab_hint = tab.clone();
                self.start(Target::Composer { tab }, tab_hint, false);
            }
        }
        Ok(self.state.clone())
    }

    fn shows_capsule(&self) -> bool {
        self.settings.shows_capsule && self.state.target == Some(TargetKind::App)
    }

    fn publish(&mut self) {
        *super::lock(&self.inner.state) = self.state.clone();
        if let Err(error) = self
            .inner
            .app
            .emit_to(window::MAIN, STATE_EVENT, &self.state)
        {
            tracing::debug!(%error, "could not tell the window about voice input");
        }
        if self.state.target == Some(TargetKind::App) || self.state.phase == Phase::Idle {
            self.inner.capsule.push(&self.inner.app, &self.state);
        }
        let view = match self.state.phase {
            Phase::Recording => SessionView::Recording,
            Phase::Transcribing | Phase::Polishing => SessionView::Processing,
            Phase::Inserting => SessionView::Inserting,
            Phase::Idle | Phase::Done | Phase::Failed | Phase::Cancelled => {
                if self.active.is_some() {
                    SessionView::Recording
                } else {
                    SessionView::Idle {
                        ended_at: self.ended_at,
                    }
                }
            }
        };
        self.sync_hotkey(view);
    }

    fn sync_hotkey(&self, view: SessionView) {
        hotkey::lock(self.inner.hotkey.interpreter()).session_changed(view);
    }
}
