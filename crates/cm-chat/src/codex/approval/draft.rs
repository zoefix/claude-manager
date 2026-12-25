//! A permission's card on its way, and what each of them keeps to: nobody approves less than the
//! whole without being told so.

use cm_chat_proto::limits::{self, MAX_TOOL_INPUT_BYTES};
use cm_chat_proto::{CardAsk, OptionKind, OptionScope, PermissionOption};
use serde_json::{Value, json};

use super::line::{self, Line};
use super::{Approval, Kind};
use crate::codex::wire;
use crate::translate::pending_card;
use crate::wire::{PermissionRequest, RequestKind};

/// So that the server's words never push this app's off the card.
const MAX_REASON_CHARS: usize = 1000;

#[derive(Debug, Default)]
pub(super) struct Draft {
    pub(super) tool: String,
    pub(super) subject: String,
    pub(super) description: Option<String>,
    /// The same line by line.
    pub(super) lines: Vec<Line>,
    /// What this app wrote in the subject and the detail.
    pub(super) placed: Vec<Line>,
    /// Everything that is approved, as text.
    pub(super) detail: String,
    /// How long that is at least, where `detail` is known not to be all of it.
    pub(super) whole: Option<u64>,
    pub(super) options: Vec<PermissionOption>,
    /// What the desktop draws in place of the description and the detail.
    pub(super) input: Value,
}

impl Draft {
    /// What a card of Claude's says of `tool` with this `input`.
    pub(super) fn of(tool: &str, input: Value) -> Self {
        let request = PermissionRequest {
            id: String::new(),
            kind: RequestKind::Permission,
            tool: tool.to_owned(),
            input: Some(input),
            can_remember: false,
            suggestions: Vec::new(),
        };
        let mut draft = Self {
            tool: tool.to_owned(),
            ..Self::default()
        };
        if let Some(CardAsk::Permission {
            subject,
            description,
            detail,
            detail_total,
            ..
        }) = pending_card(&request).map(|card| card.ask)
        {
            draft.subject = subject;
            draft.description = description;
            draft.detail = detail.unwrap_or_default();
            draft.whole = detail_total.map(u64::from);
        }
        draft.input = request.input.unwrap_or_default();
        draft
    }

    /// Takes note of what the relay cut from `params` at `places`.
    pub(super) fn note_cuts(&mut self, params: &Value, places: &[&str]) {
        let cut = places
            .iter()
            .filter_map(|place| cut_under(params, place))
            .max();
        self.whole = self.whole.max(cut);
    }

