//! One engine after another, as the daemon makes them once the relay broke or a conversation is
//! continued: what was said goes on its way and is said once, and what ended meanwhile is told.

mod codex_bed;

use cm_chat::codex::{CodexFact, CodexRefusal, CodexStart};
use cm_chat::conversation::{PersonMessages, SendState, WithdrawnKey};
use cm_chat_proto::ConversationState;
use codex_bed::past::{over, said, turn};
use codex_bed::{Bed, GONE, MAIN, START_MS, SUB, at, config, opened, page, person, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const BEFORE: &str = "turn-0000000000000000";
const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";
/// In seconds, as the history has the end of a turn.
const NOW: i64 = START_MS / 1000;

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn key_of(asked: &Value) -> &str {
    asked["clientUserMessageId"].as_str().expect("a key")
}

fn resume() -> CodexStart {
    CodexStart::Resume {
        thread: MAIN.to_owned(),
    }
}

/// A conversation in which something was said and answered, and seen; it is idle.
fn after_a_turn(person: PersonMessages) -> Bed {
    let mut bed = Bed::open_for(person);
    bed.runs("before", BEFORE);
    bed.turn_ended(MAIN, BEFORE, "completed");
    bed.see();
    bed
}

/// That turn as the history has it.
fn before() -> Value {
    let items = json!([said("item-0000000000000000", "key-1", "before")]);
    turn(BEFORE, "completed", Some(NOW - 50), items)
}

/// The turn that runs next, in the history: a person's `go`, sent second.
fn go(status: &str, ended_at: Option<i64>) -> Value {
    let items = json!([
        said("item-0000000000000001", "key-2", "go"),
        over(words("msg_0000000000000001", "All of it.")),
    ]);
    turn(TURN, status, ended_at, items)
}

#[test]
fn a_message_the_history_has_does_not_go_again() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.send("go");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(key_of(&asked), "key-2");
    let mut next = bed.next_engine();
    next.come_back("idle", json!([go("completed", Some(NOW)), before()]));
    next.wait(60_000);
    assert!(!next.is_asked("turn/start") && next.queue().is_empty());
    assert!(next.conversation.waiting().is_empty());
    assert_eq!(next.state(), ConversationState::Idle);
    // Nobody heard its turn begin, let alone end.
    let told = [
        "user before",
        "end done",
        "user go",
        "says All of it.",
        "new end done",
    ];
    assert_eq!(next.told(), told);
    assert!(next.conversation.has_unseen_end());
}

#[test]
fn a_message_nobody_hears_of_goes_once_more() {
    for is_answered in [true, false] {
        let mut bed = after_a_turn(PersonMessages::AfterTurn);
        bed.send("go");
        let (id, asked) = bed.asked("turn/start");
        if is_answered {
            bed.hear(json!({ "id": id, "result": started(TURN) }));
        }
        let mut next = bed.next_engine();
        next.come_back("idle", json!([before()]));
        assert_eq!(next.queue(), [("go".to_owned(), false)]);
        assert_eq!(next.state(), ConversationState::Replying);
        next.wait(9_999);
        assert!(!next.is_asked("turn/start"));
        next.wait(1);
        let again = next.answer("turn/start", started(NEXT));
        assert_eq!(key_of(&again), key_of(&asked));
        next.turn_started(MAIN, NEXT);
        next.whole(MAIN, NEXT, &person("item-0000000000000002", &again));
        next.turn_ended(MAIN, NEXT, "completed");
        next.wait(60_000);
        assert!(!next.is_asked("turn/start") && next.queue().is_empty());
        let kinds = ["user before", "end done", "user go", "end done"];
        assert_eq!(next.kinds(), kinds);
    }
}

/// The history has the turn, and not yet what began it.
#[test]
fn the_message_that_began_the_turn_that_runs_does_not_go_again() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.send("go");
    let (_, asked) = bed.asked("turn/start");
    let mut next = bed.next_engine();
    let running = turn(TURN, "inProgress", None, json!([]));
    next.come_back("active", json!([running, before()]));
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));
    next.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    assert!(next.queue().is_empty());
    next.turn_ended(MAIN, TURN, "completed");
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));
    let kinds = ["user before", "end done", "user go", "end done"];
    assert_eq!(next.kinds(), kinds);
}

