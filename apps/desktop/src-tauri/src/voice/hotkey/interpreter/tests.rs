use super::super::keys::{ModifierKind, Side};
use super::*;

const RIGHT_OPTION: Key = Key::Modifier(ModifierKind::Alt, Side::Right);
const LEFT_OPTION: Key = Key::Modifier(ModifierKind::Alt, Side::Left);
const SHIFT: Key = Key::Modifier(ModifierKind::Shift, Side::Left);
const LETTER_E: Key = Key::Code(0x0E);
const F13: Key = Key::Code(0x69);
const SPACE: Key = Key::Code(0x31);

fn start() -> Option<Action> {
    Some(Action::Start { is_tentative: true })
}

struct Keyboard {
    interpreter: Interpreter,
    held: Modifiers,
}

impl Keyboard {
    fn new(trigger: Trigger, mode: VoiceMode) -> Self {
        let mut interpreter = Interpreter::default();
        interpreter.configure(Some(trigger), mode);
        Self {
            interpreter,
            held: Modifiers::NONE,
        }
    }

    fn single(mode: VoiceMode) -> Self {
        Self::new(Trigger::Single(RIGHT_OPTION), mode)
    }

    fn event(&mut self, key: Key, is_down: bool, is_repeat: bool, at: u64) -> Verdict {
        if let Key::Modifier(kind, _) = key {
            self.held = if is_down {
                self.held.with(kind)
            } else {
                self.held.without(kind)
            };
        }
        let event = KeyEvent {
            key,
            is_down,
            is_repeat,
            modifiers: self.held,
        };
        self.interpreter.on_key(event, at)
    }

    fn down(&mut self, key: Key, at: u64) -> Verdict {
        self.event(key, true, false, at)
    }

    fn up(&mut self, key: Key, at: u64) -> Verdict {
        self.event(key, false, false, at)
    }

    fn tap(&mut self, key: Key, at: u64, length: u64) -> [Option<Action>; 2] {
        [self.down(key, at).action, self.up(key, at + length).action]
    }

    /// The session caught up: it is in `view` now.
    fn session(&mut self, view: SessionView) {
        self.interpreter.session_changed(view);
    }
}

#[test]
fn auto_holding_past_the_threshold_talks_until_release() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 1_000, 300),
        [start(), Some(Action::Stop)]
    );
}

#[test]
fn auto_a_quick_tap_toggles_until_the_next_press() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_000, 299), [start(), None]);
    keyboard.session(SessionView::Recording);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 4_000, 900),
        [Some(Action::Stop), None]
    );
}

#[test]
fn toggle_every_press_starts_or_stops() {
    let mut keyboard = Keyboard::single(VoiceMode::Toggle);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_000, 2_000), [start(), None]);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 5_000, 50),
        [Some(Action::Stop), None]
    );
}

#[test]
fn hold_even_a_short_press_stops_on_release() {
    let mut keyboard = Keyboard::single(VoiceMode::Hold);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 1_000, 120),
        [start(), Some(Action::Stop)]
    );
    // A press while recording (begun by the microphone button) stops it.
    keyboard.session(SessionView::Idle {
        ended_at: Some(1_200),
    });
    keyboard.session(SessionView::Recording);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 9_000, 50),
        [Some(Action::Stop), None]
    );
}

#[test]
fn a_shortcut_with_the_single_modifier_aborts_and_passes_through() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(keyboard.down(RIGHT_OPTION, 1_000).action, start());
    let chord = keyboard.down(LETTER_E, 1_080);
    assert_eq!(chord.action, Some(Action::Abort));
    assert!(!chord.swallow);
    assert_eq!(keyboard.up(LETTER_E, 1_120).action, None);
    // A second letter in the same hold does nothing more; neither does the release, even
    // after the hold threshold.
    assert_eq!(keyboard.down(LETTER_E, 1_200).action, None);
    assert_eq!(keyboard.up(RIGHT_OPTION, 1_600).action, None);
    // Another modifier counts as a shortcut as well (Option+Shift+K).
    keyboard.session(SessionView::Idle { ended_at: None });
    assert_eq!(keyboard.down(RIGHT_OPTION, 3_000).action, start());
    assert_eq!(keyboard.down(SHIFT, 3_050).action, Some(Action::Abort));
}

