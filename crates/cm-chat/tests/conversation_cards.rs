//! Cards, the first answer that wins, what the hooks beneath overrule, and what the CLI waits for
//! in its terminal: the desktop's `chatModel.test.ts`, with viewers answering through commands.

mod support;

use cm_chat::conversation::{CommandRefused, Fact};
use cm_chat_proto::{
    AttentionReason, CardState, ChatCommandResult, ChatNeed, ConversationState, ItemBody,
    ViewerKind,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{
    Harness, assert_matches, event, permission, text, tool_end, tool_start, turn_end, turn_start,
    user,
};

fn request(id: &str, kind: &str) -> Value {
    let (tool, input) = match kind {
        "question" => (
            "AskUserQuestion",
            json!({ "questions": [{ "question": "Which database?", "header": "DB", "options": [
                { "label": "Postgres" }, { "label": "SQLite" },
            ] }] }),
        ),
        "plan" => ("ExitPlanMode", json!({ "plan": "1. a" })),
        _ => ("Bash", json!({ "command": "ls" })),
    };
    json!({ "type": "permission", "id": id, "kind": kind, "tool": tool, "input": input, "canRemember": false })
}

fn allow() -> Value {
    json!({ "kind": "permission", "decision": "allow" })
}

fn answer(card: &str, answer: Value) -> Value {
    json!({ "kind": "answer", "card": card, "answer": answer })
}

fn allowing(kind: &str) -> Value {
    match kind {
        "question" => json!({ "kind": "question", "answers": [{ "labels": ["Postgres"] }] }),
        "plan" => {
            json!({ "kind": "plan", "decision": { "kind": "approve", "then": "acceptEdits" } })
        }
        _ => allow(),
    }
}

fn settled(id: &str, outcome: &str, reason: &str) -> Value {
    event(json!({ "kind": "permission_settled", "id": id, "outcome": outcome, "reason": reason }))
}

fn card_state(harness: &Harness, id: &str) -> CardState {
    harness
        .items()
        .into_iter()
        .find_map(|item| match item.body {
            ItemBody::Card(card) if item.id == id => Some(card.state),
            _ => None,
        })
        .expect("the card")
}

fn need(harness: &Harness) -> Option<ChatNeed> {
    harness.viewer().status.and_then(|status| status.need)
}

#[test]
fn moves_a_waiting_permission_to_the_terminal_when_the_bridge_cancels_it() {
    let mut harness = Harness::started();
    harness.lines(vec![
        permission("4"),
        json!({ "type": "permission_cancel", "id": "4" }),
    ]);
    assert_eq!(
        card_state(&harness, "request-4"),
        CardState::InTerminal { is_expired: false }
    );
}

#[test]
fn records_the_person_answering_and_tells_the_bridge() {
    let mut harness = Harness::started();
    harness.line(permission("4"));
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.state, ConversationState::NeedsApproval);
    assert_eq!(
        harness.command("k1", answer("request-4", allow())).ok(),
        Some(ChatCommandResult::Done)
    );
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "state": { "state": "answered", "answer": { "kind": "permission", "decision": "allow" }, "by": "desktop" } } }),
    );
    assert_eq!(
        harness.sent("answer"),
        [json!({
            "type": "answer", "id": "4", "decision": "allow",
            "label": r#"{"kind":"permission","decision":"allow"}"#,
        })]
    );
    assert_eq!(need(&harness), None);
}

#[test]
fn takes_the_first_answer_and_tells_a_later_viewer_it_was_answered() {
    let mut harness = Harness::started();
    harness.line(permission("4"));
    let first = harness.command_from(
        ViewerKind::Phone,
        "phone-1",
        answer("request-4", allow()),
        Vec::new(),
    );
    assert_eq!(first.ok(), Some(ChatCommandResult::Done));
    let deny = json!({ "kind": "permission", "decision": "deny", "note": "no" });
    let second = harness.command("desk-1", answer("request-4", deny));
    let Ok(ChatCommandResult::AlreadyAnswered { item }) = second else {
        panic!("not already answered: {second:?}");
    };
    assert_matches(
        &item,
        json!({ "body": { "state": { "state": "answered", "by": "phone" } } }),
    );
    assert_eq!(harness.sent("answer").len(), 1);
}

#[test]
fn leaves_a_card_beyond_the_phones_limits_to_the_desktop() {
    let mut harness = Harness::started();
    let options: Vec<Value> = (0..6)
        .map(|n| json!({ "label": format!("option {n}") }))
        .collect();
    harness.line(
        json!({ "type": "permission", "id": "5", "kind": "question", "tool": "AskUserQuestion",
        "input": { "questions": [{ "question": "Which?", "options": options }] } }),
    );
    let picked = json!({ "kind": "question", "answers": [{ "labels": ["option 1"] }] });
    let refused = harness.command_from(
        ViewerKind::Phone,
        "phone-1",
        answer("request-5", picked.clone()),
        Vec::new(),
    );
    assert!(
        matches!(refused, Err(CommandRefused::DesktopOnly)),
        "{refused:?}"
    );
    assert_eq!(card_state(&harness, "request-5"), CardState::Pending);
    assert!(
        harness
            .command("desk-1", answer("request-5", picked))
            .is_ok()
    );
}

