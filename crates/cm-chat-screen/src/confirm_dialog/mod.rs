//! `terminalConfirm.ts`: the confirmation dialog the terminal ends with, what to do with it, and
//! `watchDialogs`, which acts only on a dialog that opened after it started.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

mod watch;

pub use watch::DialogWatch;

/// The rows `watchDialogs` reads.
pub const TAIL_ROWS: usize = 30;
/// The longest dialog read, from the rule above it down to its footer.
const MAX_DIALOG_ROWS: usize = 16;
/// Every such dialog ends with this while it is open; the terminal may have wrapped it once.
static FOOTER: LazyLock<Regex> =
    LazyLock::new(|| js_text::regex(r"^Enter to confirm[{S}]*·[{S}]*Esc to cancel$"));
/// The line the CLI draws above its prompt box and its dialogs.
static RULE: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"─{8,}"));
/// A numbered option, with the CLI's cursor `❯` on the one Enter would pick.
static OPTION: LazyLock<Regex> =
    LazyLock::new(|| js_text::regex(r"^(❯[{S}]*)?([0-9]+)\.[{S}]+({D}+)$"));
const EFFORT_TITLE: &str = "Change effort level?";
const MODEL_TITLE: &str = "Switch model?";

/// `DialogAction` without its `null`, which is `None` here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogAction {
    /// Answer it with option 1: type `input::CONFIRM`.
    Confirm,
    /// Show the terminal: the person answers it.
    Show,
}

/// `dialogAtBottom`: the dialog the terminal ends with, as its rows from the first under the
/// rule above it down to the footer, trimmed, blank ones left out; `None` when the last rows are
/// no dialog's footer.
pub fn dialog_at_bottom(screen: &str) -> Option<Vec<String>> {
    let mut rows: Vec<&str> = screen.split('\n').map(js_text::trim).collect();
    while rows.last() == Some(&"") {
        rows.pop();
    }
    let last = rows.len().checked_sub(1)?;
    let row = |index: usize| rows.get(index).copied().unwrap_or("");
    let before_last = last.checked_sub(1).map_or("", row);
    let footer_rows = if FOOTER.is_match(row(last)) {
        1
    } else if FOOTER.is_match(&format!("{before_last} {}", row(last))) {
        2
    } else {
        return None;
    };
    // JS reads `rows[-1]` as undefined; a two-row footer needs a row before the last.
    let first_footer_row = (last + 1).checked_sub(footer_rows)?;
    let mut start = first_footer_row;
    while start > 0 && last - start < MAX_DIALOG_ROWS && !RULE.is_match(row(start - 1)) {
        start -= 1;
    }
    if start > 0 && !RULE.is_match(row(start - 1)) {
        return None;
    }
    Some(
        rows[start..first_footer_row]
            .iter()
            .filter(|row| !row.is_empty())
            .map(|row| (*row).to_owned())
            .collect(),
    )
}

/// Whether a `Screen::fresh_tail` holds a rule. `dialog_at_bottom` reads from the bottom up to
/// the first rule above the footer and no further, so it then concludes on it what it would on
/// the whole tail: the dialog under that rule, or none when the bottom is no dialog's footer.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh.split('\n').any(|line| RULE.is_match(line))
}

/// The numbered options of a dialog `dialog_at_bottom` read, as `(number, text)`.
pub fn dialog_options(dialog: &[String]) -> Vec<(&str, &str)> {
    options_of(dialog)
        .into_iter()
        .map(|option| (option.number, option.text))
        .collect()
}

pub(crate) struct DialogOption<'a> {
    pub(crate) number: &'a str,
    pub(crate) text: &'a str,
    pub(crate) is_selected: bool,
}

pub(crate) fn options_of<S: AsRef<str>>(dialog: &[S]) -> Vec<DialogOption<'_>> {
    dialog
        .iter()
        .filter_map(|row| {
            let captures = OPTION.captures(row.as_ref())?;
            let number = captures.get(2)?.as_str();
            let text = captures.get(3)?.as_str();
            Some(DialogOption {
                number,
                text: js_text::trim(text),
                is_selected: captures.get(1).is_some(),
            })
        })
        .collect()
}