/// As the server tells it, a turn it died on runs again as long as the next one does.
#[test]
fn a_turn_the_server_died_on_is_over_though_a_later_one_runs() {
    let died = |status: &str| {
        let items = json!([said("item-0000000000000000", "key-1", "before")]);
        turn(BEFORE, status, None, items)
    };
    let mut bed = Bed::resumed(
        "active",
        json!([go("inProgress", None), died("inProgress")]),
    );
    assert_eq!(bed.conversation.running_turn(), Some(TURN));
    bed.turn_ended(MAIN, TURN, "completed");
    let kinds = [
        "user before",
        "notice turn_interrupted",
        "end stopped",
        "user go",
        "says All of it.",
        "end done",
    ];
    assert_eq!(bed.kinds(), kinds);
    bed.come_back(
        "idle",
        json!([go("completed", Some(NOW)), died("interrupted")]),
    );
    assert_eq!(bed.kinds(), kinds);
    assert_eq!(bed.state(), ConversationState::Idle);
}

#[test]
fn a_message_put_into_the_turn_that_runs_waits_for_the_end_of_that() {
    for is_read in [true, false] {
        let mut bed = after_a_turn(PersonMessages::NextStep);
        bed.runs("go", TURN);
        bed.send("more");
        let (_, asked) = bed.asked("turn/steer");
        let mut next = bed.next_engine();
        next.come_back("active", json!([go("inProgress", None), before()]));
        next.wait(60_000);
        assert!(!next.is_asked("turn/steer") && !next.is_asked("turn/start"));
        assert_eq!(next.queue(), [("more".to_owned(), false)]);
        if is_read {
            next.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
            assert!(next.queue().is_empty());
        }
        next.turn_ended(MAIN, TURN, "completed");
        assert_eq!(next.is_asked("turn/start"), !is_read);
        if !is_read {
            let (_, again) = next.asked("turn/start");
            assert_eq!(key_of(&again), key_of(&asked));
        }
        next.wait(60_000);
        assert!(!next.is_asked("turn/start") && !next.is_asked("turn/steer"));
    }
}

#[test]
fn a_message_to_be_read_at_once_still_is() {
    let mut bed = after_a_turn(PersonMessages::AtOnce);
    bed.runs("go", TURN);
    bed.send("wait");
    let (_, asked) = bed.asked("turn/steer");
    let mut next = bed.next_engine();
    next.come_back("active", json!([go("inProgress", None), before()]));
    next.wait(11_999);
    assert!(!next.is_asked("turn/interrupt"));
    next.wait(1);
    next.answer("turn/interrupt", json!({}));
    next.turn_ended(MAIN, TURN, "interrupted");
    let (_, again) = next.asked("turn/start");
    assert_eq!(key_of(&again), key_of(&asked));
}

#[test]
fn messages_that_went_as_one_are_one_still() {
    for is_there in [true, false] {
        let mut bed = after_a_turn(PersonMessages::AfterTurn);
        bed.runs("go", TURN);
        bed.send("one");
        bed.send("two");
        bed.turn_ended(MAIN, TURN, "completed");
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked["input"][0]["text"], "one\n\ntwo");
        let mut next = bed.next_engine();
        let mut turns = vec![go("completed", Some(NOW - 20)), before()];
        if is_there {
            let both = said("item-0000000000000002", key_of(&asked), "one\n\ntwo");
            turns.insert(0, turn(NEXT, "completed", Some(NOW), json!([both])));
        }
        next.come_back("idle", json!(turns));
        assert_eq!(next.queue().is_empty(), is_there);
        next.wait(60_000);
        if !is_there {
            let (_, again) = next.asked("turn/start");
            assert_eq!(key_of(&again), key_of(&asked));
            assert_eq!(again["input"], asked["input"]);
        }
        assert!(!next.is_asked("turn/start"));
    }
}

