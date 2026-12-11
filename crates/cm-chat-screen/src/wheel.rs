//! A phone's mouse wheel, as the bytes xterm would send for one wheel step over the centre of the
//! screen. Full-screen programs such as Claude Code keep no scrollback in the terminal: they
//! scroll their own transcript when the terminal reports the wheel, in whichever encoding they
//! asked for. Without mouse reporting nothing is sent.

/// How the program asked for mouse reports: `ESC [ ? 1000 h` (or `1002`, `1003`) for any, and
/// the encoding of `1006` (SGR) or `1005` (UTF-8) over the X10 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseReports {
    /// No reports, or only X10's own clicks (`?9`), which never carry the wheel.
    #[default]
    Off,
    /// `ESC [ M` and three bytes, each value plus 32.
    X10,
    /// As X10, with values past 95 written as UTF-8.
    Utf8,
    /// `ESC [ < button ; x ; y M`.
    Sgr,
}

/// One step of the wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    Up,
    Down,
}

impl Wheel {
    fn button(self) -> u32 {
        match self {
            Self::Up => 64,
            Self::Down => 65,
        }
    }
}

/// The largest value X10's single bytes carry.
const X10_MAX: u32 = 255 - 32;
/// The largest value UTF-8 reports carry (xterm's limit).
const UTF8_MAX: u32 = 2015;

/// The bytes of one wheel step at the centre of a `cols` by `rows` screen; none while the
/// program takes no reports.
pub fn wheel_bytes(wheel: Wheel, reports: MouseReports, (cols, rows): (u16, u16)) -> Vec<u8> {
    let centre = |side: u16| u32::from(side).div_ceil(2).max(1);
    let (x, y) = (centre(cols), centre(rows));
    let button = wheel.button();
    match reports {
        MouseReports::Off => Vec::new(),
        MouseReports::Sgr => format!("\x1b[<{button};{x};{y}M").into_bytes(),
        MouseReports::X10 => {
            let byte = |value: u32| u8::try_from(value.min(X10_MAX) + 32).unwrap_or(u8::MAX);
            vec![0x1b, b'[', b'M', byte(button), byte(x), byte(y)]
        }
        MouseReports::Utf8 => {
            let mut bytes = b"\x1b[M".to_vec();
            for value in [button, x, y] {
                let code = value.min(UTF8_MAX) + 32;
                let character = char::from_u32(code).unwrap_or(' ');
                let mut buffer = [0; 4];
                bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
            bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_names_the_wheel_button_at_the_centre() {
        assert_eq!(
            wheel_bytes(Wheel::Up, MouseReports::Sgr, (46, 20)),
            b"\x1b[<64;23;10M"
        );
        assert_eq!(
            wheel_bytes(Wheel::Down, MouseReports::Sgr, (121, 41)),
            b"\x1b[<65;61;21M"
        );
    }

    #[test]
    fn x10_adds_32_to_each_value() {
        assert_eq!(
            wheel_bytes(Wheel::Up, MouseReports::X10, (80, 24)),
            [0x1b, b'[', b'M', 96, 72, 44]
        );
        assert_eq!(
            wheel_bytes(Wheel::Down, MouseReports::X10, (400, 200)),
            [0x1b, b'[', b'M', 97, 232, 132]
        );
    }

    #[test]
    fn utf8_writes_large_values_as_characters() {
        let bytes = wheel_bytes(Wheel::Up, MouseReports::Utf8, (400, 200));
        assert_eq!(&bytes[..4], b"\x1b[M`");
        assert_eq!(&bytes[4..], "\u{e8}\u{84}".as_bytes());
        assert_eq!(
            wheel_bytes(Wheel::Up, MouseReports::Utf8, (80, 24)),
            wheel_bytes(Wheel::Up, MouseReports::X10, (80, 24))
        );
    }

    #[test]
    fn nothing_goes_without_reports() {
        assert!(wheel_bytes(Wheel::Up, MouseReports::Off, (80, 24)).is_empty());
    }
}
