//! What reaches the session from outside a recording's course: the microphone's events, the
//! capsule's buttons, new settings, and the clock.

use std::sync::atomic::Ordering;
use std::time::Instant;

use tauri_plugin_clipboard_manager::ClipboardExt as _;
use uuid::Uuid;

use super::{Actor, Command, HEALTH_EVERY, LENGTH_LIMIT, SILENCE_LIMIT};
use crate::voice::overlay::CapsuleAction;
use crate::voice::settings::Settings;
use crate::voice::state::{Failure, Permission, Phase, Reason};
use crate::voice::{capture, insert, permissions};

impl Actor {
    pub(super) fn on_capsule(&mut self, action: CapsuleAction) {
        if self.state.phase != Phase::Failed {
            return;
        }
        if action == CapsuleAction::Copy
            && let Some(text) = self.state.text.clone()
            && let Err(error) = self.inner.app.clipboard().write_text(text)
        {
            tracing::warn!(%error, "could not copy the voice text");
        }
        let pid = self.card_pid.take();
        self.dismiss();
        // A click on the card made Claude Manager the active app.
        if let Some(pid) = pid {
            insert::give_focus_back(pid);
        }
    }

    pub(super) fn on_capture(&mut self, session: Uuid, event: capture::Event) {
        let Some(active) = self.active.as_mut().filter(|active| active.id == session) else {
            return;
        };
        match event {
            capture::Event::Level(level) => {
                if self.state.phase == Phase::Recording {
                    self.state.level = level;
                    self.state.elapsed_ms = elapsed_ms(active.started);
                    self.publish();
                }
            }
            capture::Event::Heard => active.has_samples = true,
            capture::Event::Failed(failure) => {
                let reason = match failure {
                    capture::Failure::Missing => Reason::MicrophoneMissing,
                    capture::Failure::Denied => Reason::MicrophoneDenied,
                    capture::Failure::Other(detail) => {
                        tracing::warn!(%detail, "the microphone failed");
                        if permissions::microphone() == Permission::Denied {
                            Reason::MicrophoneDenied
                        } else {
                            Reason::MicrophoneFailed
                        }
                    }
                };
                let has_audio = active.has_samples && reason != Reason::MicrophoneDenied;
                if active.confirm_at.is_some() {
                    active.blocked = Some(reason);
                    active.capture = None;
                } else if self.state.phase == Phase::Recording && has_audio {
                    // Unplugged halfway: what was said so far still counts.
                    tracing::info!(reason = ?reason, "the microphone went away; finishing");
                    self.stop();
                } else if self.state.phase == Phase::Recording {
                    self.fail(Failure::new(reason), None);
                }
            }
            capture::Event::Ended => {}
        }
    }

    pub(super) fn apply_settings(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        let was_enabled = self.settings.is_enabled;
        if self.settings.mutes_output && !settings.mutes_output {
            self.inner.mute.restore(None);
        }
        self.settings = settings.clone();
        *crate::voice::lock(&self.inner.settings) = settings;
        self.inner.refresh_hotkey();
        self.health_at = self
            .settings
            .is_enabled
            .then(|| Instant::now() + HEALTH_EVERY);
        if self.settings.is_enabled && !was_enabled {
            let commands = self.inner.commands.clone();
            self.inner.capsule.prepare(&self.inner.app, move |action| {
                let _ = commands.send(Command::Capsule(action));
            });
        } else if !self.settings.is_enabled && was_enabled {
            if self.active.is_some() {
                self.cancel();
            }
            self.inner.capsule.close(&self.inner.app);
        }
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        let mut deadlines = vec![self.linger_until, self.health_at];
        if let Some(active) = &self.active {
            deadlines.push(active.confirm_at);
            if self.state.phase == Phase::Recording {
                if !active.has_samples {
                    deadlines.push(Some(active.started + SILENCE_LIMIT));
                }
                deadlines.push(Some(active.started + LENGTH_LIMIT));
            }
            if self.state.phase == Phase::Inserting {
                deadlines.push(
                    active
                        .inserting_since
                        .map(|since| since + insert::INSERT_LIMIT),
                );
            }
        }
        deadlines.into_iter().flatten().min()
    }

    pub(super) fn on_deadline(&mut self, now: Instant) {
        if self.health_at.is_some_and(|at| at <= now) {
            self.health_at = Some(now + HEALTH_EVERY);
            self.inner.check_hotkey();
        }
        if let Some(active) = &self.active {
            if active.confirm_at.is_some_and(|at| at <= now) {
                self.confirm();
                return;
            }
            let is_paste_stuck = self.state.phase == Phase::Inserting
                && active
                    .inserting_since
                    .is_some_and(|since| since + insert::INSERT_LIMIT <= now);
            if is_paste_stuck {
                // A clipboard owner that renders slowly, or a target that hangs: the text goes
                // to the card, and the paste, should it wake, writes and posts nothing.
                tracing::warn!("pasting the voice text took too long");
                active.abandoned.store(true, Ordering::SeqCst);
                let text = self.state.text.clone();
                self.fail(Failure::new(Reason::PasteFailed), text);
                return;
            }
            if self.state.phase == Phase::Recording {
                if !active.has_samples && active.started + SILENCE_LIMIT <= now {
                    self.fail(Failure::new(Reason::MicrophoneSilent), None);
                    return;
                }
                if active.started + LENGTH_LIMIT <= now {
                    tracing::info!("a voice recording reached ten minutes");
                    self.stop();
                    return;
                }
            }
        }
        if self.linger_until.is_some_and(|at| at <= now) {
            self.linger_until = None;
            match self.state.phase {
                Phase::Done | Phase::Cancelled => self.go_idle(),
                // The failure stays for the composer; only its capsule goes.
                Phase::Failed => self.inner.capsule.hide(&self.inner.app),
                _ => {}
            }
        }
    }
}

pub(super) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}
