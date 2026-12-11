//! The hotkey's keys: the names `Preferences.voice.hotkey` uses (cm-model's vocabulary,
//! `docs/voice-input.md` 〈快捷鍵的鍵名〉) and the platform's key codes, by US key position.

use cm_model::{VoiceHotkey, VoiceHotkeyKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ModifierKind {
    Shift,
    Control,
    /// Option on a Mac.
    Alt,
    /// Command on a Mac, the Windows key on Windows.
    Meta,
}

impl ModifierKind {
    const fn bit(self) -> u8 {
        match self {
            Self::Shift => 1,
            Self::Control => 2,
            Self::Alt => 4,
            Self::Meta => 8,
        }
    }

    /// Either platform's name in a combination.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "shift" => Self::Shift,
            "control" | "ctrl" => Self::Control,
            "option" | "alt" => Self::Alt,
            "command" | "win" => Self::Meta,
            _ => return None,
        })
    }
}

/// The modifiers held, whichever side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Modifiers(u8);

impl Modifiers {
    pub(crate) const NONE: Self = Self(0);

    #[must_use]
    pub(crate) const fn with(self, kind: ModifierKind) -> Self {
        Self(self.0 | kind.bit())
    }

    #[must_use]
    #[cfg(test)]
    pub(crate) const fn without(self, kind: ModifierKind) -> Self {
        Self(self.0 & !kind.bit())
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) const fn contains(self, kind: ModifierKind) -> bool {
        self.0 & kind.bit() != 0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Modifier(ModifierKind, Side),
    /// The Mac's Fn (Globe) key.
    Fn,
    Escape,
    /// Any other key: a macOS virtual key code or a Windows virtual-key code.
    Code(u16),
}

impl Key {
    pub(crate) fn is_modifier(self) -> bool {
        matches!(self, Self::Modifier(..) | Self::Fn)
    }
}

/// What starts and stops a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// One key: a modifier of one side, Fn, or a key that is not a modifier.
    Single(Key),
    /// Exactly these modifiers, of either side, held while `key` goes down.
    Combo { modifiers: Modifiers, key: Key },
}

impl Trigger {
    /// The trigger `hotkey` names on this computer; `None` for a key it lacks (Fn on
    /// Windows, F21 on a Mac) or a setting cm-model would not have accepted.
    pub(crate) fn of(hotkey: &VoiceHotkey) -> Option<Self> {
        match hotkey.kind {
            VoiceHotkeyKind::Single if hotkey.modifiers.is_empty() => single_modifier(&hotkey.key)
                .or_else(|| plain_key(&hotkey.key).map(Key::Code))
                .map(Self::Single),
            VoiceHotkeyKind::Single => None,
            VoiceHotkeyKind::Combo => {
                let mut modifiers = Modifiers::NONE;
                for name in &hotkey.modifiers {
                    modifiers = modifiers.with(ModifierKind::named(name)?);
                }
                if modifiers.is_empty() {
                    return None;
                }
                let key = Key::Code(plain_key(&hotkey.key)?);
                Some(Self::Combo { modifiers, key })
            }
        }
    }

    /// Right Option on a Mac, right Ctrl on Windows.
    pub(crate) fn platform_default() -> Self {
        let kind = if cfg!(windows) {
            ModifierKind::Control
        } else {
            ModifierKind::Alt
        };
        Self::Single(Key::Modifier(kind, Side::Right))
    }

    /// Windows: whether a press of `key` leaves Alt or the Windows key held without another key
    /// Windows sees, which opens the app's menu bar or the Start menu on release. That is the
    /// lone Alt or Windows trigger, and a combination whose swallowed key had them held.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn needs_menu_mask(self, key: Key, is_swallowed: bool, held: Modifiers) -> bool {
        match self {
            Self::Single(trigger) => {
                trigger == key
                    && matches!(
                        trigger,
                        Key::Modifier(ModifierKind::Alt | ModifierKind::Meta, _)
                    )
            }
            Self::Combo { key: trigger, .. } => {
                trigger == key
                    && is_swallowed
                    && (held.contains(ModifierKind::Alt) || held.contains(ModifierKind::Meta))
            }
        }
    }
}

