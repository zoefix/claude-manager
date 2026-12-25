//! Sub-sessions of a conversation with Codex: the card of a start, which the app's own tool
//! settles with its answer, and what the app says there for another conversation.

mod codex_bed;

use cm_chat::codex::{CodexInput, RELAYED_KEY, SESSIONS_SERVER, START_OUTCOME, START_SESSION};
use cm_chat::conversation::OwnCard;
use cm_chat::translate::{SubSessionOutcome, is_starting, starting};
use cm_chat_proto::{
    CardAnswer, CardAsk, CardState, ConversationState, ItemBody, Provider, SubSessionRefusal,
    ViewerKind,
};
use codex_bed::past::{open, over, said, turn};
use codex_bed::{Bed, MAIN, START_MS, at, person};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const CALL: &str = "call_0000000000000one";
const SESSION: &str = "01a00000-0000-7000-8000-00000000000c";

/// The call as the server tells of it; `outcome` is what the tool said came of it.
fn start(status: &str, outcome: Option<&SubSessionOutcome>) -> Value {
    let result = outcome.map(|outcome| {
        json!({
            "content": [{ "type": "text", "text": "words for the model" }],
            "structuredContent": null,
            "_meta": { START_OUTCOME: outcome.label() },
        })
    });
    json!({
        "type": "mcpToolCall",
        "id": CALL,
        "server": SESSIONS_SERVER,
        "tool": START_SESSION,
        "status": status,
        "arguments": {
            "title": "Fix the login",
            "prompt": "Find out why it fails.",
            "context": "Read AGENTS.md first.",
            "agent": "claude",
        },
        "result": result,
        "error": null,
    })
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

/// Started, refused, and skipped by the person.
fn outcomes() -> [(&'static str, SubSessionOutcome); 3] {
    let refusal = Some(SubSessionRefusal::SignedOut);
    [
        ("completed", outcome(Some(SESSION), None)),
        ("failed", outcome(None, refusal)),
        ("completed", outcome(None, None)),
    ]
}

/// The card, which says what came of the start.
fn assert_answered(bed: &Bed, expected: &SubSessionOutcome) {
    let cards = bed.cards();
    let [(id, card)] = &cards[..] else {
        panic!("one card: {cards:?}");
    };
    assert_eq!(id, CALL);
    let CardAsk::SubSession {
        title,
        session,
        refusal,
        provider,
        ..
    } = &card.ask
    else {
        panic!("another card: {card:?}");
    };
    assert_eq!(title, "Fix the login");
    assert_eq!(*provider, Some(Provider::Claude));
    assert_eq!((session, refusal), (&expected.session, &expected.refusal));
    let CardState::Answered { answer, by, .. } = &card.state else {
        panic!("not answered: {card:?}");
    };
    let is_started = expected.is_started;
    assert_eq!(*answer, CardAnswer::SubSession { is_started });
    assert_eq!(*by, ViewerKind::Unknown);
}

#[test]
fn a_start_waits_on_its_card_until_the_tool_says_what_came_of_it() {
    for (status, outcome) in outcomes() {
        let mut bed = Bed::open();
        bed.runs("split it off", TURN);
        bed.begins(MAIN, TURN, start("inProgress", None));
        assert_eq!(bed.card_states(), [CardState::Pending]);
        // The person is asked by the card alone, as in a conversation with Claude.
        assert_eq!(bed.state(), ConversationState::Replying);
        bed.ends(MAIN, TURN, start(status, Some(&outcome)));
        assert_answered(&bed, &outcome);
        bed.turn_ended(MAIN, TURN, "completed");
        assert_answered(&bed, &outcome);
        assert_eq!(bed.state(), ConversationState::Idle);
    }
}

/// The server says no more of a call that was at work when its turn was stopped.
#[test]
fn a_stopped_turn_takes_the_card_with_it() {
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    bed.begins(MAIN, TURN, start("inProgress", None));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
}

#[test]
fn a_call_that_came_to_nothing_leaves_no_card_that_waits() {
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    let mut failed = start("failed", None);
    failed["error"] = json!({ "message": "connection closed" });
    bed.whole(MAIN, TURN, &failed);
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
}

#[test]
fn the_history_says_the_same_of_it() {
    for (status, outcome) in outcomes() {
        let items = json!([
            said("item-of-the-first-0000", "key-1", "split it off"),
            over(start(status, Some(&outcome))),
        ]);
        let first = turn(TURN, "completed", Some(START_MS / 1000 - 30), items);
        let bed = Bed::resumed("idle", json!([first]));
        assert_answered(&bed, &outcome);
    }
}

/// What came of it may be known only from the history: the connection broke while it waited.
#[test]
fn one_answered_while_nobody_listened_is_answered_once_it_is_read() {
    let (status, outcome) = outcomes()[0].clone();
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    bed.begins(MAIN, TURN, start("inProgress", None));
    let items = json!([
        said(&format!("item-of-{TURN}-0000"), "key-1", "split it off"),
        over(start(status, Some(&outcome))),
    ]);
    let first = turn(TURN, "completed", Some(START_MS / 1000), items);
    bed.come_back("idle", json!([first]));
    assert_answered(&bed, &outcome);
}

/// A stopped turn has nothing in the history of what was at work in it.
#[test]
fn one_the_history_leaves_out_waits_no_more() {
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    bed.begins(MAIN, TURN, start("inProgress", None));
    let items = json!([said(
        &format!("item-of-{TURN}-0000"),
        "key-1",
        "split it off"
    )]);
    // Over for long enough to be told right.
    let first = turn(TURN, "interrupted", Some(START_MS / 1000 - 30), items);
    bed.come_back("idle", json!([first]));
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
}

/// The person still has it before them when the connection is there again.
#[test]
fn one_that_still_waits_goes_on_waiting_over_a_new_connection() {
    let (status, outcome) = outcomes()[0].clone();
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    bed.begins(MAIN, TURN, start("inProgress", None));
    let items = json!([
        said(&format!("item-of-{TURN}-0000"), "key-1", "split it off"),
        open(start("inProgress", None)),
    ]);
    let first = turn(TURN, "inProgress", None, items);
    bed.come_back("active", json!([first]));
    assert_eq!(bed.card_states(), [CardState::Pending]);
    bed.ends(MAIN, TURN, start(status, Some(&outcome)));
    assert_answered(&bed, &outcome);
}

/// The app carries out the start.
fn is_started(bed: &mut Bed) {
    let (id, card) = bed.cards().remove(0);
    let card = starting(&card, at(bed.now)).expect("it waits");
    bed.input(CodexInput::OwnCard(OwnCard { id, card }));
}

#[test]
fn one_being_started_asks_nobody_until_the_tool_says_what_came_of_it() {
    for (status, outcome) in outcomes() {
        let mut bed = Bed::open();
        bed.runs("split it off", TURN);
        bed.begins(MAIN, TURN, start("inProgress", None));
        is_started(&mut bed);
        assert!(is_starting(&bed.cards()[0].1));
        assert_eq!(bed.state(), ConversationState::Replying);
        // The history says of a call that runs no more than that.
        let items = json!([
            said(&format!("item-of-{TURN}-0000"), "key-1", "split it off"),
            open(start("inProgress", None)),
        ]);
        let first = turn(TURN, "inProgress", None, items);
        bed.come_back("active", json!([first]));
        assert!(is_starting(&bed.cards()[0].1));
        bed.ends(MAIN, TURN, start(status, Some(&outcome)));
        assert_answered(&bed, &outcome);
    }
}

#[test]
fn a_stopped_turn_takes_one_being_started_with_it() {
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    bed.begins(MAIN, TURN, start("inProgress", None));
    is_started(&mut bed);
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
}

/// Each message, and whether it is said to be nobody's.
fn told(bed: &Bed) -> Vec<(String, bool)> {
    let told = bed.items().into_iter().filter_map(|item| match item.body {
        ItemBody::User {
            text, is_automatic, ..
        } => Some((text, is_automatic)),
        _ => None,
    });
    told.collect()
}

/// The next message goes in and its turn is over: its words.
fn goes_in(bed: &mut Bed, turn: &str) -> String {
    let begun = json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } });
    let asked = bed.answer("turn/start", begun);
    bed.turn_started(MAIN, turn);
    bed.whole(MAIN, turn, &person(&format!("item-of-{turn}-0000"), &asked));
    bed.turn_ended(MAIN, turn, "completed");
    let words = asked["input"][0]["text"].as_str();
    words.expect("its words").to_owned()
}