#[test]
fn what_waits_goes_in_its_order_under_its_own_keys() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    bed.send("one");
    bed.send_with_image("two", "a1");
    let kept = bed.conversation.waiting();
    let told = kept.iter().map(|kept| {
        let message = &kept.message;
        let words = (message.key.as_str(), message.text.as_str());
        (words, message.images.len(), kept.is_handed)
    });
    let told: Vec<_> = told.collect();
    let expected = [(("key-3", "one"), 0, false), (("key-4", "two"), 1, false)];
    assert_eq!(told, expected);

    let mut next = bed.next_engine();
    assert_eq!(next.conversation.waiting(), kept);
    next.come_back("idle", json!([go("completed", Some(NOW)), before()]));
    let asked = next.answer("turn/start", started(NEXT));
    assert_eq!(key_of(&asked), "key-3");
    assert_eq!(asked["input"], json!([{ "type": "text", "text": "one" }]));
    next.turn_started(MAIN, NEXT);
    next.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
    next.turn_ended(MAIN, NEXT, "completed");
    assert!(!next.is_asked("turn/start"), "before its image is there");
    assert_eq!(next.store_images(), 1);
    let (_, asked) = next.asked("turn/start");
    assert_eq!(key_of(&asked), "key-4");
    let input = json!([
        { "type": "localImage", "path": "/images/a1.png" },
        { "type": "text", "text": "two" },
    ]);
    assert_eq!(asked["input"], input);
}

/// Kept as one that waits, though the server had it: what was kept was an older state.
#[test]
fn what_waits_and_is_in_the_history_waits_no_more() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    bed.send("one");
    bed.send("two");
    let mut next = bed.next_engine();
    let one = json!([said("item-0000000000000002", "key-3", "one")]);
    let ended = turn(NEXT, "completed", Some(NOW), one);
    let turns = json!([ended, go("completed", Some(NOW - 20)), before()]);
    next.come_back("idle", turns);
    let (_, asked) = next.asked("turn/start");
    assert_eq!(key_of(&asked), "key-4");
    assert_eq!(asked["input"][0]["text"], "two");
}

#[test]
fn what_a_used_up_limit_keeps_does_not_go_by_itself() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    bed.send("later");
    let error = json!({ "message": "Used up.", "codexErrorInfo": "usageLimitExceeded" });
    let failed = json!({ "id": TURN, "status": "failed", "items": [], "error": error });
    let params = json!({ "threadId": MAIN, "turn": failed });
    bed.note("turn/completed", params);
    let kept = [("later".to_owned(), true)];
    assert_eq!(bed.queue(), kept);
    assert!(bed.conversation.usage_limit().is_some());

    let mut next = bed.next_engine();
    next.come_back("idle", json!([go("failed", Some(NOW)), before()]));
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));
    assert_eq!(next.queue(), kept);
    let limit = bed.conversation.usage_limit();
    assert_eq!(next.conversation.usage_limit(), limit);
    // The person says so.
    let outcome = next.act(json!({ "kind": "retry" }));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(next.asked("turn/start").1["input"][0]["text"], "later");
}

#[test]
fn what_became_of_each_message_is_known() {
    use SendState::{Taken, Unknown, Waiting, Withdrawn};
    let states = |bed: &mut Bed| {
        let now = at(bed.now);
        let keys = ["key-2", "key-3", "key-4", "nobodys"];
        keys.map(|key| bed.conversation.send_state(now, key))
    };
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    bed.send("stays");
    bed.send("taken back");
    let entry = bed.viewer().queue[1].id.clone();
    let outcome = bed.act(json!({ "kind": "unqueue", "entry": entry }));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(states(&mut bed), [Taken, Waiting, Withdrawn, Unknown]);

    let mut next = bed.next_engine();
    assert_eq!(states(&mut next), [Unknown, Waiting, Unknown, Unknown]);
    next.come_back("active", json!([go("inProgress", None), before()]));
    assert_eq!(states(&mut next), [Taken, Waiting, Unknown, Unknown]);
}

#[test]
fn a_message_taken_back_stays_so_for_an_hour() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    bed.send("taken back");
    let saved = bed.conversation.waiting();
    let entry = bed.viewer().queue[0].id.clone();
    let outcome = bed.act(json!({ "kind": "unqueue", "entry": entry }));
    assert!(outcome.is_ok(), "{outcome:?}");
    let now = at(bed.now);
    let kept = bed.conversation.withdrawn(now);
    let keys: Vec<&str> = kept.iter().map(|one| one.key.as_str()).collect();
    assert_eq!(keys, ["key-3"]);

    let mut next = bed.next_engine();
    let unsound = WithdrawnKey {
        key: String::new(),
        at: now,
    };
    let given = kept.iter().cloned().chain([unsound]).collect();
    next.conversation.take_up_withdrawn(now, given);
    assert_eq!(next.conversation.withdrawn(now), kept);
    let state = next.conversation.send_state(now, "key-3");
    assert_eq!(state, SendState::Withdrawn);
    // The page that sent it never heard so, and sends it once more.
    let again = json!({ "kind": "send", "text": "taken back" });
    assert!(next.act_again("key-3", again).is_ok());
    assert!(next.queue().is_empty());
    // Nor does what was saved before it was taken back.
    next.conversation.restore(now, saved, None, None, false);
    assert!(next.queue().is_empty());
    next.come_back("idle", json!([go("completed", Some(NOW)), before()]));
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));

    let an_hour_on = at(bed.now + 3_600_000);
    assert!(next.conversation.withdrawn(an_hour_on).is_empty());
    assert!(bed.conversation.withdrawn(an_hour_on).is_empty());
}