/// `effortDecision`: while the view switches the effort to `level`, answer the CLI's own
/// confirmation of exactly that switch, show the terminal for one worded otherwise, and leave
/// any other dialog alone, a permission request above all.
pub fn effort_decision(dialog: &[String], level: &str) -> Option<DialogAction> {
    if dialog.first().map(String::as_str) != Some(EFFORT_TITLE) {
        return None;
    }
    let options = options_of(dialog);
    let is_known = matches!(
        options.as_slice(),
        [first, second]
            if first.number == "1"
                && first.text == format!("Yes, switch to {level}")
                && second.number == "2"
                && second.text.starts_with("No")
    );
    Some(if is_known {
        DialogAction::Confirm
    } else {
        DialogAction::Show
    })
}

/// `showAnyDialog`: whatever the CLI asks while the view switches a mode, the person answers.
pub fn show_any_dialog(_dialog: &[String]) -> Option<DialogAction> {
    Some(DialogAction::Show)
}

/// `modelDecision`: a model switch's confirmation shows only when a hook asked for one; the
/// person answers it.
pub fn model_decision(dialog: &[String]) -> Option<DialogAction> {
    (dialog.first().map(String::as_str) == Some(MODEL_TITLE)).then_some(DialogAction::Show)
}

#[cfg(test)]
pub(crate) mod screens;

#[cfg(test)]
mod tests {
    use super::screens::*;
    use super::*;

    #[test]
    fn reads_the_dialog_the_terminal_ends_with_from_under_the_rule_to_its_footer() {
        assert_eq!(
            dialog_at_bottom(&joined(&effort_dialog("low"))),
            Some(
                [
                    "Change effort level?",
                    "Your next response will be slower and use more tokens",
                    "This conversation is cached for the current effort level. Switching to",
                    "low means the full history gets re-read.",
                    "❯ 1. Yes, switch to low",
                    "2. No, go back",
                ]
                .map(String::from)
                .to_vec()
            )
        );
    }

    #[test]
    fn reads_a_footer_the_terminal_wrapped() {
        let mut rows = effort_dialog("low");
        let at = rows.len() - 2;
        rows.splice(
            at..=at,
            [" Enter to confirm ·".into(), " Esc to cancel".into()],
        );
        assert_eq!(
            dialog_at_bottom(&joined(&rows)).and_then(|dialog| dialog.first().cloned()),
            Some("Change effort level?".into())
        );
    }

    #[test]
    fn finds_none_when_the_terminal_ends_with_the_prompt_box_whatever_is_quoted_above_it() {
        assert_eq!(dialog_at_bottom(&joined(&quoted())), None);
        assert_eq!(dialog_at_bottom(&joined(&prompt())), None);
    }

    #[test]
    fn finds_none_in_a_footer_with_no_rule_above_it_within_reach() {
        let mut rows = vec!["Change effort level?".to_owned()];
        rows.extend(std::iter::repeat_n("text".to_owned(), 20));
        rows.push("Enter to confirm · Esc to cancel".into());
        assert_eq!(dialog_at_bottom(&joined(&rows)), None);
    }

    #[test]
    fn reads_a_lone_footer_and_an_empty_screen_as_javascript_does() {
        assert_eq!(
            dialog_at_bottom("Enter to confirm · Esc to cancel"),
            Some(Vec::new())
        );
        assert_eq!(dialog_at_bottom("\n \n"), None);
        assert_eq!(dialog_at_bottom("Esc to cancel"), None);
    }

    #[test]
    fn answers_the_clis_confirmation_of_exactly_the_level_asked_for() {
        assert_eq!(
            effort_decision(&dialog_of(&effort_dialog("xhigh")), "xhigh"),
            Some(DialogAction::Confirm)
        );
    }

    #[test]
    fn shows_the_terminal_for_the_same_dialog_worded_otherwise_or_for_another_level() {
        let reworded: Vec<String> = effort_dialog("low")
            .iter()
            .map(|row| row.replace("Yes, switch to", "Switch to"))
            .collect();
        assert_eq!(effort_low(&dialog_of(&reworded)), Some(DialogAction::Show));
        assert_eq!(
            effort_low(&dialog_of(&effort_dialog("high"))),
            Some(DialogAction::Show)
        );
        let wrapped = joined(
            &effort_dialog("xhigh")
                .into_iter()
                .map(|row| {
                    if row == " ❯ 1. Yes, switch to xhigh" {
                        " ❯ 1. Yes, switch to\n   xhigh".to_owned()
                    } else {
                        row
                    }
                })
                .collect::<Vec<_>>(),
        );
        assert_eq!(
            effort_decision(&dialog_at_bottom(&wrapped).unwrap_or_default(), "xhigh"),
            Some(DialogAction::Show)
        );
    }

    #[test]
    fn leaves_a_permission_request_alone() {
        assert_eq!(effort_low(&dialog_of(&permission())), None);
    }
}
