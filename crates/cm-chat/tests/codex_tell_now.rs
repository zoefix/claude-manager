//! What the person wants the model told while it works: it goes in without stopping anything, and
//! what the turn does not take goes after it.

mod codex_bed;

use cm_chat_proto::QueuedStage;
use codex_bed::{Bed, MAIN, command, person};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn say(bed: &mut Bed, words: &str, when: &str) {
    let outcome = bed.act(json!({ "kind": "send", "text": words, "when": when }));
    assert!(outcome.is_ok(), "{outcome:?}");
}

/// What waits, and how far it has come.
fn waiting(bed: &Bed) -> Vec<(String, Option<QueuedStage>)> {
    let queue = bed.viewer().queue.into_iter();
    queue.map(|entry| (entry.text, entry.stage)).collect()
}

fn at(words: &str, stage: Option<QueuedStage>) -> (String, Option<QueuedStage>) {
    (words.to_owned(), stage)
}

/// The model works on the first message and runs a command.
fn working() -> Bed {
    let mut bed = Bed::open();
    bed.runs("first", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    bed
}

#[test]
fn a_message_for_now_goes_in_beside_what_waits() {
    let mut bed = working();
    say(&mut bed, "later", "queue");
    say(&mut bed, "now", "nextStep");
    let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
    assert_eq!(asked["expectedTurnId"], TURN);
    assert_eq!(asked["input"], json!([{ "type": "text", "text": "now" }]));
    let handed = Some(QueuedStage::Handed);
    assert_eq!(waiting(&bed), [at("now", handed), at("later", None)]);
    assert!(bed.has_nothing_to_send(), "nothing is stopped");
    bed.ends(MAIN, TURN, command("c1", "completed"));
    bed.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
    assert_eq!(waiting(&bed), [at("later", None)]);
    bed.turn_ended(MAIN, TURN, "completed");
    let asked = bed.answer("turn/start", started(NEXT));
    assert_eq!(asked["input"][0]["text"], "later");
    let seen = ["user first", "bash done", "user now", "end done"];
    assert_eq!(bed.kinds(), seen);
}

#[test]
fn with_nothing_running_it_is_a_message_like_any_other() {
    let mut bed = Bed::open();
    say(&mut bed, "hello", "nextStep");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "hello");
    assert!(bed.queue().is_empty());
}

#[test]
fn what_waits_can_be_told_now() {
    let mut bed = working();
    bed.has_skills(&["tidy"]);
    for words in ["one", "/compact", "/tidy it", "two"] {
        say(&mut bed, words, "queue");
    }
    bed.press(json!({ "kind": "tellNow" }));
    let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
    assert_eq!(asked["input"][0]["text"], "one\n\ntwo");
    let handed = Some(QueuedStage::Handed);
    let told = [at("one", handed), at("two", handed)];
    let own = [at("/compact", None), at("/tidy it", None)];
    assert_eq!(waiting(&bed), [told, own.clone()].concat());
    bed.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
    assert_eq!(waiting(&bed), own, "each begins a turn of its own");
    assert!(bed.has_nothing_to_send());
}

/// The model would get neither the skill nor its name.
#[test]
fn a_skill_that_came_while_its_message_waited_stays_in_the_words() {
    let mut bed = working();
    bed.has_skills(&[]);
    say(&mut bed, "one", "nextStep");
    say(&mut bed, "/tidy it", "nextStep");
    bed.note("skills/changed", json!({}));
    bed.has_skills(&["tidy"]);
    for words in ["one", "/tidy it"] {
        let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
        assert_eq!(asked["input"], json!([{ "type": "text", "text": words }]));
    }
}

/// The turn may be over, or take nothing just then: it goes once that is.
#[test]
fn what_the_turn_does_not_take_goes_after_it() {
    let mut bed = working();
    say(&mut bed, "one", "queue");
    say(&mut bed, "two", "queue");
    bed.press(json!({ "kind": "tellNow" }));
    bed.refuse("turn/steer", "no active turn to steer");
    let waits = Some(QueuedStage::Waiting);
    assert_eq!(waiting(&bed), [at("one", waits), at("two", waits)]);
    bed.wait(60_000);
    assert!(bed.has_nothing_to_send(), "asked once in a turn");
    bed.turn_ended(MAIN, TURN, "completed");
    let asked = bed.answer("turn/start", started(NEXT));
    assert_eq!(asked["input"][0]["text"], "one\n\ntwo");
}

/// Taken, and the turn ended before the model read it.
#[test]
fn what_nobody_read_goes_after_the_turn() {
    for ending in ["completed", "interrupted"] {
        let mut bed = working();
        say(&mut bed, "now", "nextStep");
        bed.answer("turn/steer", json!({ "turnId": TURN }));
        bed.turn_ended(MAIN, TURN, ending);
        let asked = bed.answer("turn/start", started(NEXT));
        assert_eq!(asked["input"][0]["text"], "now", "{ending}");
        bed.turn_started(MAIN, NEXT);
        bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
        assert!(bed.queue().is_empty());
    }
}

/// One that would not go is told now as well, once the person says so.
#[test]
fn what_waited_for_the_person_goes_too() {
    let mut bed = Bed::open();
    bed.send("one");
    bed.refuse("turn/start", "not now");
    assert_eq!(bed.queue(), [("one".to_owned(), true)]);
    bed.press(json!({ "kind": "tellNow" }));
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "one");
    assert!(bed.queue().is_empty());
}
