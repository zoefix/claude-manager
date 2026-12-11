//! The course of one recording: starting, confirming, stopping, filling in, and how it ends.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cm_proto::{ApiError, VoiceResult};
use tauri::Emitter;
use tauri::async_runtime::JoinHandle;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

use super::{Active, Actor, CANCELLED_LINGER, CONFIRM_AFTER, Command, DONE_LINGER, FAILURE_LINGER};
use crate::voice::Inner;
use crate::voice::capture::Capture;
use crate::voice::daemon;
use crate::voice::hotkey::{self, SessionView};
use crate::voice::insert::{self, Target};
use crate::voice::overlay::Size;
use crate::voice::permissions;
use crate::voice::sounds::{self, Cue};
use crate::voice::state::{
    Failure, INSERT_EVENT, Insert, Permission, Phase, Reason, TargetKind, VoiceState,
};
use crate::{focus, window};

impl Actor {
    pub(super) fn start(&mut self, target: Target, tab: Option<String>, is_tentative: bool) {
        if self.active.is_some() {
            return;
        }
        // A failure card or a fading capsule stays until the press counts (`confirm`): a
        // shortcut such as Option+[ must not take away the only copy of the last text.
        let id = Uuid::new_v4();
        let blocked = match permissions::microphone() {
            Permission::NotDetermined => Some(Reason::MicrophoneRequested),
            Permission::Denied | Permission::Restricted => Some(Reason::MicrophoneDenied),
            _ => None,
        };
        let (chunk_sender, chunks) = mpsc::unbounded_channel();
        let capture = blocked.is_none().then(|| {
            let commands = self.inner.commands.clone();
            Capture::start(chunk_sender, move |event| {
                let _ = commands.send(Command::Capture { session: id, event });
            })
        });
        let (kind, pid) = match &target {
            Target::Composer { .. } => (TargetKind::Composer, None),
            Target::App(app) => (TargetKind::App, app.as_ref().map(insert::AppTarget::pid)),
        };
        let now = Instant::now();
        self.active = Some(Active {
            id,
            name: id.to_string(),
            target: Some(target),
            kind,
            tab,
            started: now,
            capture,
            chunks: Some(chunks),
            upload: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            confirm_at: is_tentative.then(|| now + CONFIRM_AFTER),
            blocked,
            has_samples: false,
            inserting_since: None,
            abandoned: Arc::new(AtomicBool::new(false)),
            pid,
        });
        self.sync_hotkey(SessionView::Recording);
        if !is_tentative {
            self.confirm();
        }
    }

