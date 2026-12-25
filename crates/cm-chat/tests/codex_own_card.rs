//! A card of the daemon's own in a conversation with Codex: the official server knows nothing of
//! it, so nothing of its own waits for the answer, and none of its turns' ends settles it.

mod codex_bed;
#[path = "support/own.rs"]
mod own;

use cm_chat::codex::{CodexFact, CodexInput};
use cm_chat_proto::{CardState, ChatNeed, ConversationState, ItemBody};
use codex_bed::past::{said, turn};
use codex_bed::{Bed, MAIN, START_MS, asks_to_run, at, command, words};
use own::OWN;
use pretty_assertions::assert_eq;
use serde_json::json;

const TURN: &str = "turn-0000000000000001";

fn puts_up(bed: &mut Bed) {
    bed.input(CodexInput::OwnCard(own::asking()));
}

fn own_state(bed: &Bed) -> Option<CardState> {
    let mut cards = bed.cards().into_iter();
    cards.find(|(id, _)| id == OWN).map(|(_, card)| card.state)
}

/// How it stands, what the person is needed for, and how it stands but for the daemon's card.
fn stands(
    bed: &Bed,
) -> (
    ConversationState,
    Option<ChatNeed>,
    Option<ConversationState>,
) {
    let status = bed.viewer().status.expect("a status");
    let beneath = bed.conversation.state_but_for_own_card();
    (status.state, status.need, beneath)
}

const ONE_QUESTION: Option<ChatNeed> = Some(ChatNeed::Questions { count: 1 });

#[test]
fn a_turns_end_takes_the_agents_cards_and_leaves_the_daemons() {
    for (status, beneath) in [
        ("completed", ConversationState::Idle),
        ("interrupted", ConversationState::Idle),
        ("failed", ConversationState::Failed),
    ] {
        let mut bed = Bed::open();
        bed.runs("go", TURN);
        puts_up(&mut bed);
        let at_work = Some(ConversationState::Replying);
        assert_eq!(
            stands(&bed),
            (ConversationState::NeedsAnswer, ONE_QUESTION, at_work)
        );
        bed.begins(MAIN, TURN, command("c1", "inProgress"));
        bed.hear(asks_to_run(3, MAIN, TURN, "c1"));
        assert_eq!(bed.state(), ConversationState::NeedsApproval);
        assert_eq!(stands(&bed).2, None, "Codex waits for the person too");
        bed.turn_ended(MAIN, TURN, status);
        assert_eq!(
            bed.card_states(),
            [CardState::Pending, CardState::Cancelled]
        );
        assert_eq!(own_state(&bed), Some(CardState::Pending));
        assert_eq!(
            stands(&bed),
            (ConversationState::NeedsAnswer, ONE_QUESTION, Some(beneath)),
            "{status}"
        );
    }
}

#[test]
fn the_daemon_says_how_it_stands_and_says_it_once() {
    let mut bed = Bed::open();
    // Settled before it was ever put up: nobody saw it.
    bed.input(CodexInput::OwnCard(own::answered()));
    assert!(bed.cards().is_empty());
    puts_up(&mut bed);
    let idle = Some(ConversationState::Idle);
    assert_eq!(
        stands(&bed),
        (ConversationState::NeedsAnswer, ONE_QUESTION, idle)
    );
    let added = bed.items().pop().expect("its row");
    assert_eq!((added.id.as_str(), added.at), (OWN, at(bed.now)));
    let told = bed.viewer().next;
    puts_up(&mut bed);
    assert_eq!(bed.viewer().next, told, "it stands so already");
    bed.input(CodexInput::OwnCard(own::answered()));
    assert_eq!(own_state(&bed), Some(own::answered().card.state));
    assert_eq!(stands(&bed), (ConversationState::Idle, None, None));
    assert!(bed.has_nothing_to_send(), "the server hears nothing of it");
}

#[test]
fn what_is_being_said_goes_on_above_it() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let id = "msg_0000000000000001";
    bed.begins(MAIN, TURN, words(id, ""));
    let delta =
        |text: &str| json!({ "threadId": MAIN, "turnId": TURN, "itemId": id, "delta": text });
    bed.note("item/agentMessage/delta", delta("Half a "));
    puts_up(&mut bed);
    bed.note("item/agentMessage/delta", delta("sentence."));
    bed.ends(MAIN, TURN, words(id, "Half a sentence."));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(
        bed.kinds(),
        ["user go", "says Half a sentence.", "card waits", "end done"]
    );
}

#[test]
fn nothing_of_codexs_waits_for_it() {
    let mut bed = Bed::open();
    puts_up(&mut bed);
    bed.send("go on");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "go on");
}

/// Over a new connection the server says what it waits for itself; this card it never knew.
#[test]
fn a_new_connection_leaves_it_and_the_end_settles_it() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.turn_ended(MAIN, TURN, "completed");
    puts_up(&mut bed);
    let first = turn(
        TURN,
        "completed",
        Some(START_MS / 1000),
        json!([said("item-of-the-first-0000", "key-1", "go")]),
    );
    bed.come_back("idle", json!([first]));
    bed.wait(10_000);
    assert_eq!(own_state(&bed), Some(CardState::Pending));
    let rows = bed.items().into_iter();
    let own_rows = rows.filter(|item| matches!(item.body, ItemBody::Card(_)));
    assert_eq!(own_rows.count(), 1);

    bed.fact(CodexFact::AccountStopping);
    assert_eq!(own_state(&bed), Some(CardState::Cancelled));
    assert_eq!(bed.conversation.state_but_for_own_card(), None);
    let told = bed.viewer().next;
    puts_up(&mut bed);
    assert_eq!(bed.viewer().next, told, "an ended log says no more");
}

/// Codes with their values, for whoever shows it in another language, once it is answered too.
#[test]
fn the_desktop_reads_its_words_by_code() {
    let mut bed = Bed::open();
    puts_up(&mut bed);
    for _ in 0..2 {
        let cards = bed.conversation.chat_desktop().cards;
        let [words] = &cards[..] else {
            panic!("{cards:?}");
        };
        assert_eq!(words.card, format!("{OWN}/words"));
        assert_eq!(words.input, Some(own::told()));
        bed.input(CodexInput::OwnCard(own::answered()));
    }
}
