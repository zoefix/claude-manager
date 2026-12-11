//! A card nobody answered while the plugin's hook could wait: the bridge withdraws it as
//! `expired`, it moves to the CLI's own dialog in the terminal, the conversation says so until
//! the session moves on, and an answer that comes after is refused rather than taken.

mod support;

use cm_chat::conversation::CommandRefused;
use cm_chat_proto::{
    AttentionReason, CannotSend, CardState, ChatCommandResult, ChatNeed, ConversationState,
    ItemBody, ViewerKind,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, event, text, tool_end, turn_end};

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

fn expired(id: &str) -> Value {
    json!({ "type": "permission_cancel", "id": id, "reason": "expired" })
}

fn answering(kind: &str) -> Value {
    let answer = match kind {
        "question" => json!({ "kind": "question", "answers": [{ "labels": ["Postgres"] }] }),
        "plan" => {
            json!({ "kind": "plan", "decision": { "kind": "approve", "then": "acceptEdits" } })
        }
        _ => json!({ "kind": "permission", "decision": "allow" }),
    };
    json!({ "kind": "answer", "card": "request-4", "answer": answer })
}

fn card_state(harness: &Harness) -> CardState {
    harness
        .items()
        .into_iter()
        .find_map(|item| match item.body {
            ItemBody::Card(card) if item.id == "request-4" => Some(card.state),
            _ => None,
        })
        .expect("the card")
}

fn moved(reason: AttentionReason) -> Option<ChatNeed> {
    Some(ChatNeed::Terminal {
        reason,
        is_expired: true,
        prompt: None,
    })
}

fn need(harness: &Harness) -> Option<ChatNeed> {
    harness.viewer().status.and_then(|status| status.need)
}

#[test]
fn a_card_that_expired_moves_to_the_terminal_and_the_conversation_waits_there() {
    for (kind, reason, state) in [
        (
            "question",
            AttentionReason::Question,
            ConversationState::NeedsAnswer,
        ),
        (
            "plan",
            AttentionReason::Plan,
            ConversationState::NeedsPlanReview,
        ),
        (
            "permission",
            AttentionReason::Permission,
            ConversationState::NeedsApproval,
        ),
    ] {
        let mut harness = Harness::started();
        harness.lines(vec![request("4", kind), expired("4")]);
        assert_eq!(
            card_state(&harness),
            CardState::InTerminal { is_expired: true }
        );
        let status = harness.viewer().status.expect("a status");
        assert_eq!(
            (status.state, status.need, status.cannot_send),
            (state, moved(reason), Some(CannotSend::InTerminal)),
            "{kind}"
        );
    }
}

#[test]
fn the_desktop_hears_which_question_moved() {
    let mut harness = Harness::started();
    harness.lines(vec![request("4", "question"), expired("4")]);
    let attention = harness
        .conversation
        .chat_desktop()
        .attention
        .expect("attention");
    assert_eq!(
        (
            attention.reason,
            attention.message.as_str(),
            attention.is_expired
        ),
        (AttentionReason::Question, "Which database?", true)
    );
}

#[test]
fn an_answer_after_the_card_moved_is_refused_from_any_viewer_and_never_sent() {
    let mut harness = Harness::started();
    harness.lines(vec![request("4", "question"), expired("4")]);
    let phone = harness.command_from(
        ViewerKind::Phone,
        "phone-1",
        answering("question"),
        Vec::new(),
    );
    assert!(matches!(phone, Err(CommandRefused::Expired)), "{phone:?}");
    let desk = harness.command("desk-1", answering("question"));
    assert!(matches!(desk, Err(CommandRefused::Expired)), "{desk:?}");
    assert!(harness.sent("answer").is_empty());
    assert_eq!(
        card_state(&harness),
        CardState::InTerminal { is_expired: true }
    );
}