    /// The recording counts: it shows, sounds and goes to the daemon.
    pub(super) fn confirm(&mut self) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        active.confirm_at = None;
        let (kind, tab, name) = (active.kind, active.tab.clone(), active.name.clone());
        // The press counts: what showed of the last recording gives way.
        self.linger_until = None;
        if self.state.phase == Phase::Failed {
            self.card_pid = None;
            self.inner.capsule.hide(&self.inner.app);
        }
        if let Some(reason) = active.blocked {
            if reason == Reason::MicrophoneRequested {
                let app = self.inner.app.clone();
                tauri::async_runtime::spawn(async move {
                    permissions::request_microphone(&app).await;
                });
            }
            self.state = VoiceState {
                session: Some(name),
                target: Some(kind),
                tab,
                ..VoiceState::idle()
            };
            self.fail(Failure::new(reason), None);
            return;
        }
        if let Some(chunks) = active.chunks.take() {
            active.upload = Some(spawn_upload(
                &self.inner,
                active.id,
                Arc::clone(&active.cancelled),
                chunks,
            ));
        }
        self.state = VoiceState {
            session: Some(name),
            phase: Phase::Recording,
            target: Some(kind),
            tab,
            ..VoiceState::idle()
        };
        self.publish();
        if self.settings.has_sounds {
            sounds::play(&self.inner.app, Cue::Start);
        }
        if self.settings.mutes_output {
            // After the start sound, which muting would silence too.
            let after = if self.settings.has_sounds {
                sounds::START_LENGTH
            } else {
                Duration::ZERO
            };
            self.inner.mute.mute(after);
        }
        if self.shows_capsule() {
            self.inner.capsule.show(&self.inner.app, Size::Compact);
        }
    }

    pub(super) fn stop(&mut self) {
        let is_tentative = self
            .active
            .as_ref()
            .is_some_and(|active| active.confirm_at.is_some());
        if is_tentative {
            self.confirm();
        }
        if self.state.phase != Phase::Recording {
            return;
        }
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if let Some(capture) = &active.capture {
            capture.stop();
        }
        let upload = active.upload.take();
        let (id, name) = (active.id, active.name.clone());
        self.state.phase = Phase::Transcribing;
        self.state.level = 0.0;
        self.publish();
        // The microphone stopped: other sound comes back, then the stop sound plays.
        self.inner
            .mute
            .restore(self.settings.has_sounds.then_some(Cue::Stop));
        let link = self.inner.link.clone();
        let commands = self.inner.commands.clone();
        tauri::async_runtime::spawn(async move {
            let uploaded = match upload {
                Some(upload) => upload
                    .await
                    .unwrap_or_else(|error| Err(ApiError::internal(error.to_string()))),
                None => Ok(()),
            };
            let outcome = match uploaded {
                Ok(()) => daemon::finish(&link, &name).await,
                Err(error) => Err(error),
            };
            let _ = commands.send(Command::Finished {
                session: id,
                outcome,
            });
        });
    }

    pub(super) fn insert(&mut self, result: VoiceResult) {
        let Some((id, name, target, abandoned)) = self.active.as_mut().map(|active| {
            active.inserting_since = Some(Instant::now());
            (
                active.id,
                active.name.clone(),
                active.target.take(),
                Arc::clone(&active.abandoned),
            )
        }) else {
            return;
        };
        let text = result.text;
        self.state.phase = Phase::Inserting;
        self.state.text = Some(text.clone());
        self.state.is_polished = Some(result.is_polished);
        self.state.polish_error = result.polish_error.and_then(|error| {
            serde_json::to_value(error)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
        });
        self.publish();
        if text.trim().is_empty() {
            self.done();
            return;
        }
        match target {
            Some(Target::Composer { tab }) => {
                let insert = Insert {
                    session: name,
                    text,
                    tab,
                };
                if let Err(error) = self.inner.app.emit_to(window::MAIN, INSERT_EVENT, insert) {
                    tracing::warn!(%error, "could not hand the voice text to the composer");
                }
                self.done();
            }
            Some(Target::App(Some(target))) => {
                let restores = self.settings.restores_clipboard;
                let commands = self.inner.commands.clone();
                let app = self.inner.app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let outcome = insert::paste(&app, &target, &text, restores, &abandoned);
                    let _ = commands.send(Command::Inserted {
                        session: id,
                        outcome,
                    });
                });
            }
            Some(Target::App(None)) | None => {
                self.fail(Failure::new(Reason::TargetGone), Some(text));
            }
        }
    }

    pub(super) fn done(&mut self) {
        self.state.phase = Phase::Done;
        self.state.level = 0.0;
        self.end_session();
        self.publish();
        self.linger_until = Some(Instant::now() + DONE_LINGER);
    }

    /// `text`: what to offer for copying.
    pub(super) fn fail(&mut self, failure: Failure, text: Option<String>) {
        if let Some(active) = &self.active {
            self.card_pid = active.pid;
        }
        self.drop_recording();
        tracing::info!(reason = ?failure.reason, "a voice recording failed");
        let has_text = text.as_deref().is_some_and(|text| !text.trim().is_empty());
        self.state.phase = Phase::Failed;
        self.state.level = 0.0;
        self.state.text = text;
        self.state.failure = Some(failure);
        self.end_session();
        self.publish();
        if self.shows_capsule() {
            let size = if has_text { Size::Card } else { Size::Compact };
            self.inner.capsule.show(&self.inner.app, size);
            self.linger_until = (!has_text).then(|| Instant::now() + FAILURE_LINGER);
        }
    }

    pub(super) fn cancel(&mut self) {
        let Some(active) = &self.active else {
            return;
        };
        if self.state.phase == Phase::Inserting {
            return;
        }
        let was_shown = active.confirm_at.is_none();
        self.drop_recording();
        self.end_session();
        if was_shown {
            self.state.phase = Phase::Cancelled;
            self.state.level = 0.0;
            self.publish();
            self.linger_until = Some(Instant::now() + CANCELLED_LINGER);
        }
    }

    /// The press was a shortcut: gone without a word.
    pub(super) fn abort(&mut self) {
        if self.active.is_none()
            || (self.state.phase.is_busy() && self.state.phase != Phase::Recording)
        {
            return;
        }
        let was_shown = self
            .active
            .as_ref()
            .is_some_and(|active| active.confirm_at.is_none());
        self.drop_recording();
        self.end_session();
        if was_shown {
            self.go_idle();
        }
    }

    /// Stops the microphone and tells the daemon to drop the recording.
    pub(super) fn drop_recording(&mut self) {
        let Some(mut active) = self.active.take() else {
            return;
        };
        self.inner.mute.restore(None);
        active.cancelled.store(true, Ordering::SeqCst);
        if let Some(capture) = active.capture.take() {
            capture.stop();
        }
        // Nothing reached the daemon before confirmation, and it is done once the text is back.
        let is_with_daemon = active.confirm_at.is_none()
            && active.blocked.is_none()
            && self.state.phase != Phase::Inserting;
        if is_with_daemon {
            daemon::cancel(&self.inner.link, &active.name);
        }
    }

    pub(super) fn end_session(&mut self) {
        self.active = None;
        self.ended_at = Some(hotkey::now_ms());
    }

    pub(super) fn go_idle(&mut self) {
        self.state = VoiceState::idle();
        self.linger_until = None;
        self.publish();
        self.inner.capsule.hide(&self.inner.app);
    }

    pub(super) fn dismiss(&mut self) {
        self.card_pid = None;
        self.go_idle();
    }
}