    pub(super) fn into_approval(self, can_remember: bool, kind: Kind) -> Approval {
        let detail = limits::bound_text(&self.detail, MAX_TOOL_INPUT_BYTES, usize::MAX);
        let held = detail
            .total
            .unwrap_or_else(|| saturate(detail.text.len() as u64));
        let detail_total = match self.whole {
            Some(whole) => Some(saturate(whole).max(held.saturating_add(1))),
            None => detail.total,
        };
        let input = if detail_total.is_some() {
            // The one shape the desktop says is not the whole; it has no place for a description.
            let shown: Vec<&str> = [
                self.description.as_deref().unwrap_or_default(),
                &detail.text,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
            limits::bound_tool_input(&json!({ "truncated": shown.join("\n\n") }))
        } else if limits::bound_tool_input(&self.input) == self.input {
            self.input
        } else {
            // It would be cut without a word, and the detail has all of it.
            Value::Null
        };
        Approval {
            ask: CardAsk::Permission {
                tool: self.tool,
                subject: self.subject,
                description: self.description,
                options: self.options,
                detail: Some(detail.text).filter(|text| !text.is_empty()),
                detail_total,
            },
            input,
            words: line::told(&self.lines, &self.placed),
            can_remember,
            kind,
        }
    }
}

fn saturate(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// How long the longest text (or list) at `at` or under it was before the relay cut it; none
/// where nothing was cut.
pub(super) fn cut_under(value: &Value, at: &str) -> Option<u64> {
    let is_under = |cut: &Value| {
        wire::text(cut, "at")
            .and_then(|place| place.strip_prefix(at))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let noted = wire::list(value, "_cut").iter().filter(|cut| is_under(cut));
    let further_in = value.pointer(at).and_then(cut_within);
    noted.map(total_of).max().max(further_in)
}

/// The same by the notes inside `value`: each is handed to the innermost thing that looks like an
/// item, and what a tool is given may look like one.
fn cut_within(value: &Value) -> Option<u64> {
    let own = wire::list(value, "_cut").iter().map(total_of).max();
    let further_in = match value {
        Value::Array(entries) => entries.iter().filter_map(cut_within).max(),
        Value::Object(fields) => fields.values().filter_map(cut_within).max(),
        _ => None,
    };
    own.max(further_in)
}

fn total_of(cut: &Value) -> u64 {
    cut.get("total").and_then(Value::as_u64).unwrap_or(0)
}

/// `input` with the description, which the desktop reads there; as it is when it has no fields.
pub(super) fn described(mut input: Value, description: Option<&str>) -> Value {
    if let (Value::Object(fields), Some(description)) = (&mut input, description) {
        fields.insert("description".to_owned(), Value::from(description));
    }
    input
}

/// "Always" for `subject`: the server keeps it for all of the account's conversations.
pub(super) fn always(subject: &str) -> PermissionOption {
    PermissionOption {
        index: 0,
        kind: OptionKind::Rule,
        scope: OptionScope::User,
        subjects: vec![subject.to_owned()],
    }
}

/// Why the server, or the model, asks: in their words, marked as theirs.
pub(super) fn reason(params: &Value) -> Option<Line> {
    let reason = wire::text(params, "reason")?.trim();
    let kept = limits::cut_chars(reason, MAX_REASON_CHARS);
    let rest = if kept.len() < reason.len() { "…" } else { "" };
    let said = format!("{kept}{rest}");
    let text = format!("Codex 说：「{said}」");
    (!kept.is_empty()).then(|| Line::new("codex_card_reason", text).with("reason", said))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::{MAX_TOOL_STRING_BYTES, bound_tool_input};
    use pretty_assertions::assert_eq;

    use super::*;

    fn approval_of(draft: Draft) -> (Approval, Option<u32>) {
        let approval = draft.into_approval(true, Kind::Action);
        let CardAsk::Permission { detail_total, .. } = &approval.ask else {
            panic!("a permission's card");
        };
        let total = *detail_total;
        (approval, total)
    }

    fn bash(command: &str) -> Draft {
        Draft::of("Bash", json!({ "command": command, "description": "Look" }))
    }

    #[test]
    fn what_the_desktop_can_show_whole_it_draws_itself() {
        let (approval, total) = approval_of(bash("ls"));
        assert_eq!(total, None);
        assert_eq!(
            approval.input,
            json!({ "command": "ls", "description": "Look" })
        );
    }

    #[test]
    fn what_the_desktop_would_cut_without_a_word_it_draws_from_the_detail() {
        let command = "字".repeat(MAX_TOOL_STRING_BYTES / 3 + 1);
        let (approval, total) = approval_of(bash(&command));
        assert_eq!(total, None);
        assert_eq!(approval.input, Value::Null);
        let CardAsk::Permission { detail, .. } = &approval.ask else {
            panic!("a permission's card");
        };
        assert_eq!(detail.as_deref(), Some(command.as_str()));
        assert!(approval.ask.is_answerable_away());
    }

    #[test]
    fn what_is_too_long_for_a_card_is_never_shown_as_the_whole() {
        let command = "\"字\"\n".repeat(20_000);
        let (approval, total) = approval_of(bash(&command));
        assert_eq!(total, Some(command.len() as u32));
        assert!(!approval.ask.is_answerable_away());
        let fields = approval.input.as_object().expect("an object");
        assert_eq!(fields.keys().collect::<Vec<_>>(), ["truncated"]);
        assert_eq!(bound_tool_input(&approval.input), approval.input);
    }

    #[test]
    fn what_the_relay_cut_is_longer_than_what_is_here() {
        let params = json!({
            "command": "echo",
            "_cut": [
                { "at": "/command", "total": 2 },
                { "at": "/commandActions", "total": 5000 },
                { "at": "/list/3/text", "total": 70 },
                { "at": "/odd" },
                "odd",
            ],
        });
        assert_eq!(cut_under(&params, "/command"), Some(2));
        assert_eq!(cut_under(&params, "/list"), Some(70));
        assert_eq!(cut_under(&params, "/odd"), Some(0));
        assert_eq!(cut_under(&params, "/cwd"), None);
        let mut draft = bash("echo");
        draft.note_cuts(&params, &["/command", "/cwd"]);
        let (approval, total) = approval_of(draft);
        assert_eq!(total, Some(5), "one more than the four bytes held");
        assert_eq!(approval.input, json!({ "truncated": "Look\n\necho" }));
    }

    #[test]
    fn a_long_reason_leaves_room_for_the_other_lines() {
        let params = json!({ "reason": "字".repeat(3000) });
        let lines = [reason(&params).expect("a reason"), Line::theirs("The end.")];
        let told = line::description(&lines).expect("a description");
        assert!(told.starts_with("Codex 说：「字字"));
        assert!(told.ends_with("字…」\nThe end."));
        for none in [
            json!({}),
            json!({ "reason": " \n" }),
            json!({ "reason": 3 }),
        ] {
            assert_eq!(reason(&none), None);
        }
    }
}
