//! A card of the daemon's own in a conversation with Claude: Claude Code knows nothing of it, so
//! nothing of its own waits for the answer, and none of its turns' ends settles it.

mod support;

use cm_chat::conversation::{Fact, Input};
use cm_chat_proto::{
    CardState, ChatEventBody, ChatItem, ChatNeed, ConversationState, ItemBody, PermissionModeId,
};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::own::{self, OWN};
use support::typing::{entered, enters, filled};
use support::{Harness, NEXT_SESSION, at, event, permission, text, turn_end, turn_start};

fn puts_up(harness: &mut Harness) -> usize {
    harness.input(Input::OwnCard(own::asking()))
}

fn state_in(items: &[ChatItem], id: &str) -> Option<CardState> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Card(card) if item.id == id => Some(card.state.clone()),
        _ => None,
    })
}

fn card_state(harness: &Harness, id: &str) -> Option<CardState> {
    state_in(&harness.items(), id)
}

/// How it stands, what the person is needed for, and how it stands but for the daemon's card.
fn stands(
    harness: &Harness,
) -> (
    ConversationState,
    Option<ChatNeed>,
    Option<ConversationState>,
) {
    let status = harness.viewer().status.expect("a status");
    let beneath = harness.conversation.state_but_for_own_card();
    (status.state, status.need, beneath)
}

const ONE_QUESTION: Option<ChatNeed> = Some(ChatNeed::Questions { count: 1 });

#[test]
fn a_turns_end_takes_the_agents_cards_and_leaves_the_daemons() {
    for (reason, beneath) in [
        ("answer", ConversationState::Idle),
        ("aborted", ConversationState::Idle),
        ("error", ConversationState::Failed),
    ] {
        let mut harness = Harness::started();
        harness.line(turn_start("t1"));
        puts_up(&mut harness);
        let at_work = Some(ConversationState::Replying);
        assert_eq!(
            stands(&harness),
            (ConversationState::NeedsAnswer, ONE_QUESTION, at_work)
        );
        harness.line(permission("4"));
        assert_eq!(stands(&harness).0, ConversationState::NeedsApproval);
        assert_eq!(stands(&harness).2, None, "Claude waits for the person too");
        harness.line(turn_end("t1", reason));
        assert_ne!(card_state(&harness, "request-4"), Some(CardState::Pending));
        assert_eq!(card_state(&harness, OWN), Some(CardState::Pending));
        assert_eq!(
            stands(&harness),
            (ConversationState::NeedsAnswer, ONE_QUESTION, Some(beneath)),
            "{reason}"
        );
    }
}

#[test]
fn the_daemon_says_how_it_stands_and_says_it_once() {
    let mut harness = Harness::started();
    // Settled before it was ever put up: nobody saw it.
    assert_eq!(harness.input(Input::OwnCard(own::answered())), 0);
    puts_up(&mut harness);
    let idle = Some(ConversationState::Idle);
    assert_eq!(
        stands(&harness),
        (ConversationState::NeedsAnswer, ONE_QUESTION, idle)
    );
    let added = harness.items().pop().expect("its row");
    assert_eq!((added.id.as_str(), added.at), (OWN, at(harness.now)));
    assert_eq!(puts_up(&mut harness), 0, "it stands so already");
    harness.input(Input::OwnCard(own::answered()));
    assert_eq!(card_state(&harness, OWN), Some(own::answered().card.state));
    assert_eq!(stands(&harness), (ConversationState::Idle, None, None));
    assert_eq!(harness.input(Input::OwnCard(own::answered())), 0);
}

#[test]
fn what_is_being_said_goes_on_above_it() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t1"), text("t1", "0", "Half a ")]);
    puts_up(&mut harness);
    harness.line(text("t1", "0", "sentence."));
    harness.line(turn_end("t1", "answer"));
    assert_eq!(harness.kinds(), ["assistant", "card", "turnEnd"]);
    let ItemBody::Assistant { text, .. } = &harness.items()[0].body else {
        panic!("{:?}", harness.items());
    };
    assert_eq!(text, "Half a sentence.");
}

/// Messages go in, and so do the keys that would answer a card of the CLI's.
#[test]
fn nothing_of_claudes_waits_for_it() {
    let mut harness = Harness::started();
    puts_up(&mut harness);
    harness.requests.clear();
    harness.send("k1", "go on").expect("taken");
    filled(&mut harness, None);
    assert_eq!((entered(&harness).len(), enters(&harness)), (1, 1));

    let mut harness = Harness::started();
    puts_up(&mut harness);
    let mode = json!({ "kind": "setMode", "mode": PermissionModeId::AcceptEdits });
    harness.command("m1", mode).expect("nothing is asked there");
}

#[test]
fn a_clear_or_the_end_settles_it() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t1"), turn_end("t1", "answer")]);
    puts_up(&mut harness);
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t2", "session": NEXT_SESSION }),
    ));
    let (_, events) = harness.cleared.pop().expect("the one before it");
    let mut before = support::Viewer::default();
    for event in &events {
        before.apply(event);
    }
    let rows: Vec<ChatItem> = before.ordered().into_iter().cloned().collect();
    assert_eq!(state_in(&rows, OWN), Some(CardState::Cancelled));
    let last = events.last().map(|event| &event.body);
    assert!(
        matches!(last, Some(ChatEventBody::Cleared { .. })),
        "{last:?}"
    );
    assert_eq!(card_state(&harness, OWN), None);
    assert_eq!(stands(&harness).0, ConversationState::Replying);

    puts_up(&mut harness);
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert_eq!(card_state(&harness, OWN), Some(CardState::Cancelled));
    assert_eq!(harness.conversation.state_but_for_own_card(), None);
    assert_eq!(puts_up(&mut harness), 0, "an ended log says no more");
}

/// Until the CLI names the conversation that goes on, nobody sees it: what is asked meanwhile
/// shows then, also when it was cleared once more before.
#[test]
fn one_put_up_after_a_clear_shows_in_the_conversation_that_goes_on() {
    let clear =
        || event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }));
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t1"), turn_end("t1", "answer"), clear()]);
    assert_eq!(puts_up(&mut harness), 0, "the one before it is over");
    harness.line(clear());
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t2", "session": NEXT_SESSION }),
    ));
    assert_eq!(harness.cleared.len(), 1);
    assert_eq!(card_state(&harness, OWN), Some(CardState::Pending));
    let at_work = Some(ConversationState::Replying);
    assert_eq!(
        stands(&harness),
        (ConversationState::NeedsAnswer, ONE_QUESTION, at_work)
    );
}

/// Codes with their values, for whoever shows it in another language, once it is answered too.
#[test]
fn the_desktop_reads_its_words_by_code() {
    let mut harness = Harness::started();
    let before = harness.conversation.desktop_revision();
    puts_up(&mut harness);
    assert!(harness.conversation.desktop_revision() > before);
    for _ in 0..2 {
        let cards = harness.conversation.chat_desktop().cards;
        let [words] = &cards[..] else {
            panic!("{cards:?}");
        };
        assert_eq!(words.card, format!("{OWN}/words"));
        assert_eq!(words.input, Some(own::told()));
        harness.input(Input::OwnCard(own::answered()));
    }
}