#[test]
fn what_codex_has_not_read_is_told_oldest_first() {
    let untaken = |bed: &Bed| -> Vec<String> {
        let messages = bed.conversation.untaken().into_iter();
        messages.map(|message| message.text).collect()
    };
    let mut bed = after_a_turn(PersonMessages::NextStep);
    bed.runs("go", TURN);
    assert_eq!(untaken(&bed), Vec::<String>::new());
    // One the turn took, one on its way, and one behind that.
    bed.send("one");
    let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
    bed.send("two");
    bed.asked("turn/steer");
    bed.send("three");
    assert_eq!(untaken(&bed), ["one", "two", "three"]);
    let given: Vec<bool> = bed
        .conversation
        .waiting()
        .iter()
        .map(|kept| kept.is_handed)
        .collect();
    assert_eq!(given, [true, true, false]);
    assert_eq!(untaken(&bed.next_engine()), ["one", "two", "three"]);
    bed.whole(MAIN, TURN, &person("item-0000000000000002", &asked));
    assert_eq!(untaken(&bed), ["two", "three"]);
}

#[test]
fn an_engine_that_has_ended_still_says_what_is_left() {
    let left = |bed: &Bed| {
        let conversation = &bed.conversation;
        let turn = conversation.running_turn().map(str::to_owned);
        (conversation.waiting(), turn, conversation.has_run())
    };
    let mut bed = after_a_turn(PersonMessages::NextStep);
    bed.runs("go", TURN);
    bed.send("one");
    bed.asked("turn/steer");
    bed.send("two");
    let before = left(&bed);
    assert_eq!((before.0.len(), before.1.as_deref()), (2, Some(TURN)));
    // The one after this one, too, while it has not read the history.
    assert_eq!(left(&bed.next_engine()), before);
    bed.fact(CodexFact::RelayExited);
    assert!(bed.conversation.is_ended());
    assert_eq!(left(&bed), before);
}

#[test]
fn a_turn_that_went_to_its_end_meanwhile_ends_now() {
    let broke = json!({ "message": "It broke.", "codexErrorInfo": "other" });
    let cases = [
        ("completed", Value::Null, &["new end done"][..]),
        ("failed", broke, &["new notice turn_error", "new end error"]),
    ];
    for (status, error, end) in cases {
        let mut bed = after_a_turn(PersonMessages::AfterTurn);
        bed.runs("go", TURN);
        assert_eq!(bed.conversation.running_turn(), Some(TURN));
        let mut next = bed.next_engine();
        assert!(!next.conversation.has_unseen_end());
        let mut ended = go(status, Some(NOW));
        ended["error"] = error;
        next.come_back("idle", json!([ended, before()]));
        // The whole of it stands there by the time it ends, and what is older is no news.
        let mut told = vec!["user before", "end done", "user go", "says All of it."];
        told.extend(end);
        assert_eq!(next.told(), told);
        assert!(next.conversation.has_unseen_end());
        assert_eq!(next.conversation.running_turn(), None);
        assert_ne!(next.state(), ConversationState::Replying);
    }
}

/// The service was ended under it, or nobody had it running.
#[test]
fn a_turn_that_was_interrupted_or_never_followed_is_only_history() {
    for is_followed in [true, false] {
        let mut bed = after_a_turn(PersonMessages::AfterTurn);
        bed.runs("go", TURN);
        let (mut next, status) = if is_followed {
            (bed.next_engine(), "interrupted")
        } else {
            let config = config(resume(), PersonMessages::AfterTurn);
            (Bed::with(config), "completed")
        };
        next.come_back("idle", json!([go(status, Some(NOW - 20)), before()]));
        let told = next.told();
        assert!(!told.iter().any(|one| one.starts_with("new")), "{told:?}");
        assert!(told.contains(&"says All of it.".to_owned()), "{told:?}");
        assert!(!next.conversation.has_unseen_end());
        assert_eq!(next.conversation.running_turn(), None);
        assert_eq!(next.state(), ConversationState::Idle);
    }
}

