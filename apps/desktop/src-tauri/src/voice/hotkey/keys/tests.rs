use cm_model::{VOICE_NAMED_KEYS, VOICE_SINGLE_MODIFIER_KEYS};

use super::*;

fn hotkey(kind: VoiceHotkeyKind, key: &str, modifiers: &[&str]) -> VoiceHotkey {
    VoiceHotkey {
        kind,
        key: key.to_owned(),
        modifiers: modifiers.iter().map(|&name| name.to_owned()).collect(),
    }
}

fn every_plain_key() -> Vec<String> {
    let mut names: Vec<String> = VOICE_NAMED_KEYS.iter().map(|&n| n.to_owned()).collect();
    names.extend(('A'..='Z').chain('0'..='9').map(String::from));
    names.extend((1..=24).map(|number| format!("F{number}")));
    names
}

#[test]
fn maps_every_key_of_the_vocabulary_on_both_platforms() {
    for name in every_plain_key() {
        assert!(windows::plain_key(&name).is_some(), "{name} on Windows");
        let is_beyond_mac = function_number(&name).is_some_and(|number| number > 20);
        assert_eq!(
            mac::plain_key(&name).is_some(),
            !is_beyond_mac,
            "{name} on a Mac"
        );
    }
    for name in VOICE_SINGLE_MODIFIER_KEYS {
        let expected = *name != "Fn" || cfg!(target_os = "macos");
        assert_eq!(single_modifier(name).is_some(), expected, "{name}");
    }
}

#[test]
fn no_two_keys_share_a_code() {
    for (platform, codes) in [
        (
            "mac",
            every_plain_key()
                .iter()
                .filter_map(|n| mac::plain_key(n))
                .collect::<Vec<_>>(),
        ),
        (
            "windows",
            every_plain_key()
                .iter()
                .filter_map(|n| windows::plain_key(n))
                .collect(),
        ),
    ] {
        let mut unique = codes.clone();
        unique.sort_unstable();
        unique.dedup();
        // On a Mac, PrintScreen, ScrollLock and Pause are F13 to F15.
        let shared = if platform == "mac" { 3 } else { 0 };
        assert_eq!(unique.len() + shared, codes.len(), "{platform}");
    }
}

#[test]
fn reads_function_keys_and_characters_by_name() {
    assert_eq!(windows::plain_key("F1"), Some(0x70));
    assert_eq!(windows::plain_key("F24"), Some(0x87));
    assert_eq!(windows::plain_key("A"), Some(0x41));
    assert_eq!(windows::plain_key("7"), Some(0x37));
    assert_eq!(mac::plain_key("F13"), Some(0x69));
    assert_eq!(mac::plain_key("V"), Some(mac::V));
    for bad in ["F0", "F25", "F01", "a", "AB", "", "Escape", "CapsLock"] {
        assert_eq!(windows::plain_key(bad), None, "{bad}");
        assert_eq!(mac::plain_key(bad), None, "{bad}");
    }
}

#[test]
fn modifier_keys_come_apart_by_side() {
    assert_eq!(mac::key(61), Key::Modifier(ModifierKind::Alt, Side::Right));
    assert_eq!(mac::key(58), Key::Modifier(ModifierKind::Alt, Side::Left));
    assert_eq!(mac::key(54), Key::Modifier(ModifierKind::Meta, Side::Right));
    assert_eq!(
        mac::key(62),
        Key::Modifier(ModifierKind::Control, Side::Right)
    );
    assert_eq!(mac::key(63), Key::Fn);
    assert_eq!(mac::key(mac::ESCAPE), Key::Escape);
    assert_eq!(mac::key(0x69), Key::Code(0x69));
    assert_eq!(
        windows::key(0xA3),
        Key::Modifier(ModifierKind::Control, Side::Right)
    );
    assert_eq!(
        windows::key(0xA5),
        Key::Modifier(ModifierKind::Alt, Side::Right)
    );
    assert_eq!(
        windows::key(0x5C),
        Key::Modifier(ModifierKind::Meta, Side::Right)
    );
    assert_eq!(windows::key(0x41), Key::Code(0x41));
}

#[test]
fn reads_single_keys_and_combinations_of_either_platform() {
    let right_option = Trigger::of(&hotkey(VoiceHotkeyKind::Single, "RightOption", &[]));
    assert_eq!(
        right_option,
        Some(Trigger::Single(Key::Modifier(
            ModifierKind::Alt,
            Side::Right
        )))
    );
    assert_eq!(
        Trigger::of(&hotkey(VoiceHotkeyKind::Single, "RightAlt", &[])),
        right_option
    );
    let mac_combo = Trigger::of(&hotkey(
        VoiceHotkeyKind::Combo,
        "Space",
        &["command", "shift"],
    ));
    let windows_combo = Trigger::of(&hotkey(VoiceHotkeyKind::Combo, "Space", &["win", "shift"]));
    assert_eq!(mac_combo, windows_combo);
    let Some(Trigger::Combo { modifiers, .. }) = mac_combo else {
        panic!("{mac_combo:?}");
    };
    assert_eq!(
        modifiers,
        Modifiers::NONE
            .with(ModifierKind::Meta)
            .with(ModifierKind::Shift)
    );
    for refused in [
        hotkey(VoiceHotkeyKind::Combo, "Space", &[]),
        hotkey(VoiceHotkeyKind::Combo, "RightOption", &["command"]),
        hotkey(VoiceHotkeyKind::Combo, "Space", &["hyper"]),
        hotkey(VoiceHotkeyKind::Single, "RightOption", &["shift"]),
        hotkey(VoiceHotkeyKind::Single, "Escape", &[]),
    ] {
        assert_eq!(Trigger::of(&refused), None, "{refused:?}");
    }
}

#[test]
fn alt_or_windows_held_alone_under_the_hotkey_gets_its_menu_masked() {
    let none = Modifiers::NONE;
    let single = |kind| Trigger::Single(Key::Modifier(kind, Side::Right));
    let right = |kind| Key::Modifier(kind, Side::Right);
    assert!(single(ModifierKind::Alt).needs_menu_mask(right(ModifierKind::Alt), false, none));
    assert!(single(ModifierKind::Meta).needs_menu_mask(right(ModifierKind::Meta), false, none));
    assert!(!single(ModifierKind::Control).needs_menu_mask(
        right(ModifierKind::Control),
        false,
        none
    ));
    assert!(!single(ModifierKind::Alt).needs_menu_mask(Key::Code(0x41), false, none));
    assert!(!Trigger::Single(Key::Code(0x7C)).needs_menu_mask(Key::Code(0x7C), true, none));
    // Alt+Space: Windows sees Alt go down and up with nothing between once Space is swallowed.
    let space = Key::Code(0x20);
    let alt_space = Trigger::Combo {
        modifiers: none.with(ModifierKind::Alt),
        key: space,
    };
    let alt = none.with(ModifierKind::Alt);
    assert!(alt_space.needs_menu_mask(space, true, alt));
    assert!(!alt_space.needs_menu_mask(space, false, alt));
    let ctrl_space = Trigger::Combo {
        modifiers: none.with(ModifierKind::Control),
        key: space,
    };
    assert!(!ctrl_space.needs_menu_mask(space, true, none.with(ModifierKind::Control)));
    assert!(none.with(ModifierKind::Meta).contains(ModifierKind::Meta));
    assert!(!none.with(ModifierKind::Meta).contains(ModifierKind::Alt));
}
