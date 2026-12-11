//! The parsers at a phone's width: while a phone has the terminal it is 30 to 50 columns wide,
//! and Claude Code draws everything again for it (`docs/daemon-chat/remote.md`, 終端機跟著手機).
//! No recording of the CLI at those widths exists, so each transcribed real-CLI screen is laid
//! out again at 30, 40 and 46 columns the way Ink lays text out: its rules drawn across the new
//! width, every other row wrapped at word boundaries (words longer than the width broken), each
//! wrapped row's rest indented under its text, past the row's own indent and any `⎿`, `❯`, `>`
//! or option number in front (Ink puts those in a box of their own beside the text). What each
//! parser concludes must be what the app's
//! tests expect of the screen at 80 columns; where a conclusion depends on the layout alone (how
//! many rows a dialog has), only what it means is checked.

mod common;

use cm_chat_screen::Screen;
use cm_chat_screen::confirm_dialog::{self, DialogAction, dialog_at_bottom, effort_decision};
use cm_chat_screen::fast_mode::{self, fast_refusals, fast_words};
use cm_chat_screen::image_marker::{self, attached_images};
use cm_chat_screen::mode_footer::{self, ChatMode, parse_mode};
use cm_chat_screen::model_dialog::{self, parse_model_dialog};
use cm_chat_screen::ultracode::{self, UltracodeOutcome, parse_ultracode_outcome};
use common::Tape;

/// The widths a phone gives the terminal: the narrowest it may, and two common ones.
const WIDTHS: [u16; 3] = [30, 40, 46];
/// A phone held upright with its keyboard down.
const ROWS: u16 = 40;

/// The cells `text` takes, as the terminal counts them.
fn width(text: &str) -> usize {
    let mut screen = Screen::new(400, 1).expect("a size within bounds");
    screen.feed(text.as_bytes());
    usize::from(screen.cursor().col)
}

fn char_width(character: char) -> usize {
    width(character.encode_utf8(&mut [0; 4]))
}

fn is_rule(row: &str) -> bool {
    let trimmed = row.trim();
    trimmed.chars().count() >= 8 && trimmed.chars().all(|character| character == '─')
}