/// Nobody pressed stop: the conversation says that its turn did not get through.
#[test]
fn a_turn_the_service_went_down_with_was_cut_off() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    let mut next = bed.next_engine();
    let dead = json!([go("interrupted", None), before()]);
    next.come_back("idle", dead.clone());
    next.wait(200);
    next.answer("thread/turns/list", page(dead));
    let kinds = next.kinds();
    let last = &kinds[kinds.len() - 3..];
    assert_eq!(
        last,
        ["says All of it.", "notice turn_interrupted", "end stopped"]
    );
    assert!(!next.conversation.has_unseen_end());
    assert_eq!(next.conversation.running_turn(), None);
    assert_eq!(next.state(), ConversationState::Idle);
}

/// The server kept nothing of it.
#[test]
fn a_turn_the_history_lost_was_cut_off_unless_somebody_stopped_it() {
    for (is_stopped, notice) in [
        (false, "notice turn_interrupted"),
        (true, "notice turn_stopped"),
    ] {
        let mut bed = after_a_turn(PersonMessages::AfterTurn);
        bed.runs("go", TURN);
        if is_stopped {
            bed.stop();
        }
        bed.come_back("idle", json!([before()]));
        let kinds = bed.kinds();
        let last = &kinds[kinds.len() - 3..];
        assert_eq!(last, ["user go", notice, "end stopped"]);
        assert_eq!(bed.state(), ConversationState::Idle);
    }
}

#[test]
fn a_turn_that_runs_on_ends_when_it_does() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    let mut next = bed.next_engine();
    next.come_back("active", json!([go("inProgress", None), before()]));
    assert_eq!(next.state(), ConversationState::Replying);
    assert_eq!(next.conversation.running_turn(), Some(TURN));
    assert!(!next.told().contains(&"new end done".to_owned()));
    next.turn_ended(MAIN, TURN, "completed");
    assert_eq!(next.told().last().expect("an end"), "new end done");
    assert_eq!(next.conversation.running_turn(), None);
}

/// A new conversation whose first message went to the server, and nothing more was heard.
fn first_message_given(is_answered: bool) -> (Bed, Value) {
    let mut bed = Bed::open();
    bed.send("go");
    let (id, asked) = bed.asked("turn/start");
    if is_answered {
        bed.hear(json!({ "id": id, "result": started(TURN) }));
    }
    assert!(!bed.conversation.has_run());
    (bed, asked)
}

#[test]
fn the_first_message_of_a_conversation_is_not_said_in_another_one_too() {
    for is_answered in [true, false] {
        let (bed, asked) = first_message_given(is_answered);
        let mut next = bed.next_engine();
        next.come_back("idle", json!([]));
        assert!(!next.is_asked("thread/start"));
        next.wait(6_000);
        next.turn_started(MAIN, TURN);
        assert!(next.conversation.has_run());
        next.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
        next.turn_ended(MAIN, TURN, "completed");
        next.wait(60_000);
        assert!(!next.is_asked("turn/start") && !next.is_asked("thread/start"));
        assert_eq!(next.kinds(), ["user go", "end done"]);
        assert!(next.queue().is_empty());
    }
}

/// For a moment the server has nothing of a conversation whose first turn is about to begin.
#[test]
fn a_first_message_that_may_be_about_to_begin_its_turn_is_waited_for() {
    let (bed, _) = first_message_given(false);
    let mut next = bed.next_engine();
    next.connect();
    for _ in 0..3 {
        next.refuse("thread/resume", GONE);
        next.wait(1_000);
    }
    let first = json!([said("item-0000000000000001", "key-1", "go")]);
    let running = json!([turn(TURN, "inProgress", None, first)]);
    next.answer("thread/resume", opened(MAIN, "active", Some(running)));
    assert_eq!(next.state(), ConversationState::Replying);
    next.turn_ended(MAIN, TURN, "completed");
    next.wait(60_000);
    assert!(!next.is_asked("turn/start") && !next.is_asked("thread/start"));
    assert_eq!(next.kinds(), ["user go", "end done"]);
    assert_eq!(next.state(), ConversationState::Idle);
}