/// The bridge withdraws only what it took no answer for: an answer given here just before the
/// request expired never reached the hook, so the card moves all the same.
#[test]
fn an_answer_the_bridge_never_took_moves_with_its_card() {
    for kind in ["question", "plan", "permission"] {
        let mut harness = Harness::started();
        harness.line(request("4", kind));
        let given = harness.command_from(ViewerKind::Phone, "phone-1", answering(kind), Vec::new());
        assert_eq!(given.ok(), Some(ChatCommandResult::Done), "{kind}");
        harness.lines(vec![
            expired("4"),
            json!({ "type": "answer_refused", "id": "4", "reason": "expired" }),
        ]);
        assert_eq!(
            card_state(&harness),
            CardState::InTerminal { is_expired: true },
            "{kind}"
        );
        assert!(
            matches!(
                need(&harness),
                Some(ChatNeed::Terminal {
                    is_expired: true,
                    ..
                })
            ),
            "{kind}"
        );
    }
}

#[test]
fn a_refused_answer_alone_moves_a_card_still_shown_as_answered() {
    let mut harness = Harness::started();
    harness.line(request("4", "permission"));
    harness.command("k1", answering("permission")).ok();
    harness.line(json!({ "type": "answer_refused", "id": "4", "reason": "expired" }));
    assert_eq!(
        card_state(&harness),
        CardState::InTerminal { is_expired: true }
    );
}

/// Only an expiry moves an answered card: a stop, or a card handed to the terminal, leaves
/// what was answered as it was, as before.
#[test]
fn other_withdrawals_leave_an_answered_card_alone() {
    for reason in [json!("aborted"), json!(null), json!("someday")] {
        let mut harness = Harness::started();
        harness.line(request("4", "permission"));
        harness.command("k1", answering("permission")).ok();
        harness.line(json!({ "type": "permission_cancel", "id": "4", "reason": reason }));
        assert!(
            matches!(card_state(&harness), CardState::Answered { .. }),
            "{reason}"
        );
        assert_eq!(need(&harness), None, "{reason}");
    }
    let mut harness = Harness::started();
    harness.lines(vec![
        request("4", "permission"),
        json!({ "type": "permission_cancel", "id": "4", "reason": "someday" }),
    ]);
    assert_eq!(
        card_state(&harness),
        CardState::InTerminal { is_expired: false }
    );
}

/// The dialog the card moved to is the one the plugin tells of next: the conversation keeps
/// saying that a card moved, and which kind.
#[test]
fn the_plugins_word_on_the_same_dialog_keeps_it_a_moved_card() {
    let mut harness = Harness::started();
    harness.lines(vec![
        request("4", "question"),
        expired("4"),
        event(json!({ "kind": "attention", "reason": "permission", "message": "Claude needs your permission", "skipped": false })),
    ]);
    assert_eq!(need(&harness), moved(AttentionReason::Question));
}

/// Answered in the terminal, the session goes on: the conversation works again, and a phone and
/// the desktop see it without anything else.
#[test]
fn answered_in_the_terminal_the_conversation_goes_on() {
    let endings = vec![
        tool_end("toolu_1", json!({})),
        text("t", "0.0", "Postgres it is."),
        turn_end("t", "answer"),
    ];
    for ending in endings {
        let mut harness = Harness::started();
        harness.lines(vec![
            event(json!({ "kind": "turn_start", "turn": "t" })),
            request("4", "question"),
            expired("4"),
        ]);
        assert_eq!(need(&harness), moved(AttentionReason::Question));
        harness.line(ending.clone());
        let status = harness.viewer().status.expect("a status");
        assert_eq!(status.need, None, "{ending}");
        assert_eq!(status.cannot_send, None, "{ending}");
        assert_ne!(status.state, ConversationState::NeedsAnswer, "{ending}");
        assert_eq!(
            card_state(&harness),
            CardState::InTerminal { is_expired: true },
            "{ending}"
        );
    }
}

#[test]
fn an_expiry_of_a_card_already_settled_changes_nothing() {
    let mut harness = Harness::started();
    harness.lines(vec![
        request("4", "permission"),
        json!({ "type": "permission_cancel", "id": "4", "reason": "aborted" }),
        expired("4"),
    ]);
    assert_eq!(card_state(&harness), CardState::Cancelled);
    assert_eq!(need(&harness), None);
}
