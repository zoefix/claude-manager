//! Turns the keyboard into recording decisions (`docs/voice-input.md` 〈快捷鍵〉). The hooks
//! call it inside their callbacks, since only they can swallow a key: it does no I/O and no
//! allocation, and the time comes in as milliseconds on a monotonic clock.
//!
//! - `auto`: a press starts; releasing after [`HOLD_THRESHOLD_MS`] or more stops (hold to
//!   talk), an earlier release leaves it recording until the next press. `toggle`: every
//!   press starts or stops. `hold`: recording lasts while the key is held.
//! - A single modifier held while any other key goes down was a shortcut like Option+E: the
//!   attempt is aborted and its audio discarded. Single modifiers are never swallowed.
//! - A single key that is not a modifier, and a combination's key, are swallowed.
//! - Presses within [`DEBOUNCE_MS`] of the previous one, or [`AFTER_SESSION_MS`] after a
//!   session ended, are ignored.
//! - Esc while recording or processing cancels, and is swallowed (with its release).
//! - Suspended (the settings page records a new hotkey), every key passes untouched, for at
//!   most [`SUSPEND_MS`] after the last renewal.

use cm_model::VoiceMode;

use super::keys::{Key, Modifiers, Trigger};

pub(crate) const HOLD_THRESHOLD_MS: u64 = 300;
pub(crate) const DEBOUNCE_MS: u64 = 200;
pub(crate) const AFTER_SESSION_MS: u64 = 400;
/// A suspension the page stops renewing ends by itself: a page that crashed while recording a
/// hotkey cannot leave voice input without one.
pub(crate) const SUSPEND_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyEvent {
    pub(crate) key: Key,
    pub(crate) is_down: bool,
    /// A key-down the system repeats while the key stays held.
    pub(crate) is_repeat: bool,
    /// The modifiers held, as the event reports them.
    pub(crate) modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// `is_tentative`: a single modifier started it, so a shortcut may still abort it.
    Start {
        is_tentative: bool,
    },
    Stop,
    /// Esc: drop the recording or its processing.
    Cancel,
    /// The press was a shortcut: drop the recording without a trace.
    Abort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Verdict {
    pub(crate) action: Option<Action>,
    /// Keep the event from the app in front.
    pub(crate) swallow: bool,
}

/// What the session is doing, as far as keys are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionView {
    Idle {
        ended_at: Option<u64>,
    },
    Recording,
    /// Transcribing or polishing: Esc cancels.
    Processing,
    /// Filling in the result: nothing stops it any more.
    Inserting,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    at: u64,
    /// This press started the recording (it did not stop one).
    has_started: bool,
    /// Another key went down while this single modifier was held.
    is_chord: bool,
}

pub(crate) struct Interpreter {
    trigger: Option<Trigger>,
    mode: VoiceMode,
    session: SessionView,
    press: Option<Press>,
    last_press_at: Option<u64>,
    is_swallowing_escape: bool,
    suspended_until: Option<u64>,
}

impl Default for Interpreter {
    fn default() -> Self {
        Self {
            trigger: None,
            mode: VoiceMode::Auto,
            session: SessionView::Idle { ended_at: None },
            press: None,
            last_press_at: None,
            is_swallowing_escape: false,
            suspended_until: None,
        }
    }
}

impl Interpreter {
    /// `None` listens for Esc only.
    pub(crate) fn configure(&mut self, trigger: Option<Trigger>, mode: VoiceMode) {
        self.trigger = trigger;
        self.mode = mode;
        self.forget_held_keys();
    }

    pub(crate) fn trigger(&self) -> Option<Trigger> {
        self.trigger
    }

    /// The session's own word on what it does; the interpreter assumes the outcome of its
    /// actions until then.
    pub(crate) fn session_changed(&mut self, session: SessionView) {
        self.session = session;
    }

    /// The hook lost events (macOS disabled the tap for a while): whatever was held may be up.
    pub(crate) fn forget_held_keys(&mut self) {
        self.press = None;
        self.is_swallowing_escape = false;
    }

    /// Lets every key pass for [`SUSPEND_MS`] from `now`, or again from now on.
    pub(crate) fn suspend(&mut self, is_suspended: bool, now: u64) {
        self.suspended_until = is_suspended.then(|| now.saturating_add(SUSPEND_MS));
        self.forget_held_keys();
    }

    pub(crate) fn is_suspended(&self, now: u64) -> bool {
        self.suspended_until.is_some_and(|until| now < until)
    }