/// What is said meanwhile goes after it, whatever became of it.
#[test]
fn what_is_said_while_the_first_message_is_waited_for_goes_after_it() {
    let (bed, _) = first_message_given(false);
    let mut next = bed.next_engine();
    next.connect();
    next.refuse("thread/resume", GONE);
    next.send("and then");
    next.wait(1_000);
    let first = json!([said("item-0000000000000001", "key-1", "go")]);
    let running = json!([turn(TURN, "inProgress", None, first)]);
    next.answer("thread/resume", opened(MAIN, "active", Some(running)));
    assert!(!next.is_asked("turn/start"));
    next.turn_ended(MAIN, TURN, "completed");
    let (_, asked) = next.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "and then");
    assert!(!next.is_asked("thread/start"));

    // The server never had it.
    let mut next = bed.next_engine();
    next.connect();
    next.send("and then");
    next.is_forgotten();
    next.answer("thread/start", opened(SUB, "idle", None));
    let (_, asked) = next.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "go\n\nand then");
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));
}

/// The relay breaks again before that is known: the engine after counts from the beginning.
#[test]
fn a_first_message_is_waited_for_by_one_engine_after_another() {
    for is_there in [true, false] {
        let (bed, asked) = first_message_given(false);
        let mut next = bed.next_engine();
        next.connect();
        for _ in 0..4 {
            next.refuse("thread/resume", GONE);
            next.wait(1_000);
        }
        let mut last = next.next_engine();
        last.connect();
        if is_there {
            last.refuse("thread/resume", GONE);
            last.wait(1_000);
            let first = json!([person("item-0000000000000001", &asked)]);
            let over = json!([turn(TURN, "completed", Some(NOW), first)]);
            last.answer("thread/resume", opened(MAIN, "idle", Some(over)));
            last.wait(60_000);
            assert!(!last.is_asked("turn/start") && !last.is_asked("thread/start"));
            assert_eq!(last.kinds(), ["user go", "end done"]);
            assert!(last.queue().is_empty());
        } else {
            last.is_forgotten();
            last.answer("thread/start", opened(SUB, "idle", None));
            let (_, again) = last.asked("turn/start");
            assert_eq!(key_of(&again), key_of(&asked));
            last.wait(60_000);
            assert!(!last.is_asked("turn/start"));
        }
    }
}

/// Then for a moment it calls that turn interrupted.
#[test]
fn a_turn_that_has_yet_to_begin_is_not_taken_for_an_interrupted_one() {
    let (bed, asked) = first_message_given(true);
    let mut next = bed.next_engine();
    next.connect();
    let early = json!([turn(TURN, "interrupted", None, json!([]))]);
    next.answer("thread/resume", opened(MAIN, "active", Some(early.clone())));
    for ms in [200, 400] {
        next.wait(ms);
        next.answer("thread/turns/list", page(early.clone()));
    }
    next.wait(799);
    assert!(!next.is_asked("thread/turns/list"));
    next.wait(1);
    let begun = json!([turn(TURN, "inProgress", None, json!([]))]);
    next.answer("thread/turns/list", page(begun));
    next.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    next.turn_ended(MAIN, TURN, "completed");
    next.wait(60_000);
    assert!(!next.is_asked("turn/start") && !next.is_asked("thread/start"));
    assert_eq!(next.kinds(), ["user go", "end done"]);
}

#[test]
fn a_conversation_the_server_kept_nothing_of_begins_anew_with_what_was_said() {
    for is_stopped in [true, false] {
        let (bed, asked) = first_message_given(true);
        let mut next = bed.next_engine();
        next.connect();
        if is_stopped {
            next.stop();
        }
        next.is_forgotten();
        next.answer("thread/start", opened(SUB, "idle", None));
        assert_eq!(next.conversation.chat().session, SUB);
        assert_eq!(next.conversation.refusal(), None);
        if is_stopped {
            assert_eq!(next.queue(), [("go".to_owned(), true)]);
        } else {
            let (_, again) = next.asked("turn/start");
            assert_eq!(again["threadId"], SUB);
            assert_eq!(key_of(&again), key_of(&asked));
        }
        next.wait(60_000);
        assert!(!next.is_asked("turn/start"));
    }
}

