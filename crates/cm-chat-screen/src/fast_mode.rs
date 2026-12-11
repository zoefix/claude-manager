//! `sessionModes.ts`, with `fastWords` from `chatModel.ts`: what the CLI's words say `/fast` did.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `sessionModes.ts` reads.
pub const TAIL_ROWS: usize = 200;
/// In UTF-16 code units, as JS counts.
const MAX_SENTENCE_UNITS: usize = 300;

static FAST_WORD: LazyLock<Regex> =
    LazyLock::new(|| js_text::regex(r"(?-u:\b)Fast mode (ON|OFF)(?-u:\b)"));
/// `\bFast mode ` of `/\bFast mode (?!ON\b|OFF\b)\S[^\n]*/g`; Rust's regex has no lookahead, so
/// `fast_refusals` does the rest by hand.
static REFUSAL_START: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"(?-u:\b)Fast mode "));

/// `fastWords`: each "Fast mode ON" (true) and "Fast mode OFF" (false) the CLI wrote, in order.
pub fn fast_words(text: &str) -> Vec<bool> {
    FAST_WORD
        .captures_iter(&js_text::collapse_spaces(text))
        .map(|captures| captures.get(1).is_some_and(|word| word.as_str() == "ON"))
        .collect()
}

/// `fastWordIn`: the CLI's last "Fast mode ON|OFF" in the text; `None` when it says neither.
pub fn fast_word_in(text: &str) -> Option<bool> {
    fast_words(text).pop()
}

fn is_ascii_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// `(?!ON\b|OFF\b)` at the start of `rest`.
fn is_on_or_off(rest: &str) -> bool {
    ["ON", "OFF"].iter().any(|word| {
        rest.strip_prefix(word)
            .is_some_and(|after| !after.starts_with(is_ascii_word))
    })
}

/// Where a refusal from `start` to the end of its row at `end` ends with the rows that go on
/// with it, and its text: Claude Code indents a message it wraps under where the message starts
/// (past `⎿`), as it does at a phone's narrow width, so a row that starts at least that far in
/// goes on with it, until a blank row or the CLI's frame. A refusal at the start of its row has
/// none.
fn continued(screen: &str, start: usize, end: usize) -> (usize, String) {
    let row_start = screen[..start].rfind('\n').map_or(0, |at| at + 1);
    let column = screen[row_start..start].chars().count();
    let mut text = js_text::trim(&screen[start..end]).to_owned();
    let mut end = end;
    while column > 0 && end < screen.len() {
        let next_start = end + 1;
        let next_end = screen[next_start..]
            .find('\n')
            .map_or(screen.len(), |at| next_start + at);
        let row = &screen[next_start..next_end];
        let indent = row
            .chars()
            .take_while(|character| *character == ' ')
            .count();
        let rest = js_text::trim(row);
        let is_frame = rest.starts_with(['⎿', '❯', '│', '╰', '╭', '─', '>']);
        if indent < column || rest.is_empty() || is_frame {
            break;
        }
        text.push(' ');
        text.push_str(rest);
        end = next_end;
    }
    (end, text)
}

/// The lines where the CLI turned `/fast` down, "Fast mode unavailable: …", "Fast mode
/// requires …", each trimmed, with the rows a narrow terminal wrapped it onto.
pub fn fast_refusals(screen: &str) -> Vec<String> {
    let mut refusals = Vec::new();
    let mut at = 0;
    while let Some(found) = REFUSAL_START.find_at(screen, at) {
        let rest = &screen[found.end()..];
        let is_refusal = !is_on_or_off(rest)
            && rest
                .chars()
                .next()
                .is_some_and(|character| !js_text::is_space(character));
        if is_refusal {
            let end = rest
                .find('\n')
                .map_or(screen.len(), |line| found.end() + line);
            let (end, text) = continued(screen, found.start(), end);
            refusals.push(text);
            at = end;
        } else {
            // As a regex engine moves on: one character past where this try started.
            at = found.start()
                + screen[found.start()..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
        }
    }
    refusals
}

/// `firstSentence`: the first sentence of what the CLI said, at most 300 UTF-16 units; `None`
/// for blank text.
pub fn first_sentence(text: &str) -> Option<String> {
    let trimmed = js_text::utf16_prefix(js_text::trim(text), MAX_SENTENCE_UNITS);
    if trimmed.is_empty() {
        return None;
    }
    Some(js_text::trim(js_text::first_sentence_end(trimmed, true).unwrap_or(trimmed)).to_owned())
}

/// `FastScreen`: what one tail says of `/fast`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FastScreen {
    pub words: Vec<bool>,
    pub refusals: Vec<String>,
}

impl FastScreen {
    /// `fastOnScreen`, from the tail it reads.
    pub fn read(tail: &str) -> Self {
        Self {
            words: fast_words(tail),
            refusals: fast_refusals(tail),
        }
    }
}

/// Any `Screen::fresh_tail` will do, as for Ultracode: a word or refusal line that starts in it
/// reads whole, and older ones above it are left out, so compare `fast_drawn` only between
/// readings of the same kind since the same resize.
pub fn is_fresh_enough(_fresh: &str) -> bool {
    true
}