#[test]
fn the_other_side_of_the_modifier_is_another_key() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    let left = keyboard.down(LEFT_OPTION, 1_000);
    assert_eq!(left, Verdict::default());
    assert_eq!(keyboard.up(LEFT_OPTION, 1_400), Verdict::default());
}

#[test]
fn keys_typed_while_toggled_on_are_not_shortcuts() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_000, 100), [start(), None]);
    assert_eq!(keyboard.down(LETTER_E, 2_000).action, None);
    assert_eq!(keyboard.up(LETTER_E, 2_050).action, None);
}

#[test]
fn single_modifiers_are_never_swallowed_and_other_single_keys_always_are() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert!(!keyboard.down(RIGHT_OPTION, 1_000).swallow);
    assert!(!keyboard.up(RIGHT_OPTION, 1_500).swallow);
    let mut keyboard = Keyboard::new(Trigger::Single(F13), VoiceMode::Auto);
    let pressed = keyboard.down(F13, 1_000);
    assert_eq!(
        pressed.action,
        Some(Action::Start {
            is_tentative: false
        })
    );
    assert!(pressed.swallow);
    assert!(keyboard.event(F13, true, true, 1_400).swallow);
    let released = keyboard.up(F13, 1_500);
    assert_eq!(released.action, Some(Action::Stop));
    assert!(released.swallow);
    // A key other than a single modifier makes no shortcut while held.
    keyboard.session(SessionView::Idle { ended_at: None });
    assert_eq!(keyboard.down(F13, 3_000).action, start_untentative());
    assert_eq!(keyboard.down(LETTER_E, 3_050), Verdict::default());
}

fn start_untentative() -> Option<Action> {
    Some(Action::Start {
        is_tentative: false,
    })
}

#[test]
fn a_combination_needs_exactly_its_modifiers_and_is_swallowed() {
    let trigger = Trigger::Combo {
        modifiers: Modifiers::NONE
            .with(ModifierKind::Meta)
            .with(ModifierKind::Shift),
        key: SPACE,
    };
    let command = Key::Modifier(ModifierKind::Meta, Side::Left);
    let mut keyboard = Keyboard::new(trigger, VoiceMode::Auto);
    // Space alone, and with only Command, belongs to the app.
    assert_eq!(keyboard.down(SPACE, 1_000), Verdict::default());
    assert_eq!(keyboard.up(SPACE, 1_050), Verdict::default());
    keyboard.down(command, 2_000);
    assert_eq!(keyboard.down(SPACE, 2_100), Verdict::default());
    assert_eq!(keyboard.up(SPACE, 2_150), Verdict::default());
    // Command+Shift+Space starts; its modifiers pass, its key does not.
    assert!(!keyboard.down(SHIFT, 3_000).swallow);
    let pressed = keyboard.down(SPACE, 3_100);
    assert_eq!(pressed.action, start_untentative());
    assert!(pressed.swallow);
    assert!(keyboard.event(SPACE, true, true, 3_500).swallow);
    // Letting go of a modifier first still ends the hold on the key's release.
    assert!(!keyboard.up(SHIFT, 3_600).swallow);
    let released = keyboard.up(SPACE, 3_700);
    assert_eq!(released.action, Some(Action::Stop));
    assert!(released.swallow);
    // With a third modifier it is someone else's shortcut.
    keyboard.session(SessionView::Idle { ended_at: None });
    keyboard.down(SHIFT, 6_000);
    keyboard.down(Key::Modifier(ModifierKind::Control, Side::Left), 6_010);
    assert_eq!(keyboard.down(SPACE, 6_100), Verdict::default());
}