/// It must never turn into an empty one without a word.
#[test]
fn a_conversation_whose_history_is_gone_says_so_and_keeps_what_waits() {
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.send("go");
    bed.asked("turn/start");
    let mut next = bed.next_engine();
    next.connect();
    next.refuse("thread/resume", GONE);
    assert!(!next.is_asked("thread/start"));
    assert_eq!(next.conversation.refusal(), Some(CodexRefusal::Missing));
    assert!(next.conversation.is_ended() && next.is_closed);
    let waiting = bed.conversation.waiting();
    assert_eq!(waiting.len(), 1);
    assert_eq!(next.conversation.waiting(), waiting);
}

#[test]
fn whether_a_turn_was_ever_heard_of() {
    let has_run = |start: CodexStart| {
        let bed = Bed::with(config(start, PersonMessages::AfterTurn));
        bed.conversation.has_run()
    };
    let thread = MAIN.to_owned();
    let fork = CodexStart::Fork {
        thread: thread.clone(),
        before_turn: None,
    };
    assert!(has_run(resume()) && has_run(fork));
    assert!(!has_run(CodexStart::New));
    let unheard = CodexStart::Unheard { thread };
    assert!(!has_run(unheard.clone()));

    // Read of, running or over.
    for (status, turn) in [
        ("active", go("inProgress", None)),
        ("idle", go("completed", Some(NOW))),
    ] {
        let mut bed = Bed::with(config(unheard.clone(), PersonMessages::AfterTurn));
        bed.come_back(status, json!([turn]));
        assert!(bed.conversation.has_run());
    }
    let mut bed = Bed::with(config(unheard, PersonMessages::AfterTurn));
    bed.come_back("idle", json!([]));
    assert!(!bed.conversation.has_run());
    bed.turn_started(MAIN, TURN);
    assert!(bed.conversation.has_run());
}

/// So the person can stop it before the server is reached.
#[test]
fn what_may_go_on_at_the_server_is_work_until_it_is_asked() {
    // A turn ran.
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    assert_eq!(bed.next_engine().state(), ConversationState::Idle);
    bed.runs("go", TURN);
    let mut next = bed.next_engine();
    assert_eq!(next.state(), ConversationState::Replying);
    next.connect();
    assert_eq!(next.state(), ConversationState::Replying);
    let over = json!([go("completed", Some(NOW)), before()]);
    next.answer("thread/resume", opened(MAIN, "idle", Some(over)));
    assert_eq!(next.state(), ConversationState::Idle);

    // The server was given a message.
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.send("go");
    bed.asked("turn/start");
    let mut next = bed.next_engine();
    assert_eq!(next.state(), ConversationState::Replying);
    next.fact(CodexFact::RelayExited);
    assert_eq!(next.state(), ConversationState::Failed);

    // One that only waits is not at work anywhere.
    let mut next = after_a_turn(PersonMessages::AfterTurn).next_engine();
    next.send("go");
    assert_eq!(next.state(), ConversationState::Idle);
}

#[test]
fn a_stop_asked_for_before_it_is_open_is_carried_out_then() {
    // The turn runs.
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.runs("go", TURN);
    let mut next = bed.next_engine();
    next.stop();
    next.come_back("active", json!([go("inProgress", None), before()]));
    let asked = next.answer("turn/interrupt", json!({}));
    assert_eq!(asked["turnId"], TURN);
    next.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(next.state(), ConversationState::Idle);

    // It is over.
    let mut next = bed.next_engine();
    next.stop();
    next.come_back("idle", json!([go("completed", Some(NOW)), before()]));
    assert!(!next.is_asked("turn/interrupt"));
    assert_eq!(next.told().last().expect("an end"), "new end done");
    assert_eq!(next.state(), ConversationState::Idle);

    // Nobody knows yet whether the message begins one.
    let mut bed = after_a_turn(PersonMessages::AfterTurn);
    bed.send("go");
    bed.asked("turn/start");
    let mut next = bed.next_engine();
    next.stop();
    next.come_back("idle", json!([before()]));
    let asked = next.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": MAIN, "turnId": "" }));
    next.wait(60_000);
    assert!(!next.is_asked("turn/start"));
    assert_eq!(next.queue(), [("go".to_owned(), true)]);
    assert_eq!(next.state(), ConversationState::Idle);
}
