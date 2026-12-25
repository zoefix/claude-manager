//! The person's messages: how they reach the server, wait, and are never lost or sent twice.

mod codex_bed;

use cm_chat::codex::CodexInput;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ConversationState, ItemBody, PermissionModeId, notice};
use codex_bed::{Bed, MAIN, command, person, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn waiting(bed: &Bed) -> Vec<String> {
    bed.queue().into_iter().map(|(words, _)| words).collect()
}

#[test]
fn a_message_goes_with_its_key_and_the_settings_of_the_mode() {
    let mut bed = Bed::open();
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["threadId"], MAIN);
    assert_eq!(asked["input"], json!([{ "type": "text", "text": "hello" }]));
    assert_eq!(asked["approvalPolicy"], "on-request");
    assert_eq!(asked["sandboxPolicy"], json!({ "type": "readOnly" }));
    let key = asked["clientUserMessageId"]
        .as_str()
        .expect("a key")
        .to_owned();
    assert!(!key.is_empty());
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    bed.whole(MAIN, TURN, &words("msg_0000000000000001", "Hi"));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.kinds(), ["user hello", "says Hi", "end done"]);
    assert_eq!(bed.state(), ConversationState::Idle);
}

#[test]
fn what_is_said_meanwhile_waits_and_goes_in_its_order() {
    let mut bed = Bed::open();
    bed.runs("first", TURN);
    bed.send("second");
    bed.send("third");
    assert_eq!(waiting(&bed), ["second", "third"]);
    assert!(bed.has_nothing_to_send());
    bed.turn_ended(MAIN, TURN, "completed");
    let asked = bed.answer("turn/start", started(NEXT));
    assert!(asked["input"].to_string().contains("second"));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
    bed.turn_ended(MAIN, NEXT, "completed");
    let said = bed.kinds();
    let place = |words: &str| said.iter().position(|kind| kind.contains(words));
    assert!(place("first") < place("second"), "{said:?}");
}

#[test]
fn a_message_that_waits_can_be_taken_back() {
    let mut bed = Bed::open();
    bed.runs("first", TURN);
    bed.send("second");
    let entry = bed.viewer().queue[0].id.clone();
    let outcome = bed.act(json!({ "kind": "unqueue", "entry": entry }));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(bed.queue().is_empty());
    bed.turn_ended(MAIN, TURN, "completed");
    assert!(!bed.is_asked("turn/start"));
}

#[test]
fn a_message_goes_into_the_turn_that_runs_when_the_person_wants_that() {
    let mut bed = Bed::open_for(PersonMessages::NextStep);
    bed.runs("first", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    bed.send("second");
    let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
    assert_eq!(asked["expectedTurnId"], TURN);
    bed.ends(MAIN, TURN, command("c1", "completed"));
    bed.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(
        bed.kinds(),
        ["user first", "bash done", "user second", "end done"]
    );
    assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
}

/// The turn ended just before: the message is not lost with it.
#[test]
fn a_message_the_turn_took_no_more_starts_the_next() {
    let mut bed = Bed::open_for(PersonMessages::NextStep);
    bed.runs("first", TURN);
    bed.send("second");
    bed.refuse("turn/steer", "no active turn to steer");
    bed.turn_ended(MAIN, TURN, "completed");
    let (_, asked) = bed.asked("turn/start");
    assert!(asked["input"].to_string().contains("second"));
    assert!(!bed.is_asked("turn/start"));
}

/// The server puts a message into the turn that runs by then, whoever began it.
#[test]
fn a_message_that_went_as_somebody_elses_turn_began_is_part_of_that() {
    for is_read in [true, false] {
        let mut bed = Bed::open();
        bed.send("mine");
        bed.turn_started(MAIN, TURN);
        let theirs = json!({
            "type": "userMessage",
            "id": "item-0000000000000001",
            "clientId": "theirs",
            "content": [{ "type": "text", "text": "theirs" }],
        });
        bed.whole(MAIN, TURN, &theirs);
        let asked = bed.answer("turn/start", started(TURN));
        assert!(!bed.is_asked("turn/start"));
        if is_read {
            bed.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
        }
        bed.turn_ended(MAIN, TURN, "completed");
        if is_read {
            assert_eq!(bed.kinds(), ["user theirs", "user mine", "end done"]);
            assert!(!bed.is_asked("turn/start"));
        } else {
            // Nobody read it there: it begins a turn of its own.
            assert_eq!(bed.kinds(), ["user theirs", "end done"]);
            let (_, again) = bed.asked("turn/start");
            assert_eq!(again["input"], asked["input"]);
        }
        assert!(bed.queue().is_empty());
    }
}

/// A hook of the account's may turn a message away: its turn ends as if it went through.
#[test]
fn a_message_a_hook_turned_away_waits_for_the_person_and_says_why() {
    let mut bed = Bed::open();
    bed.send("hello");
    bed.answer("turn/start", started(TURN));
    bed.turn_started(MAIN, TURN);
    let run = json!({
        "id": "user-prompt-submit:0:/etc/codex/requirements.toml",
        "eventName": "userPromptSubmit",
        "status": "blocked",
        "entries": [{ "kind": "feedback", "text": "Not here, please." }],
    });
    bed.note(
        "hook/completed",
        json!({ "threadId": MAIN, "turnId": TURN, "run": run }),
    );
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.kinds(), ["notice submit_failed"]);
    assert_eq!(bed.queue(), [("hello".to_owned(), true)]);
    bed.wait(60_000);
    assert!(!bed.is_asked("turn/start"));
}