fn is_newer<T: PartialEq>(now: &[T], before: &[T]) -> bool {
    !now.is_empty() && (now.len() > before.len() || now.last() != before.last())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FastDrawn {
    Word {
        is_on: bool,
    },
    /// The refusal's first sentence.
    Refusal(String),
}

/// One look of `fastDrawn`: what the terminal drew of `/fast` since `before` was read. The same
/// words again need a higher count, and old ones may have scrolled away.
pub fn fast_drawn(before: &FastScreen, now: &FastScreen) -> Option<FastDrawn> {
    if let Some(&is_on) = now.words.last()
        && is_newer(&now.words, &before.words)
    {
        return Some(FastDrawn::Word { is_on });
    }
    let refusal = now.refusals.last()?;
    is_newer(&now.refusals, &before.refusals)
        .then(|| FastDrawn::Refusal(first_sentence(refusal).unwrap_or_else(|| refusal.clone())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_last_word_of_the_cli() {
        assert_eq!(fast_word_in("Fast mode ON"), Some(true));
        assert_eq!(fast_word_in("Fast mode OFF"), Some(false));
        assert_eq!(fast_word_in(""), None);
        assert_eq!(fast_word_in("Fast mode requires usage credits"), None);
        assert_eq!(fast_words("Fast mode OFF\n⎿ Fast mode ON"), [false, true]);
        assert_eq!(fast_word_in("Fast mode\n  ON"), Some(true));
        assert_eq!(fast_word_in("Fast mode ONE"), None);
        assert_eq!(fast_word_in("BreakFast mode ON"), None);
    }

    #[test]
    fn fails_with_the_first_sentence_of_anything_else_the_cli_said() {
        assert_eq!(
            first_sentence("Fast mode requires usage credits. Add them in settings.").as_deref(),
            Some("Fast mode requires usage credits.")
        );
        assert_eq!(
            first_sentence("Invalid output style: Learning. Pick another.").as_deref(),
            Some("Invalid output style: Learning.")
        );
        assert_eq!(first_sentence("  "), None);
        assert_eq!(first_sentence(""), None);
        assert_eq!(
            first_sentence("two\nlines. Rest").as_deref(),
            Some("two\nlines."),
            "the s flag lets a sentence run over a line end"
        );
    }

    #[test]
    fn reads_refusals_the_terminal_drew() {
        let screen = "❯ /fast on\n⎿ Fast mode unavailable: Fast mode requires credits. Try later\n❯ /fast on\n⎿  Fast mode unavailable: Fast mode has been disabled by your organization";
        assert_eq!(
            fast_refusals(screen),
            [
                "Fast mode unavailable: Fast mode requires credits. Try later",
                "Fast mode unavailable: Fast mode has been disabled by your organization",
            ]
        );
        assert_eq!(
            fast_refusals("Fast mode ON\nFast mode OFF"),
            Vec::<String>::new()
        );
        assert_eq!(fast_refusals("Fast mode ONE more"), ["Fast mode ONE more"]);
        assert_eq!(fast_refusals("Fast mode  spaced"), Vec::<String>::new());
    }

    #[test]
    fn reads_a_refusal_a_narrow_terminal_wrapped_under_itself() {
        let screen = "❯ /fast on\n⎿  Fast mode unavailable: Fast\n   mode has been disabled by\n   your organization\n\n❯ ";
        assert_eq!(
            fast_refusals(screen),
            ["Fast mode unavailable: Fast mode has been disabled by your organization"]
        );
        // What comes after, less indented or the CLI's own frame, is not part of it.
        let screen = "⎿  Fast mode requires credits.\n  ⎿  Fast mode ON\nnext";
        assert_eq!(fast_refusals(screen), ["Fast mode requires credits."]);
        assert_eq!(
            fast_refusals("Fast mode requires\n   credits"),
            ["Fast mode requires"],
            "one at the start of its row has nothing under it"
        );
    }

    // switchFast's tests, as the tail before the switch and the one it waits on.
    #[test]
    fn then_by_new_words_in_the_terminal() {
        let before = FastScreen::read("Fast mode OFF");
        assert_eq!(
            fast_drawn(&before, &FastScreen::read("Fast mode OFF\n⎿ Fast mode ON")),
            Some(FastDrawn::Word { is_on: true })
        );
    }

    #[test]
    fn then_by_a_refusal_the_terminal_drew_such_as_an_organization_turning_fast_mode_off() {
        let refused = "❯ /fast on\n⎿ Fast mode unavailable: Fast mode requires credits. Try later";
        let now = FastScreen::read(&format!(
            "{refused}\n❯ /fast on\n⎿  Fast mode unavailable: Fast mode has been disabled by your organization"
        ));
        assert_eq!(
            fast_drawn(&FastScreen::read(refused), &now),
            Some(FastDrawn::Refusal(
                "Fast mode unavailable: Fast mode has been disabled by your organization".into()
            ))
        );
    }

    #[test]
    fn is_unconfirmed_when_nothing_new_says_what_became_of_it() {
        let before = FastScreen::read("Fast mode ON");
        assert_eq!(fast_drawn(&before, &before), None);
        assert_eq!(
            fast_drawn(&FastScreen::default(), &FastScreen::default()),
            None
        );
        let refused = FastScreen::read("Fast mode requires usage credits");
        assert_eq!(fast_drawn(&refused, &refused), None);
    }

    #[test]
    fn takes_the_first_sentence_of_a_refusal_it_counts() {
        assert_eq!(
            fast_drawn(
                &FastScreen::default(),
                &FastScreen::read("⎿ Fast mode requires credits. Try later")
            ),
            Some(FastDrawn::Refusal("Fast mode requires credits.".into()))
        );
    }
}