fn single_modifier(name: &str) -> Option<Key> {
    use ModifierKind::{Alt, Control, Meta, Shift};
    let (kind, side) = match name {
        "LeftOption" => (Alt, Side::Left),
        "RightOption" | "RightAlt" => (Alt, Side::Right),
        "LeftCommand" => (Meta, Side::Left),
        "RightCommand" => (Meta, Side::Right),
        "LeftControl" => (Control, Side::Left),
        "RightControl" => (Control, Side::Right),
        "LeftShift" => (Shift, Side::Left),
        "RightShift" => (Shift, Side::Right),
        "Fn" if cfg!(target_os = "macos") => return Some(Key::Fn),
        _ => return None,
    };
    Some(Key::Modifier(kind, side))
}

#[cfg(target_os = "macos")]
fn plain_key(name: &str) -> Option<u16> {
    mac::plain_key(name)
}

#[cfg(windows)]
fn plain_key(name: &str) -> Option<u16> {
    windows::plain_key(name)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn plain_key(_name: &str) -> Option<u16> {
    None
}

/// A letter `A`–`Z` or digit `0`–`9`.
fn character(name: &str) -> Option<char> {
    match name.as_bytes() {
        [byte] if byte.is_ascii_uppercase() || byte.is_ascii_digit() => Some(char::from(*byte)),
        _ => None,
    }
}

/// The number of `F1`–`F24`.
fn function_number(name: &str) -> Option<u8> {
    let digits = name.strip_prefix('F')?;
    if digits.is_empty() || digits.len() > 2 || digits.starts_with('0') {
        return None;
    }
    digits
        .parse::<u8>()
        .ok()
        .filter(|number| (1..=24).contains(number))
}

/// macOS virtual key codes (`kVK_*` in Carbon's Events.h).
#[cfg(any(target_os = "macos", test))]
pub(crate) mod mac {
    #![cfg_attr(not(target_os = "macos"), allow(dead_code))]

    use super::{Key, ModifierKind, Side, character, function_number};

    pub(crate) const ESCAPE: u16 = 0x35;
    pub(crate) const V: u16 = 0x09;

    /// The key a keyboard event's code names.
    pub(crate) fn key(code: u16) -> Key {
        use ModifierKind::{Alt, Control, Meta, Shift};
        match code {
            ESCAPE => Key::Escape,
            54 => Key::Modifier(Meta, Side::Right),
            55 => Key::Modifier(Meta, Side::Left),
            56 => Key::Modifier(Shift, Side::Left),
            58 => Key::Modifier(Alt, Side::Left),
            59 => Key::Modifier(Control, Side::Left),
            60 => Key::Modifier(Shift, Side::Right),
            61 => Key::Modifier(Alt, Side::Right),
            62 => Key::Modifier(Control, Side::Right),
            63 => Key::Fn,
            other => Key::Code(other),
        }
    }

    pub(crate) fn plain_key(name: &str) -> Option<u16> {
        if let Some(character) = character(name) {
            return character_code(character);
        }
        if let Some(number) = function_number(name) {
            return function_code(number);
        }
        Some(match name {
            "Space" => 0x31,
            "Tab" => 0x30,
            "Enter" => 0x24,
            "Backspace" => 0x33,
            "Delete" => 0x75,
            // Macs have no Insert; Help sits in its place on extended keyboards.
            "Insert" => 0x72,
            "Home" => 0x73,
            "End" => 0x77,
            "PageUp" => 0x74,
            "PageDown" => 0x79,
            "ArrowLeft" => 0x7B,
            "ArrowRight" => 0x7C,
            "ArrowDown" => 0x7D,
            "ArrowUp" => 0x7E,
            "Minus" => 0x1B,
            "Equal" => 0x18,
            "LeftBracket" => 0x21,
            "RightBracket" => 0x1E,
            "Backslash" => 0x2A,
            "Semicolon" => 0x29,
            "Quote" => 0x27,
            "Comma" => 0x2B,
            "Period" => 0x2F,
            "Slash" => 0x2C,
            "Backquote" => 0x32,
            // The keys in those places on a PC keyboard reach a Mac as F13 to F15.
            "PrintScreen" => 0x69,
            "ScrollLock" => 0x6B,
            "Pause" => 0x71,
            _ => return None,
        })
    }

    fn function_code(number: u8) -> Option<u16> {
        const CODES: [u16; 20] = [
            0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B,
            0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
        ];
        CODES.get(usize::from(number).checked_sub(1)?).copied()
    }

    fn character_code(character: char) -> Option<u16> {
        Some(match character {
            'A' => 0x00,
            'S' => 0x01,
            'D' => 0x02,
            'F' => 0x03,
            'H' => 0x04,
            'G' => 0x05,
            'Z' => 0x06,
            'X' => 0x07,
            'C' => 0x08,
            'V' => V,
            'B' => 0x0B,
            'Q' => 0x0C,
            'W' => 0x0D,
            'E' => 0x0E,
            'R' => 0x0F,
            'Y' => 0x10,
            'T' => 0x11,
            '1' => 0x12,
            '2' => 0x13,
            '3' => 0x14,
            '4' => 0x15,
            '6' => 0x16,
            '5' => 0x17,
            '9' => 0x19,
            '7' => 0x1A,
            '8' => 0x1C,
            '0' => 0x1D,
            'O' => 0x1F,
            'U' => 0x20,
            'I' => 0x22,
            'P' => 0x23,
            'L' => 0x25,
            'J' => 0x26,
            'K' => 0x28,
            'N' => 0x2D,
            'M' => 0x2E,
            _ => return None,
        })
    }
}

/// Windows virtual-key codes, as a low-level keyboard hook reports them.
#[cfg(any(windows, test))]
pub(crate) mod windows {
    #![cfg_attr(not(windows), allow(dead_code))]

    use super::{Key, ModifierKind, Side, character, function_number};

    pub(crate) const ESCAPE: u16 = 0x1B;
    pub(crate) const CONTROL: u16 = 0x11;
    pub(crate) const V: u16 = 0x56;
    /// Unassigned: pressed under a lone Alt or Windows key so its release opens no menu.
    pub(crate) const MENU_MASK: u16 = 0xE8;

    pub(crate) fn key(code: u16) -> Key {
        use ModifierKind::{Alt, Control, Meta, Shift};
        match code {
            ESCAPE => Key::Escape,
            0xA0 | 0x10 => Key::Modifier(Shift, Side::Left),
            0xA1 => Key::Modifier(Shift, Side::Right),
            0xA2 | CONTROL => Key::Modifier(Control, Side::Left),
            0xA3 => Key::Modifier(Control, Side::Right),
            0xA4 | 0x12 => Key::Modifier(Alt, Side::Left),
            0xA5 => Key::Modifier(Alt, Side::Right),
            0x5B => Key::Modifier(Meta, Side::Left),
            0x5C => Key::Modifier(Meta, Side::Right),
            other => Key::Code(other),
        }
    }

    pub(crate) fn plain_key(name: &str) -> Option<u16> {
        if let Some(character) = character(name) {
            return Some(character as u16);
        }
        if let Some(number) = function_number(name) {
            return Some(0x6F + u16::from(number));
        }
        Some(match name {
            "Space" => 0x20,
            "Tab" => 0x09,
            "Enter" => 0x0D,
            "Backspace" => 0x08,
            "Delete" => 0x2E,
            "Insert" => 0x2D,
            "Home" => 0x24,
            "End" => 0x23,
            "PageUp" => 0x21,
            "PageDown" => 0x22,
            "ArrowLeft" => 0x25,
            "ArrowUp" => 0x26,
            "ArrowRight" => 0x27,
            "ArrowDown" => 0x28,
            "Minus" => 0xBD,
            "Equal" => 0xBB,
            "LeftBracket" => 0xDB,
            "RightBracket" => 0xDD,
            "Backslash" => 0xDC,
            "Semicolon" => 0xBA,
            "Quote" => 0xDE,
            "Comma" => 0xBC,
            "Period" => 0xBE,
            "Slash" => 0xBF,
            "Backquote" => 0xC0,
            "PrintScreen" => 0x2C,
            "ScrollLock" => 0x91,
            "Pause" => 0x13,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