#[test]
fn turns_away_an_answer_the_card_did_not_offer() {
    let mut harness = Harness::started();
    harness.line(request("6", "question"));
    let unknown = json!({ "kind": "question", "answers": [{ "labels": ["MySQL"] }] });
    let refused = harness.command("k1", answer("request-6", unknown));
    assert!(
        matches!(refused, Err(CommandRefused::AnswerMismatch)),
        "{refused:?}"
    );
    let missing = harness.command("k2", answer("request-9", allow()));
    assert!(
        matches!(missing, Err(CommandRefused::NoCard)),
        "{missing:?}"
    );
    assert!(harness.sent("answer").is_empty());
}

#[test]
fn hands_a_card_to_the_terminal_only_when_asked() {
    let mut harness = Harness::started();
    harness.line(permission("4"));
    let handed = harness.command("k1", answer("request-4", json!({ "kind": "terminal" })));
    assert_eq!(handed.ok(), Some(ChatCommandResult::Done));
    assert_eq!(
        card_state(&harness, "request-4"),
        CardState::InTerminal { is_expired: false }
    );
    assert_eq!(
        harness.sent("answer"),
        [json!({ "type": "answer", "id": "4", "decision": "terminal" })]
    );
    assert!(harness.sent("view").is_empty());
}

#[test]
fn falls_back_to_the_terminal_and_leaves_nothing_waiting() {
    let mut harness = Harness::started();
    harness.line(permission("4"));
    harness.fact(Fact::BridgeExited);
    assert_eq!(
        card_state(&harness, "request-4"),
        CardState::InTerminal { is_expired: false }
    );
    let viewer = harness.viewer();
    assert!(matches!(
        viewer.end,
        Some(cm_chat_proto::ChatEventBody::Ended {
            reason: cm_chat_proto::ChatEndReason::Exited
        })
    ));
    let status = viewer.status.expect("a status");
    assert_eq!(
        (status.state, status.is_live, status.need),
        (ConversationState::Finished, false, None)
    );
}

#[test]
fn gives_a_permission_card_the_ways_to_remember_its_answer_none_when_the_line_had_none() {
    let mut harness = Harness::started();
    harness.lines(vec![
        json!({ "type": "permission", "id": "7", "kind": "permission", "tool": "Bash", "input": {}, "canRemember": true,
            "suggestions": [{ "type": "setMode", "mode": "auto", "destination": "session" }, 7] }),
        permission("8"),
    ]);
    let items = harness.items();
    assert_matches(
        &items[0],
        json!({ "body": { "ask": { "options": [{ "index": 0, "kind": "mode", "scope": "session", "subjects": ["auto"] }] } } }),
    );
    assert_matches(&items[1], json!({ "body": { "ask": { "options": [] } } }));
}

#[test]
fn marks_what_the_person_allowed_as_refused_and_keeps_their_answer_beside_it() {
    let mut harness = Harness::started();
    harness.line(permission("7"));
    harness.command("k1", answer("request-7", allow())).ok();
    harness.line(settled("7", "denied", "Refused by policy."));
    assert_matches(
        &harness.items()[0],
        json!({ "id": "request-7", "body": { "state": { "state": "settled", "answer": { "decision": "allow" },
            "outcome": "denied", "reason": "Refused by policy." } } }),
    );
}

#[test]
fn marks_an_answered_question_or_plan_that_claude_code_asks_again_in_the_terminal() {
    for kind in ["question", "plan"] {
        let mut harness = Harness::started();
        harness.line(request("8", kind));
        harness
            .command("k1", answer("request-8", allowing(kind)))
            .ok();
        harness.line(settled("8", "ask", "Confirm in the terminal."));
        assert_matches(
            &harness.items()[0],
            json!({ "body": { "state": { "state": "settled", "outcome": "ask", "reason": "Confirm in the terminal." } } }),
        );
    }
}

#[test]
fn touches_only_the_card_an_overruling_names() {
    let mut harness = Harness::started();
    harness.lines(vec![permission("1"), permission("2")]);
    harness.command("k1", answer("request-1", allow())).ok();
    harness.command("k2", answer("request-2", allow())).ok();
    harness.lines(vec![
        settled("2", "denied", ""),
        settled("unknown", "denied", ""),
    ]);
    assert!(matches!(
        card_state(&harness, "request-1"),
        CardState::Answered { .. }
    ));
    assert!(matches!(
        card_state(&harness, "request-2"),
        CardState::Settled { .. }
    ));
    assert_eq!(harness.items().len(), 2);
}