/// What a row's text is drawn after: its indent, then a marker in a box of its own.
fn lead(row: &str) -> usize {
    let indent = row.len() - row.trim_start_matches(' ').len();
    let mut rest = &row[indent..];
    let mut taken = indent;
    for marker in ["⎿", "❯", ">", "▸"] {
        if let Some(after) = rest.strip_prefix(marker) {
            let spaces = after.len() - after.trim_start_matches(' ').len();
            if spaces > 0 {
                taken += marker.len() + spaces;
                rest = &after[spaces..];
            }
            break;
        }
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 && rest[digits..].starts_with(". ") {
        let after = &rest[digits + 1..];
        taken += digits + 1 + after.len() - after.trim_start_matches(' ').len();
    }
    width(&row[..taken])
}

/// `row` laid out again at `cols`, as Ink's `wrap-ansi` with `hard` wraps it.
fn wrap(row: &str, cols: usize) -> Vec<String> {
    let indent: String = row
        .chars()
        .take_while(|character| *character == ' ')
        .collect();
    if is_rule(row) {
        return vec![format!("{indent}{}", "─".repeat(cols - indent.len()))];
    }
    let hanging = " ".repeat(lead(row).min(cols / 2));
    let mut rows = Vec::new();
    let mut line = indent.clone();
    // Where the current row's text starts: a word before it needs no space.
    let mut text_at = indent.len();
    for word in row[indent.len()..].split(' ') {
        let gap = usize::from(width(&line) > text_at);
        if width(&line) + gap + width(word) <= cols {
            if gap == 1 {
                line.push(' ');
            }
            line.push_str(word);
            continue;
        }
        if width(&line) > text_at {
            rows.push(std::mem::replace(&mut line, hanging.clone()));
            text_at = hanging.len();
        }
        for character in word.chars() {
            if width(&line) + char_width(character) > cols {
                rows.push(std::mem::replace(&mut line, hanging.clone()));
                text_at = hanging.len();
            }
            line.push(character);
        }
    }
    rows.push(line);
    rows
}

fn laid_out(source: &[String], cols: u16) -> Screen {
    let rows: Vec<String> = source
        .iter()
        .flat_map(|row| wrap(row, usize::from(cols)))
        .collect();
    let mut screen = Screen::new(cols, ROWS).expect("a phone's size is within bounds");
    screen.feed(format!("\x1b[H\x1b[2J{}", rows.join("\r\n")).as_bytes());
    screen
}

fn names(screen: &Screen) -> Vec<String> {
    parse_model_dialog(&screen.tail(model_dialog::TAIL_ROWS))
        .into_iter()
        .map(|choice| choice.name)
        .collect()
}

/// What each screen means, read at a phone's width.
fn check_narrow(name: &str, screen: &Screen) -> bool {
    let mode = || parse_mode(&screen.tail(mode_footer::TAIL_ROWS));
    let dialog = || dialog_at_bottom(&screen.tail(confirm_dialog::TAIL_ROWS));
    let decide = |level: &str| dialog().and_then(|rows| effort_decision(&rows, level));
    let first_row = || dialog().and_then(|rows| rows.first().cloned());
    let outcome = || parse_ultracode_outcome(&screen.tail(ultracode::TAIL_ROWS));
    let refused = |sentence: &str| {
        Some(UltracodeOutcome::Refused {
            sentence: sentence.into(),
        })
    };
    let fast_tail = || screen.tail(fast_mode::TAIL_ROWS);
    match name {
        "mode accept edits" => mode() == Some(ChatMode::AcceptEdits),
        "mode plan" => mode() == Some(ChatMode::Plan),
        "mode auto" => mode() == Some(ChatMode::Auto),
        "mode bypass" => mode() == Some(ChatMode::Bypass),
        "mode manual" | "mode shortcuts" | "mode input mentions plan" => {
            mode() == Some(ChatMode::Default)
        }
        "mode quoted above the box" | "mode menu in place of footer" => mode().is_none(),
        "confirm prompt only" => dialog().is_none() && mode() == Some(ChatMode::Auto),
        "confirm quoted above the box" => dialog().is_none(),
        "confirm effort low" | "confirm wrapped footer" => {
            decide("low") == Some(DialogAction::Confirm)
        }
        "confirm effort xhigh" => {
            decide("xhigh") == Some(DialogAction::Confirm)
                && decide("low") == Some(DialogAction::Show)
        }
        "confirm permission" => {
            first_row().as_deref() == Some("Bash command") && decide("low").is_none()
        }
        "confirm model switch" => {
            dialog().and_then(|rows| confirm_dialog::model_decision(&rows))
                == Some(DialogAction::Show)
        }
        "model dialog older" => {
            names(screen) == ["Opus 5.5", "Fable 5.1", "Sonnet 5.5", "Haiku 5.5"]
        }
        "model dialog newer" => {
            names(screen) == ["Opus 5.5", "Sonnet 5.5", "Fable 5.2", "Haiku 5.5"]
        }
        "ultracode on wrapped" => outcome() == Some(UltracodeOutcome::On),
        "ultracode off wrapped" => outcome() == Some(UltracodeOutcome::Off),
        "ultracode refusal wrapped" => {
            outcome() == refused("Ultracode needs dynamic workflows enabled.")
        }
        "ultracode refusal at the frame" => {
            outcome() == refused("Ultracode isn’t available on this plan")
        }
        "fast words" => fast_words(&fast_tail()) == [false, true],
        "fast refusals" => {
            fast_refusals(&fast_tail()).last().map(String::as_str)
                == Some("Fast mode unavailable: Fast mode has been disabled by your organization")
        }
        "image attached" => attached_images(&screen.tail(image_marker::TAIL_ROWS)) == 1,
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn every_transcribed_screen_reads_the_same_at_a_phones_width() {
    let tape = Tape::read("transcribed-80x24");
    let mut screens = Vec::new();
    tape.play(common::whole, |_, _, expect, _| {
        if expect.variant.as_deref() == Some("top")
            && let (Some(name), Some(source)) = (&expect.screen, &expect.source)
        {
            screens.push((name.clone(), source.clone()));
        }
    });
    assert_eq!(screens.len(), 25);
    let mut failed = Vec::new();
    for cols in WIDTHS {
        for (name, source) in &screens {
            let screen = laid_out(source, cols);
            if !check_narrow(name, &screen) {
                failed.push(format!("{name} at {cols}:\n{}", screen.tail(40)));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

#[test]
fn a_row_wraps_at_words_and_a_rule_spans_the_width() {
    let trimmed = |rows: Vec<String>| -> Vec<String> {
        rows.iter().map(|row| row.trim_end().to_owned()).collect()
    };
    assert_eq!(
        trimmed(wrap("   2. Opus 5.5   For complex work", 16)),
        ["   2. Opus 5.5", "      For", "      complex", "      work"]
    );
    assert_eq!(
        trimmed(wrap("⎿  Fast mode unavailable: Fast mode", 20)),
        ["⎿  Fast mode", "   unavailable: Fast", "   mode"]
    );
    assert_eq!(wrap(" ──────────", 12), [format!(" {}", "─".repeat(11))]);
    assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
}