#[test]
fn what_the_app_says_for_another_conversation_is_nobodys_and_goes_alone() {
    let mut bed = Bed::open();
    bed.runs("split it off", TURN);
    let relayed = |bed: &mut Bed, key: &str, text: &str| {
        let action = json!({ "kind": "send", "text": text });
        let outcome = bed.act_again(&format!("{RELAYED_KEY}{key}"), action);
        assert!(outcome.is_ok(), "{outcome:?}");
    };
    // They all wait for the turn's end, where the person's own go as one.
    bed.send("one");
    bed.send("two");
    relayed(&mut bed, "r1", "the first is done");
    relayed(&mut bed, "r2", "the second is done");
    bed.send("three");
    bed.turn_ended(MAIN, TURN, "completed");
    let mut sent = Vec::new();
    for number in 2..=5 {
        sent.push(goes_in(&mut bed, &format!("turn-000000000000000{number}")));
    }
    let expected = [
        ("split it off", false),
        ("one\n\ntwo", false),
        ("the first is done", true),
        ("the second is done", true),
        ("three", false),
    ]
    .map(|(text, is_automatic)| (text.to_owned(), is_automatic));
    let words: Vec<&String> = expected[1..].iter().map(|(text, _)| text).collect();
    assert_eq!(sent.iter().collect::<Vec<_>>(), words);
    assert_eq!(told(&bed), expected);
    assert!(!bed.is_asked("turn/start"), "each went once");
}

#[test]
fn the_history_knows_whose_a_message_is() {
    let relayed = format!("{RELAYED_KEY}r1");
    let items = |id: &str, key: &str, text: &str| json!([said(id, key, text)]);
    let ended = Some(START_MS / 1000 - 30);
    let bed = Bed::resumed(
        "idle",
        json!([
            turn(
                "turn-0000000000000002",
                "completed",
                ended,
                items("item-of-the-second-000", &relayed, "it is done"),
            ),
            turn(
                TURN,
                "completed",
                ended,
                items("item-of-the-first-0000", "key-1", "split it off"),
            ),
        ]),
    );
    let expected = [
        ("split it off".to_owned(), false),
        ("it is done".to_owned(), true),
    ];
    assert_eq!(told(&bed), expected);
}
