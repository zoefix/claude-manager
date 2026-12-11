//! The screens `terminalConfirm.test.ts` draws, shared by the parser's and the watch's tests.

use super::{DialogAction, dialog_at_bottom, effort_decision};

pub(crate) fn rule() -> String {
    format!(" {}", "─".repeat(120))
}

pub(crate) fn joined(rows: &[String]) -> String {
    rows.join("\n")
}

pub(crate) fn prompt() -> Vec<String> {
    vec![
        rule(),
        " ❯ ".into(),
        rule(),
        " ⏵⏵ auto mode on (shift+tab to cycle) · ◉ xhigh · /effort".into(),
    ]
}

/// The CLI's dialog as 2.1.327 draws it, under the rule, at the bottom of the terminal.
pub(crate) fn effort_dialog(level: &str) -> Vec<String> {
    vec![
        " ⎿  OK".into(),
        String::new(),
        rule(),
        " Change effort level?".into(),
        " Your next response will be slower and use more tokens".into(),
        String::new(),
        " This conversation is cached for the current effort level. Switching to".into(),
        format!(" {level} means the full history gets re-read."),
        String::new(),
        format!(" ❯ 1. Yes, switch to {level}"),
        "   2. No, go back".into(),
        String::new(),
        " Enter to confirm · Esc to cancel".into(),
        String::new(),
    ]
}

pub(crate) fn permission() -> Vec<String> {
    vec![
        rule(),
        " Bash command".into(),
        "   rm -rf build".into(),
        " Do you want to proceed?".into(),
        " ❯ 1. Yes".into(),
        "   2. Yes, and don't ask again for rm commands in this folder".into(),
        "   3. No, and tell Claude what to do differently".into(),
        String::new(),
        " Enter to confirm · Esc to cancel".into(),
    ]
}

/// What Claude wrote when asked to quote the dialog: the same words, above the prompt box.
pub(crate) fn quoted() -> Vec<String> {
    let mut rows: Vec<String> = [
        " ● The dialog reads:",
        "   Change effort level?",
        "   ❯ 1. Yes, switch to low",
        "     2. No, go back",
        "   Enter to confirm · Esc to cancel",
        "",
    ]
    .map(String::from)
    .to_vec();
    rows.extend(prompt());
    rows
}

pub(crate) fn model_dialog() -> Vec<String> {
    vec![
        rule(),
        " Switch model?".into(),
        " Your next response will be slower and use more tokens".into(),
        " ❯ 1. Yes, switch to Sonnet 5.5".into(),
        "   2. No, go back".into(),
        " Enter to confirm · Esc to cancel".into(),
    ]
}

pub(crate) fn dialog_of(rows: &[String]) -> Vec<String> {
    dialog_at_bottom(&joined(rows)).unwrap_or_default()
}

pub(crate) fn effort_low(dialog: &[String]) -> Option<DialogAction> {
    effort_decision(dialog, "low")
}