#[test]
fn presses_within_the_debounce_are_ignored_with_their_release() {
    let mut keyboard = Keyboard::single(VoiceMode::Toggle);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_000, 20), [start(), None]);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_100, 20), [None, None]);
    // Measured from the last press that counted, not from the bounces.
    assert_eq!(keyboard.tap(RIGHT_OPTION, 1_199, 20), [None, None]);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 1_200, 20),
        [Some(Action::Stop), None]
    );
}

#[test]
fn presses_right_after_a_session_ended_are_ignored() {
    let mut keyboard = Keyboard::single(VoiceMode::Toggle);
    keyboard.session(SessionView::Idle {
        ended_at: Some(10_000),
    });
    assert_eq!(keyboard.tap(RIGHT_OPTION, 10_399, 30), [None, None]);
    assert_eq!(keyboard.tap(RIGHT_OPTION, 10_700, 30), [start(), None]);
}

#[test]
fn presses_while_processing_or_inserting_are_ignored() {
    for view in [SessionView::Processing, SessionView::Inserting] {
        let mut keyboard = Keyboard::single(VoiceMode::Auto);
        keyboard.session(view);
        assert_eq!(
            keyboard.tap(RIGHT_OPTION, 1_000, 500),
            [None, None],
            "{view:?}"
        );
    }
}

#[test]
fn escape_cancels_recording_and_processing_and_is_swallowed() {
    let mut keyboard = Keyboard::single(VoiceMode::Toggle);
    keyboard.tap(RIGHT_OPTION, 1_000, 50);
    let escape = keyboard.down(Key::Escape, 2_000);
    assert_eq!(escape.action, Some(Action::Cancel));
    assert!(escape.swallow);
    assert!(keyboard.event(Key::Escape, true, true, 2_300).swallow);
    assert!(keyboard.up(Key::Escape, 2_400).swallow);
    // Idle again: Esc is the app's.
    assert_eq!(keyboard.down(Key::Escape, 3_000), Verdict::default());
    assert_eq!(keyboard.up(Key::Escape, 3_050), Verdict::default());
    keyboard.session(SessionView::Processing);
    assert_eq!(
        keyboard.down(Key::Escape, 4_000).action,
        Some(Action::Cancel)
    );
    keyboard.up(Key::Escape, 4_050);
    // Too late once the text goes in.
    keyboard.session(SessionView::Inserting);
    assert_eq!(keyboard.down(Key::Escape, 5_000), Verdict::default());
}

#[test]
fn without_a_trigger_only_escape_is_heard() {
    let mut interpreter = Interpreter::default();
    interpreter.session_changed(SessionView::Recording);
    let event = |key| KeyEvent {
        key,
        is_down: true,
        is_repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(
        interpreter.on_key(event(RIGHT_OPTION), 1_000),
        Verdict::default()
    );
    assert_eq!(
        interpreter.on_key(event(Key::Escape), 1_100).action,
        Some(Action::Cancel)
    );
}

#[test]
fn a_suspended_hotkey_lets_every_key_pass_until_it_lapses() {
    let combo = Trigger::Combo {
        modifiers: Modifiers::NONE.with(ModifierKind::Meta),
        key: SPACE,
    };
    let command = Key::Modifier(ModifierKind::Meta, Side::Left);
    let mut keyboard = Keyboard::new(combo, VoiceMode::Auto);
    keyboard.session(SessionView::Recording);
    keyboard.interpreter.suspend(true, 1_000);
    keyboard.down(command, 1_100);
    // The settings page sees the combination and Esc; nothing starts, stops or cancels.
    assert_eq!(keyboard.down(SPACE, 1_200), Verdict::default());
    assert_eq!(keyboard.up(SPACE, 1_300), Verdict::default());
    assert_eq!(keyboard.down(Key::Escape, 1_400), Verdict::default());
    assert_eq!(keyboard.up(Key::Escape, 1_450), Verdict::default());
    // Renewed, it lasts another 30 s from then.
    keyboard.interpreter.suspend(true, 20_000);
    assert_eq!(keyboard.down(SPACE, 49_999), Verdict::default());
    assert_eq!(keyboard.up(SPACE, 49_999), Verdict::default());
    // Not renewed: back by itself.
    let pressed = keyboard.down(SPACE, 50_000);
    assert_eq!(pressed.action, Some(Action::Stop));
    assert!(pressed.swallow);
    keyboard.up(SPACE, 50_100);
    // Lifted at once on request.
    keyboard.session(SessionView::Idle { ended_at: None });
    keyboard.interpreter.suspend(true, 60_000);
    keyboard.interpreter.suspend(false, 60_500);
    assert_eq!(keyboard.down(SPACE, 61_000).action, start_untentative());
}

#[test]
fn a_lost_release_does_not_stick_the_key() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(keyboard.down(RIGHT_OPTION, 1_000).action, start());
    // The tap was disabled while the key went up.
    keyboard.interpreter.forget_held_keys();
    keyboard.session(SessionView::Recording);
    assert_eq!(
        keyboard.tap(RIGHT_OPTION, 5_000, 40),
        [Some(Action::Stop), None]
    );
    // A second press without a release in between (the hook missed it) is a press of its own.
    keyboard.session(SessionView::Idle { ended_at: None });
    assert_eq!(keyboard.down(RIGHT_OPTION, 8_000).action, start());
    keyboard.session(SessionView::Recording);
    assert_eq!(
        keyboard.down(RIGHT_OPTION, 9_000).action,
        Some(Action::Stop)
    );
    assert_eq!(keyboard.up(RIGHT_OPTION, 9_100).action, None);
}