#[test]
fn a_mode_chosen_during_a_turn_holds_from_the_next_message_on() {
    let mut bed = Bed::open();
    bed.runs("first", TURN);
    let outcome = bed.act(json!({ "kind": "setMode", "mode": "acceptEdits" }));
    assert!(outcome.is_ok(), "{outcome:?}");
    let controls = bed.viewer().controls.expect("controls");
    assert_eq!(controls.mode, Some(PermissionModeId::Default));
    let switching = controls.switching.expect("a switch that waits");
    assert_eq!(switching.mode, Some(PermissionModeId::AcceptEdits));
    bed.turn_ended(MAIN, TURN, "completed");
    let controls = bed.viewer().controls.expect("controls");
    assert_eq!(controls.mode, Some(PermissionModeId::AcceptEdits));
    assert_eq!(controls.switching, None);
    bed.send("second");
    let (_, asked) = bed.asked("turn/start");
    let sandbox = json!({ "type": "workspaceWrite", "networkAccess": false });
    assert_eq!(asked["sandboxPolicy"], sandbox);
}

/// Another client of the server's talks in the same conversation.
#[test]
fn a_turn_somebody_else_began_shows_keeps_messages_waiting_and_can_be_stopped() {
    let mut bed = Bed::open();
    bed.turn_started(MAIN, TURN);
    let said = json!({
        "type": "userMessage",
        "id": "item-0000000000000001",
        "clientId": null,
        "content": [{ "type": "text", "text": "from the terminal" }],
    });
    bed.whole(MAIN, TURN, &said);
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.send("mine");
    assert_eq!(waiting(&bed), ["mine"]);
    bed.stop();
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked["turnId"], TURN);
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(bed.kinds()[0], "user from the terminal");
}

/// The server says that a thread is idle just before how its turn ended, or never says that.
#[test]
fn a_turn_is_over_when_the_thread_is_idle_even_if_its_end_is_never_told() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let idle = json!({ "threadId": MAIN, "status": { "type": "idle" } });
    bed.note("thread/status/changed", idle);
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.wait(2_100);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert_eq!(bed.kinds(), ["user go", "end done"]);
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.kinds(), ["user go", "end done"]);
}

#[test]
fn the_daemon_learns_whether_a_message_was_taken() {
    let mut bed = Bed::open();
    bed.send("hello");
    let now = codex_bed::at(bed.now);
    let (_, asked) = bed.asked("turn/start");
    let key = asked["clientUserMessageId"].as_str().expect("a key");
    assert!(bed.conversation.has_taken(now, key));
    assert!(!bed.conversation.has_taken(now, "never-sent"));
}