/// The app's own composer when the main window has the keyboard, otherwise the app in front.
/// On a Mac, Claude Manager in front without its main window (no window has the keyboard) has
/// nowhere to paste into, so the text goes to the card; on Windows that is a desktop window,
/// which takes a paste like any app.
pub(super) fn hotkey_target(app: &tauri::AppHandle) -> Target {
    let is_main =
        window::main_window(app).is_some_and(|main| focus::has_focus(&main.as_ref().window()));
    if is_main {
        return Target::Composer { tab: None };
    }
    let front = insert::frontmost();
    if cfg!(target_os = "macos") && front.as_ref().is_some_and(insert::AppTarget::is_own) {
        return Target::App(None);
    }
    Target::App(front)
}

/// `voice.start`, then every chunk in order; reports a failure while still recording.
pub(super) fn spawn_upload(
    inner: &Inner,
    id: Uuid,
    cancelled: Arc<AtomicBool>,
    mut chunks: UnboundedReceiver<Vec<u8>>,
) -> JoinHandle<Result<(), ApiError>> {
    let link = inner.link.clone();
    let commands: UnboundedSender<Command> = inner.commands.clone();
    tauri::async_runtime::spawn(async move {
        let name = id.to_string();
        let outcome: Result<(), ApiError> = async {
            daemon::start(&link, &name).await?;
            if cancelled.load(Ordering::SeqCst) {
                // Cancelled while connecting: the cancel may have reached the daemon first.
                daemon::cancel(&link, &name);
                return Ok(());
            }
            let mut seq = 0u32;
            while let Some(chunk) = chunks.recv().await {
                if cancelled.load(Ordering::SeqCst) {
                    return Ok(());
                }
                daemon::audio(&link, &name, seq, &chunk).await?;
                seq += 1;
            }
            Ok(())
        }
        .await;
        if let Err(error) = &outcome {
            let _ = commands.send(Command::UploadFailed {
                session: id,
                error: error.clone(),
            });
        }
        outcome
    })
}
