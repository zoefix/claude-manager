//! A start card in a conversation with Claude while its start is carried out: nobody is asked any
//! more, and it says what came of it once that is known.

mod support;

use cm_chat::conversation::{Input, OwnCard};
use cm_chat::translate::{SubSessionOutcome, is_starting, starting};
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ChatCommandResult, ConversationState, ItemBody,
    SubSessionRefusal,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, at, permission, turn_end, turn_start};

const CARD: &str = "request-7";
const SESSION: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn asks_to_start() -> Value {
    json!({ "type": "permission", "id": "7", "kind": "session", "tool": "mcp__cm__start_session",
        "input": { "title": "Fix the login", "prompt": "Find out why it fails.", "agent": "codex" } })
}

fn card(harness: &Harness, id: &str) -> Card {
    let mut items = harness.items().into_iter();
    let item = items.find(|item| item.id == id).expect("the card");
    match item.body {
        ItemBody::Card(card) => *card,
        other => panic!("not a card: {other:?}"),
    }
}

/// One whose start card waits, and that card as the daemon says it is being started.
fn asked() -> (Harness, OwnCard) {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), asks_to_start()]);
    let card = starting(&card(&harness, CARD), at(0)).expect("it waits");
    let id = CARD.to_owned();
    (harness, OwnCard { id, card })
}

fn outcome(session: Option<&str>, refusal: Option<SubSessionRefusal>) -> SubSessionOutcome {
    SubSessionOutcome {
        is_started: session.is_some(),
        session: session.map(str::to_owned),
        refusal,
        limit: None,
        resets_at: None,
    }
}

#[test]
fn one_being_started_asks_nobody_and_then_says_what_came_of_it() {
    let refused = outcome(None, Some(SubSessionRefusal::ServerFailed));
    for (decision, came) in [("allow", outcome(Some(SESSION), None)), ("deny", refused)] {
        let (mut harness, starts) = asked();
        assert!(harness.input(Input::OwnCard(starts.clone())) > 0);
        assert!(is_starting(&card(&harness, CARD)));
        assert_eq!(harness.input(Input::OwnCard(starts)), 0, "told once");
        let status = harness.viewer().status.expect("a status");
        assert_eq!(
            (status.state, status.need),
            (ConversationState::Replying, None)
        );

        let skip = json!({ "kind": "subSession", "isStarted": false });
        let pressed = json!({ "kind": "answer", "card": CARD, "answer": skip });
        let late = harness.command("k1", pressed);
        assert!(
            matches!(late, Ok(ChatCommandResult::AlreadyAnswered { .. })),
            "{late:?}"
        );
        assert!(harness.sent("answer").is_empty());

        harness.line(
            json!({ "type": "answered", "id": "7", "decision": decision, "label": came.label() }),
        );
        let card = card(&harness, CARD);
        assert!(!is_starting(&card));
        let CardAsk::SubSession {
            session, refusal, ..
        } = &card.ask
        else {
            panic!("another card: {card:?}");
        };
        assert_eq!((session, refusal), (&came.session, &came.refusal));
        let CardState::Answered { answer, .. } = &card.state else {
            panic!("not answered: {card:?}");
        };
        let is_started = came.is_started;
        assert_eq!(*answer, CardAnswer::SubSession { is_started });
    }
}

#[test]
fn one_being_started_goes_with_its_turn() {
    for ending in [
        json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }),
        turn_end("t", "aborted"),
    ] {
        let (mut harness, starts) = asked();
        harness.input(Input::OwnCard(starts));
        harness.line(ending);
        assert_eq!(card(&harness, CARD).state, CardState::Cancelled);
    }
}

#[test]
fn only_a_start_card_that_still_waits_is_said_to_be_started() {
    let (mut harness, starts) = asked();
    harness.line(json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }));
    assert_eq!(harness.input(Input::OwnCard(starts)), 0);
    assert_eq!(card(&harness, CARD).state, CardState::Cancelled);

    harness.lines(vec![turn_start("t2"), permission("8")]);
    assert_eq!(starting(&card(&harness, "request-8"), at(0)), None);
}