fn stored(image: &str) -> Value {
    json!({ "type": "image_stored", "id": image, "path": format!("/images/{image}.png") })
}

/// The server says nothing of an image it cannot read. So it is looked at before it goes, and the
/// person is told which one did not, and why; what they wrote waits with its images.
#[test]
fn an_image_that_does_not_go_is_named_and_its_message_waits() {
    for (said, told) in [
        (json!("media"), "format"),
        (json!("content"), "format"),
        (json!("size"), "size"),
        (json!("folder"), "storage"),
        (json!("disk"), "storage"),
        (json!("busy"), "storage"),
        (json!("data"), "storage"),
        (Value::Null, "storage"),
    ] {
        let mut bed = Bed::open();
        bed.send_with_images("look", &["a1", "a2", "a3"]);
        bed.hear(stored("a1"));
        bed.hear(json!({ "type": "image_failed", "id": "a2", "reason": said }));
        bed.hear(stored("a3"));
        assert!(bed.has_nothing_to_send(), "not without one of them");
        assert_eq!(bed.queue(), [("look".to_owned(), true)]);
        assert_eq!(bed.viewer().queue[0].images.len(), 3);
        let items = bed.items();
        let ItemBody::Notice { code, params } = &items[0].body else {
            panic!("not a notice: {items:?}");
        };
        assert_eq!((items.len(), code.as_str()), (1, notice::IMAGE_FAILED));
        let expected = json!({ "image": "2", "images": "3", "reason": told });
        assert_eq!(json!(params), expected);

        // Sent again, it asks for the one that is not there.
        bed.wanted_images();
        let outcome = bed.act(json!({ "kind": "retry" }));
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(bed.wanted_images(), ["a2"]);
        bed.hear(stored("a2"));
        let (_, asked) = bed.asked("turn/start");
        let image = |id: &str| json!({ "type": "localImage", "path": format!("/images/{id}.png") });
        let mut whole = ["a1", "a2", "a3"].map(image).to_vec();
        whole.push(json!({ "type": "text", "text": "look" }));
        assert_eq!(asked["input"], Value::Array(whole));
        assert!(bed.queue().is_empty());
    }
}

/// Nor is anybody told twice of a message two of whose images failed, or of one that has gone.
#[test]
fn an_image_no_message_waits_for_fails_unsaid() {
    let mut bed = Bed::open();
    let failed = |image: &str| json!({ "type": "image_failed", "id": image, "reason": "disk" });
    bed.hear(failed("a0"));
    bed.send_with_images("look", &["a1", "a2"]);
    bed.hear(failed("a1"));
    bed.hear(failed("a2"));
    assert_eq!(bed.kinds(), ["notice image_failed"]);
    bed.wanted_images();
    bed.act(json!({ "kind": "retry" })).expect("it goes again");
    assert_eq!(bed.store_images(), 2);
    assert!(bed.is_asked("turn/start"));
    bed.hear(failed("a1"));
    assert_eq!(bed.kinds(), ["notice image_failed"]);
    assert!(bed.queue().is_empty());
}

/// What the runner asks over the same connection is answered to it alone.
#[test]
fn an_answer_to_nothing_asked_here_is_dropped() {
    let mut bed = Bed::open();
    bed.hear(json!({ "id": "runner-1", "result": { "data": [] } }));
    bed.hear(json!({ "id": 12, "error": { "code": -32600, "message": "no" } }));
    assert!(bed.has_nothing_to_send());
    assert_eq!(bed.kinds(), Vec::<String>::new());
    // A line the relay gives again after a hiccup counts once.
    let again = CodexInput::Line {
        line: 1,
        value: json!({ "type": "closed" }),
    };
    bed.input(again);
    bed.send("hello");
    assert!(bed.is_asked("turn/start"));
}