#[test]
fn says_nothing_of_a_card_the_person_did_not_allow() {
    let deny = json!({ "kind": "permission", "decision": "deny" });
    let cases: Vec<(Option<Value>, Option<Value>, &str)> = vec![
        (None, None, "pending"),
        (Some(deny), None, "answered"),
        (Some(json!({ "kind": "terminal" })), None, "inTerminal"),
        (
            None,
            Some(json!({ "type": "permission_cancel", "id": "3", "reason": "aborted" })),
            "cancelled",
        ),
    ];
    for (given, line, state) in cases {
        let mut harness = Harness::started();
        harness.line(permission("3"));
        if let Some(given) = given {
            harness.command("k1", answer("request-3", given)).ok();
        }
        if let Some(line) = line {
            harness.line(line);
        }
        harness.line(settled("3", "denied", ""));
        assert_matches(
            &harness.items()[0],
            json!({ "body": { "state": { "state": state } } }),
        );
    }
}

#[test]
fn takes_the_latest_word_on_a_card() {
    let mut harness = Harness::started();
    harness.line(request("5", "plan"));
    harness
        .command("k1", answer("request-5", allowing("plan")))
        .ok();
    harness.lines(vec![
        settled("5", "ask", "first"),
        settled("5", "denied", "then"),
    ]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "state": { "state": "settled", "outcome": "denied", "reason": "then" } } }),
    );
}

fn attention(reason: &str, message: &str) -> Value {
    event(json!({ "kind": "attention", "reason": reason, "message": message, "skipped": false }))
}

fn waiting() -> Harness {
    let mut harness = Harness::started();
    harness.line(attention("question", "Which database?"));
    harness
}

fn in_terminal(reason: AttentionReason) -> Option<ChatNeed> {
    Some(ChatNeed::Terminal {
        reason,
        is_expired: false,
        prompt: None,
    })
}

#[test]
fn says_the_cli_waits_in_the_terminal_and_only_for_the_latest() {
    let mut harness = waiting();
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.need, in_terminal(AttentionReason::Question));
    assert_eq!(
        status.cannot_send,
        Some(cm_chat_proto::CannotSend::InTerminal)
    );
    harness.line(attention("permission", ""));
    assert_eq!(need(&harness), in_terminal(AttentionReason::Permission));
}

#[test]
fn is_over_once_the_session_moves_on() {
    let cases = vec![
        tool_end("a", json!({})),
        tool_end("n", json!({ "agent": "a1", "isError": true })),
        turn_end("t", "answer"),
        turn_end("t", "aborted"),
        text("t", "0.0", "So"),
        permission("9"),
    ];
    for line in cases {
        let mut harness = waiting();
        harness.line(line.clone());
        let is_terminal = matches!(need(&harness), Some(ChatNeed::Terminal { .. }));
        assert!(!is_terminal, "{line}");
    }
}

#[test]
fn stays_through_what_does_not_move_the_session_on() {
    let mut harness = waiting();
    harness.lines(vec![
        event(json!({ "kind": "thinking", "turn": "t", "block": "0.0", "text": "Hm" })),
        tool_start("a", "Bash", json!({})),
        turn_start("u"),
        event(json!({ "kind": "step", "model": "claude-opus-5-5", "effort": null })),
        event(json!({ "kind": "tokens", "output": 3 })),
        event(json!({ "kind": "plan", "items": [] })),
        user("hi"),
        event(json!({ "kind": "notice", "code": "submit_failed", "detail": "" })),
        settled("1", "ask", ""),
        json!({ "type": "permission_cancel", "id": "1" }),
    ]);
    assert_eq!(need(&harness), in_terminal(AttentionReason::Question));
}

#[test]
fn is_over_when_the_session_goes_away_and_can_wait_again_after_it_was_over() {
    let mut gone = waiting();
    gone.fact(Fact::ProgramExited { is_failure: false });
    assert_eq!(need(&gone), None);
    let mut again = waiting();
    again.lines(vec![turn_end("t", "answer"), attention("plan", "")]);
    assert_eq!(need(&again), in_terminal(AttentionReason::Plan));
    let status = again.viewer().status.expect("a status");
    assert_eq!(status.state, ConversationState::NeedsPlanReview);
}

#[test]
fn remembers_for_the_rest_of_the_session_that_a_prompt_was_skipped() {
    let mut harness = Harness::started();
    let skipped = |is_skipped: bool| {
        event(
            json!({ "kind": "attention", "reason": "question", "message": "", "skipped": is_skipped }),
        )
    };
    harness.lines(vec![
        skipped(true),
        skipped(false),
        tool_end("a", json!({})),
        turn_end("t", "answer"),
        support::hello(),
    ]);
    let org = &harness.conversation.desktop().org;
    assert!(org.has_skipped_prompt);
    assert_eq!(org.tier, Some(cm_chat::wire::PluginTier::User));
    harness.fact(Fact::BridgeExited);
    assert!(harness.conversation.desktop().org.has_skipped_prompt);
    let mut seen = Harness::started();
    seen.line(skipped(false));
    assert!(!seen.conversation.desktop().org.has_skipped_prompt);
}
