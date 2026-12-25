//! A tool call joined with what later records say of it, as `history.py` joins them: its
//! result (the last one written), and a background task's last word, whose result replaces the
//! call's output. Claude's finished move into or out of a worktree shows as that move, as the
//! desktop's history does. Category, target and isolation refusals are the live calls' own
//! rules (`cm-chat`). Where `history.py` keeps the first 16K characters of an output, the item
//! holds its start and end within the contract's bound, and `chat.itemText` the whole of it.
//! No file change is worked out: `history.py` reads none from a record, and a live call's
//! comes from the plugin's patch.

use cm_chat::translate::{is_isolation_refusal, tool_category, tool_target};
use cm_chat_proto::limits::{self, MAX_TOOL_OUTPUT_BYTES};
use cm_chat_proto::{ItemBody, ToolCall, ToolState, WorktreeChange};
use serde_json::Value;

use super::error::HistoryError;
use super::item::Reader;
use super::record::{Notification, WORKTREE_TOOLS};
use super::strings::{clean, first_chars};
use super::{MAX_FULL_OUTPUT_CHARS, MAX_INPUT_CHARS, MAX_INPUT_DEPTH, MAX_INPUT_ITEMS};
use crate::transcript::one_line;

const MAX_KEY_CHARS: usize = 100;
const MAX_WORKTREE_INPUT: usize = 4096;
const WORKTREES: &str = "/.claude/worktrees/";

/// A body, and the whole text when it holds only the start and end of it.
pub(crate) struct Joined {
    pub(crate) body: ItemBody,
    pub(crate) full: Option<String>,
}

pub(crate) fn call_body(
    reader: &mut Reader<'_>,
    call: &str,
    name: &str,
    input: Option<&Value>,
) -> Result<Joined, HistoryError> {
    let result = reader.result_of(call)?;
    let word = reader.last_word_of(call)?;
    let output = match (word.and_then(|word| word.result), &result) {
        (Some(said), _) => Some(clean(&said, MAX_FULL_OUTPUT_CHARS)),
        (None, Some((_, output))) => Some(output.clone()),
        (None, None) => None,
    };
    let state = match result {
        Some((true, _)) => ToolState::Error,
        Some((false, _)) => ToolState::Done,
        None => ToolState::Stopped,
    };
    if WORKTREE_TOOLS.contains(&name) && state == ToolState::Done {
        return Ok(Joined {
            body: worktree(name, input),
            full: None,
        });
    }
    let bounded = output
        .as_deref()
        .map(|output| limits::head_and_tail(output, MAX_TOOL_OUTPUT_BYTES));
    let is_blocked =
        state == ToolState::Error && output.as_deref().is_some_and(is_isolation_refusal);
    let total = bounded.as_ref().and_then(|bounded| bounded.total);
    let call = ToolCall {
        call: call.to_owned(),
        name: name.to_owned(),
        category: tool_category(name),
        group: call.to_owned(),
        target: target(input),
        state,
        is_blocked,
        is_refused: false,
        file_change: None,
        input: input.map(|input| limits::bound_tool_input(&trim_input(input, 0))),
        output: bounded.map(|bounded| bounded.text),
        output_total: total,
        detail: None,
        ended_at: None, // chat:
        crew: None,
    };
    Ok(Joined {
        body: ItemBody::Tool(Box::new(call)),
        full: output.filter(|_| total.is_some()),
    })
}

/// A background task's last word, titled by the call that started it.
pub(crate) fn task_body(
    reader: &mut Reader<'_>,
    call: String,
    word: Notification,
) -> Result<ItemBody, HistoryError> {
    let (target, command) = reader.given_to(&call)?;
    let state = word.end(command.as_deref()).ok_or(HistoryError::Changed)?;
    let title = target.unwrap_or_else(|| one_line(&word.summary, limits::MAX_LINE_CHARS));
    Ok(ItemBody::TaskResult {
        task: call,
        title,
        state,
        summary: word.summary,
    })
}

/// What a call acts on, in one line.
pub(crate) fn target(input: Option<&Value>) -> Option<String> {
    input
        .and_then(tool_target)
        .map(|target| limits::one_line(&target.short))
        .filter(|target| !target.is_empty())
}

/// history.py's `trim_input`: strings cut, lists and objects to their first entries, and
/// nothing kept below a depth.
pub(crate) fn trim_input(value: &Value, depth: usize) -> Value {
    match value {
        Value::String(text) => Value::String(first_chars(text, MAX_INPUT_CHARS).to_owned()),
        _ if depth >= MAX_INPUT_DEPTH => Value::Null,
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(MAX_INPUT_ITEMS)
                .map(|item| trim_input(item, depth + 1))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .take(MAX_INPUT_ITEMS)
                .map(|(key, item)| {
                    let key = first_chars(key, MAX_KEY_CHARS).to_owned();
                    (key, trim_input(item, depth + 1))
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn worktree(name: &str, input: Option<&Value>) -> ItemBody {
    let text = |key: &str| {
        let value = input
            .and_then(|input| input.get(key))
            .and_then(Value::as_str);
        first_chars(value.unwrap_or_default().trim(), MAX_WORKTREE_INPUT).to_owned()
    };
    let named = text("name");
    let path = text("path");
    let worktree = if !named.is_empty() {
        named
    } else if !path.is_empty() {
        name_of(&path).to_owned()
    } else {
        String::new()
    };
    ItemBody::Worktree {
        change: if name == "EnterWorktree" {
            WorktreeChange::Entered
        } else {
            WorktreeChange::Left
        },
        name: one_line(&worktree, limits::MAX_LINE_CHARS),
        branch: None,
        base: None,           // chat:
        default_branch: None, // chat:
    }
}

/// What follows `/.claude/worktrees/` in a path, else its last part.
fn name_of(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    let below = trimmed
        .find(WORKTREES)
        .map_or("", |at| &trimmed[at + WORKTREES.len()..]);
    if below.is_empty() {
        trimmed.rsplit('/').next().unwrap_or_default()
    } else {
        below
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn trims_input_as_history_py_does() {
        let deep = json!({"a": {"b": {"c": {"d": {"e": {"f": {"g": 1}, "s": "kept"}}}}}});
        let trimmed = trim_input(&deep, 0);
        assert_eq!(trimmed["a"]["b"]["c"]["d"]["e"]["f"], Value::Null);
        assert_eq!(trimmed["a"]["b"]["c"]["d"]["e"]["s"], "kept");
        let long: Vec<Value> = (0..150).map(Value::from).collect();
        assert_eq!(
            trim_input(&Value::Array(long), 0).as_array().map(Vec::len),
            Some(100)
        );
    }

    #[test]
    fn names_a_worktree_by_its_input() {
        assert_eq!(name_of("/w/app/.claude/worktrees/fix/"), "fix");
        assert_eq!(name_of("/w/other"), "other");
        let ItemBody::Worktree { name, change, .. } = worktree(
            "ExitWorktree",
            Some(&json!({"path": "/r/.claude/worktrees/x"})),
        ) else {
            panic!("a worktree");
        };
        assert_eq!((name.as_str(), change), ("x", WorktreeChange::Left));
    }
}