    pub(crate) fn on_key(&mut self, event: KeyEvent, now: u64) -> Verdict {
        if self.is_suspended(now) {
            return Verdict::default();
        }
        if event.key == Key::Escape {
            return self.on_escape(event);
        }
        let Some(trigger) = self.trigger else {
            return Verdict::default();
        };
        match trigger {
            Trigger::Single(key) if event.key == key => self.on_trigger(event, now, key),
            Trigger::Single(key) => {
                if key.is_modifier() && event.is_down && !event.is_repeat {
                    return self.on_chord();
                }
                Verdict::default()
            }
            Trigger::Combo { modifiers, key } if event.key == key => {
                let is_press = event.is_down && !event.is_repeat;
                if is_press && event.modifiers != modifiers {
                    // The key on its own or in someone else's shortcut; an earlier hold of ours
                    // whose release went missing is over.
                    self.press = None;
                    return Verdict::default();
                }
                if !is_press && self.press.is_none() {
                    return Verdict::default();
                }
                self.on_trigger(event, now, key)
            }
            Trigger::Combo { .. } => Verdict::default(),
        }
    }

    fn on_escape(&mut self, event: KeyEvent) -> Verdict {
        if !event.is_down {
            let swallow = std::mem::take(&mut self.is_swallowing_escape);
            return Verdict {
                action: None,
                swallow,
            };
        }
        if event.is_repeat {
            return Verdict {
                action: None,
                swallow: self.is_swallowing_escape,
            };
        }
        if matches!(
            self.session,
            SessionView::Recording | SessionView::Processing
        ) {
            self.is_swallowing_escape = true;
            self.session = SessionView::Idle { ended_at: None };
            return Verdict {
                action: Some(Action::Cancel),
                swallow: true,
            };
        }
        Verdict::default()
    }

    fn on_trigger(&mut self, event: KeyEvent, now: u64, key: Key) -> Verdict {
        let swallow = !key.is_modifier();
        let action = match (event.is_down, event.is_repeat) {
            (true, true) => None,
            // The platform tells repeats apart, so a second press means the release was lost
            // (the hook missed it): this press counts on its own.
            (true, false) => self.pressed(now, key),
            (false, _) => self.released(now),
        };
        Verdict { action, swallow }
    }

    fn pressed(&mut self, now: u64, key: Key) -> Option<Action> {
        let is_bounce = self
            .last_press_at
            .is_some_and(|last| now.saturating_sub(last) < DEBOUNCE_MS);
        let mut press = Press {
            at: now,
            has_started: false,
            is_chord: false,
        };
        let action = if is_bounce {
            None
        } else {
            self.last_press_at = Some(now);
            match self.session {
                SessionView::Idle { ended_at } => {
                    let is_settling =
                        ended_at.is_some_and(|ended| now.saturating_sub(ended) < AFTER_SESSION_MS);
                    if is_settling {
                        None
                    } else {
                        press.has_started = true;
                        self.session = SessionView::Recording;
                        Some(Action::Start {
                            is_tentative: key.is_modifier(),
                        })
                    }
                }
                SessionView::Recording => {
                    self.session = SessionView::Processing;
                    Some(Action::Stop)
                }
                SessionView::Processing | SessionView::Inserting => None,
            }
        };
        self.press = Some(press);
        action
    }

    fn released(&mut self, now: u64) -> Option<Action> {
        let press = self.press.take()?;
        if !press.has_started || press.is_chord || self.session != SessionView::Recording {
            return None;
        }
        let stops = match self.mode {
            VoiceMode::Hold => true,
            VoiceMode::Toggle => false,
            VoiceMode::Auto => now.saturating_sub(press.at) >= HOLD_THRESHOLD_MS,
        };
        if stops {
            self.session = SessionView::Processing;
            Some(Action::Stop)
        } else {
            None
        }
    }

    /// A mouse button or the scroll wheel: with a single modifier held, a click such as
    /// Command+click is a shortcut too. Never swallowed.
    pub(crate) fn on_pointer(&mut self, now: u64) -> Option<Action> {
        if self.is_suspended(now) {
            return None;
        }
        match self.trigger {
            Some(Trigger::Single(key)) if key.is_modifier() => self.on_chord().action,
            _ => None,
        }
    }

    /// The hook was deaf for a while (macOS disabled the tap): `is_trigger_held` is the
    /// system's word on the trigger now. A hold whose release went missing ends as released
    /// now; a hold that goes on stays.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn resync(&mut self, is_trigger_held: bool, now: u64) -> Option<Action> {
        self.is_swallowing_escape = false;
        if is_trigger_held {
            return None;
        }
        self.released(now)
    }

    fn on_chord(&mut self) -> Verdict {
        let Some(press) = self.press.as_mut() else {
            return Verdict::default();
        };
        if press.is_chord {
            return Verdict::default();
        }
        press.is_chord = true;
        let action = (press.has_started && self.session == SessionView::Recording).then(|| {
            self.session = SessionView::Idle { ended_at: None };
            Action::Abort
        });
        Verdict {
            action,
            swallow: false,
        }
    }
}

#[cfg(test)]
mod tests;
