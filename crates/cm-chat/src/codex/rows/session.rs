//! `mcpToolCall` of the app's own tool that starts a sub-session: the card a conversation with
//! Claude has for it. What came of it stands beside the tool's answer, where the model does not
//! read it and the history keeps it; which card a call is of, Codex says beside its arguments.

use cm_chat_proto::{Card, CardState, ItemBody, Provider, Timestamp, ToolState, ViewerKind};
use serde_json::Value;

use super::call::state_of;
use super::{MIN_UNIQUE_CHARS, Official, Row, row_id};
use crate::codex::wire::text;
use crate::translate::{SubSessionOutcome, sub_session_ask_of};

/// The MCP server the app gives the conversations of a person, for their sub-sessions.
pub const SESSIONS_SERVER: &str = "cm";
/// Its tool that starts one.
pub const START_SESSION: &str = "start_session";
/// Under which that tool's answer says in its `_meta` what came of it
/// ([`SubSessionOutcome::label`]).
pub const START_OUTCOME: &str = "claude-manager/outcome";

/// What Codex says of the turn a call is in: an object, or the text of one.
const TURN_DATA: &str = "x-codex-turn-metadata";

/// Which call of a conversation it is that an MCP server is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCaller {
    /// The item the conversation shows the call as.
    pub item: String,
    /// The thread it is made in: a subagent has one of its own.
    pub thread: Option<String>,
}

impl ToolCaller {
    /// By what the call has beside its arguments (`_meta`); none where that does not say it.
    pub fn of(meta: &Value) -> Option<Self> {
        let call = text(meta, "callId").filter(|call| !call.is_empty())?;
        let turn = turn_of(meta);
        // Without its turn a short id could be any turn's.
        let is_unique = call.chars().count() >= MIN_UNIQUE_CHARS;
        let turn = turn.or_else(|| is_unique.then(String::new))?;
        Some(Self {
            item: row_id(call, &turn),
            thread: text(meta, "threadId").map(str::to_owned),
        })
    }
}

fn turn_of(meta: &Value) -> Option<String> {
    let told = meta.get(TURN_DATA)?;
    let read = told.as_str().map(serde_json::from_str::<Value>);
    let turn = match &read {
        Some(read) => text(read.as_ref().ok()?, "turn_id"),
        None => text(told, "turn_id"),
    };
    turn.filter(|turn| !turn.is_empty()).map(str::to_owned)
}

/// Whether an `mcpToolCall` starts a sub-session.
pub(super) fn is_start(item: &Value) -> bool {
    text(item, "server") == Some(SESSIONS_SERVER) && text(item, "tool") == Some(START_SESSION)
}

/// It waits for as long as the call runs. One that ended with nothing said of it, as when its turn
/// was stopped, waits for nobody any more.
pub(super) fn card(item: &Official<'_>) -> Row {
    let mut ask = sub_session_ask_of(Provider::Codex, item.item.get("arguments"));
    let state = match outcome_of(item.item) {
        Some(outcome) => {
            outcome.apply(&mut ask);
            CardState::Answered {
                answer: outcome.answer(),
                by: ViewerKind::Unknown,
                at: item
                    .ended()
                    .or(item.began())
                    .unwrap_or(Timestamp::UNIX_EPOCH),
                viewer: None,
                label: None,
            }
        }
        None if state_of(item) == ToolState::Running => CardState::Pending,
        None => CardState::Cancelled,
    };
    item.row(ItemBody::Card(Box::new(Card {
        ask,
        state,
        words: Vec::new(),
    })))
}