#[test]
fn a_hold_whose_release_went_missing_ends_when_the_hook_hears_again() {
    let mut keyboard = Keyboard::single(VoiceMode::Hold);
    assert_eq!(keyboard.down(RIGHT_OPTION, 1_000).action, start());
    keyboard.session(SessionView::Recording);
    // The tap comes back and the key is no longer down: the hold is over.
    assert_eq!(
        keyboard.interpreter.resync(false, 4_000),
        Some(Action::Stop)
    );
    // Still held: nothing changes, and the release still ends it.
    keyboard.session(SessionView::Idle { ended_at: None });
    assert_eq!(keyboard.down(RIGHT_OPTION, 6_000).action, start());
    keyboard.session(SessionView::Recording);
    assert_eq!(keyboard.interpreter.resync(true, 7_000), None);
    assert_eq!(keyboard.up(RIGHT_OPTION, 8_000).action, Some(Action::Stop));
    // Nothing held at all: nothing to end.
    assert_eq!(keyboard.interpreter.resync(false, 9_000), None);
}

#[test]
fn a_click_or_scroll_with_the_single_modifier_held_is_a_shortcut() {
    let mut keyboard = Keyboard::single(VoiceMode::Auto);
    assert_eq!(keyboard.down(RIGHT_OPTION, 1_000).action, start());
    assert_eq!(keyboard.interpreter.on_pointer(1_050), Some(Action::Abort));
    assert_eq!(keyboard.up(RIGHT_OPTION, 1_600).action, None);
    // Clicks without the key held, or with a combination as the trigger, are nobody's business.
    assert_eq!(keyboard.interpreter.on_pointer(2_000), None);
    let mut combo = Keyboard::new(
        Trigger::Combo {
            modifiers: Modifiers::NONE.with(ModifierKind::Meta),
            key: SPACE,
        },
        VoiceMode::Auto,
    );
    combo.down(Key::Modifier(ModifierKind::Meta, Side::Left), 1_000);
    assert_eq!(combo.down(SPACE, 1_100).action, start_untentative());
    assert_eq!(combo.interpreter.on_pointer(1_200), None);
}

#[test]
fn a_session_that_failed_at_once_ignores_the_release() {
    let mut keyboard = Keyboard::single(VoiceMode::Hold);
    assert_eq!(keyboard.down(RIGHT_OPTION, 1_000).action, start());
    keyboard.session(SessionView::Idle {
        ended_at: Some(1_010),
    });
    assert_eq!(keyboard.up(RIGHT_OPTION, 1_500).action, None);
}
