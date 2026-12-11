//! What the news says of the script a command runs (SRPTGR5E): how it stands in the goal, then
//! its first lines or what changed in it.

use cm_proto::CrewScriptChange;

use super::{MAX_LINE_CHARS, cut};
use crate::crew::allow::ToldScript;

/// The line before a command's script, by how it stands in the goal: new, the same, changed.
pub(in crate::crew) const SCRIPT_LABELS: [&str; 3] = [
    "Its script, not approved before in this goal:",
    "Its script, the same as when it was approved in this goal:",
    "Its script, changed since it was approved in this goal:",
];
/// The line before a new script's first lines, and before what changed in one.
pub(in crate::crew) const SCRIPT_MORE: [&str; 2] = ["Its first lines:", "What changed since then:"];

/// What the news says of the script a command runs: how it stands in the goal, then its first
/// lines or what changed in it.
pub(super) fn script_words(script: &ToldScript, data: &dyn Fn(&str) -> String) -> String {
    let [new, same, changed] = SCRIPT_LABELS;
    let [first_lines, changes] = SCRIPT_MORE;
    let (label, more) = match script.change {
        CrewScriptChange::New => (new, first_lines),
        CrewScriptChange::Same => (same, ""),
        CrewScriptChange::Changed => (changed, changes),
    };
    let mut words = format!("\n{label}\n{}", data(&cut(&script.path, MAX_LINE_CHARS)));
    if let Some(lines) = script.lines.as_deref().filter(|_| !more.is_empty()) {
        words.push_str(&format!("\n{more}\n{}", data(lines)));
    }
    words
}