fn outcome_of(item: &Value) -> Option<SubSessionOutcome> {
    let meta = item.pointer("/result/_meta")?;
    SubSessionOutcome::of_label(text(meta, START_OUTCOME)?)
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{CardAnswer, CardAsk, SubSessionRefusal};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::rows::tests::{OVER, RUNS, TURN, item, only, open, time, with};

    const SESSION: &str = "01a2a272-0000-7000-8000-00000000000c";

    fn started(session: &str) -> SubSessionOutcome {
        SubSessionOutcome {
            is_started: true,
            session: Some(session.to_owned()),
            refusal: None,
            limit: None,
            resets_at: None,
        }
    }

    fn refused(refusal: Option<SubSessionRefusal>, limit: Option<u32>) -> SubSessionOutcome {
        SubSessionOutcome {
            is_started: false,
            session: None,
            refusal,
            limit,
            resets_at: None,
        }
    }

    fn asked(fields: Value) -> Value {
        let common = json!({
            "server": SESSIONS_SERVER,
            "environmentId": null,
            "tool": START_SESSION,
            "status": "completed",
            "arguments": {
                "title": "Fix the flaky test",
                "prompt": "Find out why it fails.",
                "context": "Read AGENTS.md first.",
                "worktree": true,
                "agent": "claude",
            },
            "appContext": null,
            "mcpAppUi": null,
            "pluginId": null,
            "readOnlyHint": null,
            "result": null,
            "error": null,
            "durationMs": 11,
        });
        item("mcpToolCall", "c-one", with(common, fields))
    }

    fn answered(status: &str, outcome: &SubSessionOutcome) -> Value {
        asked(json!({
            "status": status,
            "result": {
                "content": [{ "type": "text", "text": "words for the model" }],
                "structuredContent": null,
                "_meta": { START_OUTCOME: outcome.label() },
            },
        }))
    }

    fn drawn(given: &Value, place: crate::codex::rows::Place<'_>) -> Card {
        let row = only(given, place);
        assert_eq!(row.id, format!("c-one@{TURN}"));
        match row.body {
            ItemBody::Card(card) => *card,
            other => panic!("no card: {other:?}"),
        }
    }

    fn told(card: &Card) -> (Option<&str>, Option<SubSessionRefusal>, Option<u32>) {
        match &card.ask {
            CardAsk::SubSession {
                session,
                refusal,
                limit,
                ..
            } => (session.as_deref(), *refusal, *limit),
            other => panic!("another card: {other:?}"),
        }
    }

    #[test]
    fn a_start_is_the_card_that_waits_for_it() {
        let card = drawn(&open(asked(json!({ "status": "inProgress" }))), RUNS);
        assert_eq!(card.state, CardState::Pending);
        assert_eq!(
            card.ask,
            CardAsk::SubSession {
                title: "Fix the flaky test".to_owned(),
                prompt: "Find out why it fails.".to_owned(),
                folder: None,
                is_worktree: true,
                session: None,
                refusal: None,
                limit: None,
                provider: Some(Provider::Claude),
                resets_at: None,
            }
        );
    }

    /// Codex's own conversations say nothing of being with Codex, as Claude's say nothing of
    /// Claude.
    #[test]
    fn only_another_agent_is_named() {
        for (agent, named) in [
            (json!("codex"), None),
            (Value::Null, None),
            (json!("claude"), Some(Provider::Claude)),
            (json!("somebody"), None),
        ] {
            let arguments = json!({ "title": "one", "prompt": "Go", "agent": agent });
            let card = drawn(&asked(json!({ "arguments": arguments })), RUNS);
            let CardAsk::SubSession { provider, .. } = card.ask else {
                panic!("another card");
            };
            assert_eq!(provider, named, "{agent}");
        }
    }

    #[test]
    fn what_came_of_it_is_on_the_card_live_and_from_history() {
        let cap = refused(Some(SubSessionRefusal::ChatLimit), Some(4));
        for (status, outcome, expected) in [
            ("completed", started(SESSION), (Some(SESSION), None, None)),
            ("completed", refused(None, None), (None, None, None)),
            // A tool that says why not has failed, in Codex's words.
            (
                "failed",
                cap,
                (None, Some(SubSessionRefusal::ChatLimit), Some(4)),
            ),
        ] {
            let given = answered(status, &outcome);
            for place in [RUNS, OVER] {
                let card = drawn(&given, place);
                let state = CardState::Answered {
                    answer: CardAnswer::SubSession {
                        is_started: outcome.is_started,
                    },
                    by: ViewerKind::Unknown,
                    at: time(11),
                    viewer: None,
                    label: None,
                };
                assert_eq!(card.state, state, "{outcome:?}");
                assert_eq!(told(&card), expected, "{outcome:?}");
            }
        }
    }

    #[test]
    fn one_that_ended_with_nothing_said_waits_for_nobody() {
        let error = json!({ "status": "failed", "error": { "message": "user cancelled" } });
        let odd = json!({ "result": { "content": [], "_meta": { START_OUTCOME: "?" } } });
        for given in [asked(error), asked(json!({})), asked(odd)] {
            assert_eq!(drawn(&given, RUNS).state, CardState::Cancelled, "{given}");
        }
        let cut_short = open(asked(json!({ "status": "inProgress" })));
        assert_eq!(drawn(&cut_short, OVER).state, CardState::Cancelled);
    }

    #[test]
    fn a_call_is_known_by_the_item_it_is_shown_as() {
        let shown = |status: &str| only(&asked(json!({ "status": status })), RUNS).id;
        let thread = Some(SESSION.to_owned());
        let data = json!({ "session_id": SESSION, "turn_id": TURN, "thread_id": SESSION });
        for data in [data.clone(), json!(data.to_string())] {
            let meta = json!({ "callId": "c-one", "threadId": SESSION, TURN_DATA: data });
            let caller = ToolCaller::of(&meta).expect("it says which");
            assert_eq!((caller.item, &caller.thread), (shown("completed"), &thread));
        }
        let long = "call_0000000000000001";
        for data in [data, Value::Null, json!("no object")] {
            let caller = ToolCaller::of(&json!({ "callId": long, TURN_DATA: data }));
            let expected = ToolCaller {
                item: long.to_owned(),
                thread: None,
            };
            assert_eq!(caller, Some(expected));
        }
    }

    #[test]
    fn a_call_that_does_not_say_which_it_is_has_no_item() {
        for meta in [
            Value::Null,
            json!({}),
            json!({ "progressToken": 1 }),
            json!({ "callId": "", TURN_DATA: { "turn_id": TURN } }),
            json!({ "callId": 7, TURN_DATA: { "turn_id": TURN } }),
            json!({ "callId": "c-one" }),
            json!({ "callId": "c-one", TURN_DATA: { "turn_id": "" } }),
            json!({ "callId": "c-one", TURN_DATA: "{" }),
        ] {
            assert_eq!(ToolCaller::of(&meta), None, "{meta}");
        }
    }

    /// The other tools of that server, and a tool of that name of any other's, are calls.
    #[test]
    fn nothing_else_is_a_card() {
        for (server, tool) in [
            (SESSIONS_SERVER, "list_sessions"),
            (SESSIONS_SERVER, "send_to_session"),
            ("notes", START_SESSION),
        ] {
            let row = only(&asked(json!({ "server": server, "tool": tool })), RUNS);
            let is_call = matches!(&row.body, ItemBody::Tool(call)
                if call.name == format!("mcp__{server}__{tool}"));
            assert!(is_call, "{:?}", row.body);
        }
    }
}
