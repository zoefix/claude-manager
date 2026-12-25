//! The connection to the official server: what is taken up over a new one, whose messages count,
//! and what the server does not open.

mod codex_bed;

use cm_chat::codex::{CodexFact, CodexRefusal, CodexStart};
use cm_chat::conversation::{HistoryBoundary, PersonMessages};
use cm_chat_proto::{CardState, ConversationState, ItemBody};
use codex_bed::past::{open, over, said, turn};
use codex_bed::{
    Bed, GONE, MAIN, SUB, asks_to_run, command, config, names_the_subagent, opened, page, person,
    words,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";

fn allow() -> Value {
    json!({ "kind": "permission", "decision": "allow" })
}

/// The server tells every connection of every conversation's threads.
#[test]
fn what_another_conversations_threads_ask_is_for_that_one() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let stranger = "01a00000-0000-7000-8000-0000000000ff";
    let before = bed.kinds();
    bed.hear(asks_to_run(3, stranger, "their-turn-00000001", "c1"));
    bed.hear(json!({ "id": 4, "method": "item/odd/request", "params": { "threadId": stranger } }));
    bed.turn_started(stranger, "their-turn-00000001");
    bed.whole(
        stranger,
        "their-turn-00000001",
        &words("msg_00000000000000ff", "theirs"),
    );
    bed.turn_ended(stranger, "their-turn-00000001", "completed");
    assert_eq!(bed.kinds(), before);
    assert!(bed.has_nothing_to_send());
    assert_eq!(bed.state(), ConversationState::Replying);
}

#[test]
fn what_the_server_asks_and_nobody_here_knows_is_said_to_be_unsupported() {
    let mut bed = Bed::open();
    for (id, params) in [(5, json!({ "threadId": MAIN })), (6, json!({}))] {
        bed.hear(json!({ "id": id, "method": "item/odd/request", "params": params }));
        let lines = bed.other_lines();
        assert_eq!(
            (&lines[0]["id"], &lines[0]["error"]["code"]),
            (&json!(id), &json!(-32601))
        );
        assert_eq!(lines.len(), 1);
    }
    bed.note("some/odd/note", json!({ "threadId": MAIN, "turnId": TURN }));
    assert_eq!(bed.kinds(), Vec::<String>::new());
    let odd = json!({ "type": "oddItem", "id": "odd-0000000000000001", "colour": "blue" });
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &odd);
    assert_eq!(bed.kinds(), ["odditem done"]);
}

/// After a new connection the server says nothing of a subagent that runs, not even what it
/// waits for, until that is taken up by itself.
#[test]
fn a_subagents_card_is_asked_again_and_answered_after_a_new_connection() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    bed.turn_started(SUB, "turn-of-the-subagent");
    bed.begins(SUB, "turn-of-the-subagent", command("c1", "inProgress"));
    let question = asks_to_run(7, SUB, "turn-of-the-subagent", "c1");
    bed.hear(question.clone());
    assert_eq!(bed.card_states(), [CardState::Pending]);

    bed.connect();
    let running = turn(
        TURN,
        "inProgress",
        None,
        json!([over(names_the_subagent())]),
    );
    bed.answer(
        "thread/resume",
        opened(MAIN, "active", Some(json!([running]))),
    );
    bed.answer("thread/backgroundTerminals/list", page(json!([])));
    let asked = bed.answer(
        "thread/list",
        page(json!([
            { "id": SUB, "status": { "type": "active" }, "agentNickname": "Curie" },
            { "id": "01a00000-0000-7000-8000-0000000000cc", "status": { "type": "notLoaded" } },
        ])),
    );
    assert_eq!(asked["ancestorThreadId"], MAIN);
    let (id, asked) = bed.asked("thread/resume");
    assert_eq!(
        (&asked["threadId"], &asked["excludeTurns"]),
        (&json!(SUB), &json!(true))
    );
    assert!(
        !bed.is_asked("thread/resume"),
        "only the one that is loaded"
    );
    let of_the_subagent = turn(
        "turn-of-the-subagent",
        "inProgress",
        None,
        json!([open(command("c1", "inProgress"))]),
    );
    let answer = opened(SUB, "active", Some(json!([of_the_subagent])));
    bed.hear(json!({ "id": id, "result": answer }));
    let asleep = "01a00000-0000-7000-8000-0000000000cc";
    let woken = |kind: &str| json!({ "threadId": asleep, "status": { "type": kind } });
    bed.note("thread/status/changed", woken("idle"));
    assert!(!bed.is_asked("thread/resume"));
    bed.note("thread/status/changed", woken("active"));
    bed.note("thread/status/changed", woken("active"));
    let (_, asked) = bed.asked("thread/resume");
    assert_eq!(asked["threadId"], asleep);
    assert!(!bed.is_asked("thread/resume"));
    bed.hear(question);
    assert_eq!(bed.card_states(), [CardState::Pending]);
    bed.wait(10_000);
    assert_eq!(bed.card_states(), [CardState::Pending]);

    let (card, _) = bed.cards().remove(0);
    let outcome = bed.act(json!({ "kind": "answer", "card": card, "answer": allow() }));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(
        bed.other_lines(),
        [json!({ "id": 7, "result": { "decision": "accept" } })]
    );
}

#[test]
fn a_card_the_server_does_not_ask_again_is_withdrawn() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    bed.hear(asks_to_run(7, MAIN, TURN, "c1"));
    let running = turn(TURN, "inProgress", None, json!([]));
    bed.come_back("active", json!([running]));
    assert_eq!(bed.card_states(), [CardState::Pending]);
    bed.wait(5_100);
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
}

/// Taken up at the very moment a turn ends, the server may call it interrupted.
#[test]
fn a_turn_that_ended_just_now_is_read_again() {
    let now = codex_bed::START_MS / 1000;
    let items = json!([
        said("item-0000000000000001", "k1", "hello"),
        over(words("msg_0000000000000001", "Hi")),
    ]);
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    let wrong = turn(TURN, "interrupted", Some(now), items.clone());
    bed.answer("thread/resume", opened(MAIN, "idle", Some(json!([wrong]))));
    assert_eq!(bed.kinds(), Vec::<String>::new());
    bed.wait(300);
    let right = turn(TURN, "completed", Some(now), items);
    bed.answer("thread/turns/list", page(json!([right])));
    assert_eq!(bed.kinds(), ["user hello", "says Hi", "end done"]);
}

/// One the server died under has no end for good: nobody waits for more of it.
#[test]
fn a_turn_that_never_ended_is_read_again_only_once() {
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    let items = json!([said("item-0000000000000001", "k1", "hello")]);
    let dead = json!([turn(TURN, "interrupted", None, items)]);
    bed.answer("thread/resume", opened(MAIN, "idle", Some(dead.clone())));
    bed.wait(200);
    bed.answer("thread/turns/list", page(dead));
    assert!(bed.kinds().contains(&"user hello".to_owned()));
    bed.wait(60_000);
    assert!(!bed.is_asked("thread/turns/list"));
    assert_eq!(bed.state(), ConversationState::Idle);
}

#[test]
fn a_message_on_its_way_as_the_connection_was_lost_goes_once() {
    // The server had it: it stands in the history.
    let mut bed = Bed::open();
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    let key = asked["clientUserMessageId"].as_str().expect("a key");
    let ended = turn(
        TURN,
        "completed",
        Some(codex_bed::START_MS / 1000),
        json!([said("item-0000000000000001", key, "hello")]),
    );
    bed.come_back("idle", json!([ended]));
    assert_eq!(bed.kinds(), ["user hello", "end done"]);
    assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));

    // It never came there, which is known only once its turn does not begin.
    let mut bed = Bed::open();
    bed.send("hello");
    bed.asked("turn/start");
    bed.come_back("idle", json!([]));
    bed.wait(9_000);
    assert!(!bed.is_asked("turn/start"));
    bed.wait(1_000);
    bed.asked("turn/start");
    bed.wait(60_000);
    assert!(!bed.is_asked("turn/start"));

    // The turn that runs holds it, and is stopped before it is read.
    let mut bed = Bed::open();
    bed.send("hello");
    bed.asked("turn/start");
    bed.come_back("active", json!([turn(TURN, "inProgress", None, json!([]))]));
    assert!(!bed.is_asked("turn/start"));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(
        bed.queue().len() + usize::from(bed.is_asked("turn/start")),
        1
    );
}

/// A message on its way, the connection gone, and the new one knows nothing of it yet.
fn sent_and_not_heard_of(is_answered: bool) -> (Bed, Value) {
    let mut bed = Bed::open();
    bed.send("hello");
    let (id, asked) = bed.asked("turn/start");
    if is_answered {
        let turn = json!({ "id": TURN, "status": "inProgress", "items": [] });
        bed.hear(json!({ "id": id, "result": { "turn": turn } }));
    }
    bed.come_back("idle", json!([]));
    assert!(!bed.is_asked("turn/start"));
    assert_eq!(bed.state(), ConversationState::Replying);
    (bed, asked)
}

/// On a busy computer the server takes seconds from the message to its turn.
#[test]
fn a_message_whose_turn_begins_once_the_connection_is_back_goes_once() {
    for is_answered in [true, false] {
        for is_start_heard in [true, false] {
            let (mut bed, asked) = sent_and_not_heard_of(is_answered);
            bed.wait(6_000);
            if is_start_heard {
                bed.turn_started(MAIN, TURN);
            }
            bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
            bed.wait(60_000);
            bed.turn_ended(MAIN, TURN, "completed");
            assert_eq!(bed.kinds(), ["user hello", "end done"]);
            assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
            assert_eq!(bed.state(), ConversationState::Idle);

            // Nothing of it is left to be waited for.
            bed.send("more");
            bed.wait(60_000);
            bed.asked("turn/start");
            assert!(!bed.is_asked("turn/start"));
        }
    }
}

#[test]
fn a_message_whose_turn_never_begins_goes_again() {
    for is_answered in [true, false] {
        let (mut bed, _) = sent_and_not_heard_of(is_answered);
        // The connection is lost once more meanwhile.
        bed.wait(6_000);
        bed.come_back("idle", json!([]));
        bed.wait(9_000);
        assert!(!bed.is_asked("turn/start"));
        bed.wait(1_000);
        let asked = bed.answer(
            "turn/start",
            json!({ "turn": { "id": "turn-0000000000000002", "status": "inProgress" } }),
        );
        assert_eq!(asked["input"][0]["text"], "hello");
        bed.turn_started(MAIN, "turn-0000000000000002");
        bed.whole(
            MAIN,
            "turn-0000000000000002",
            &person("item-0000000000000002", &asked),
        );
        bed.turn_ended(MAIN, "turn-0000000000000002", "completed");
        assert_eq!(bed.kinds(), ["user hello", "end done"]);
        bed.wait(60_000);
        assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
        assert_eq!(bed.state(), ConversationState::Idle);
    }
}

#[test]
fn a_message_stopped_before_it_was_heard_of_again_waits_for_the_person() {
    for is_answered in [true, false] {
        let (mut bed, _) = sent_and_not_heard_of(is_answered);
        bed.stop();
        let asked = bed.answer("turn/interrupt", json!({}));
        assert_eq!(asked, json!({ "threadId": MAIN, "turnId": "" }));
        bed.wait(60_000);
        assert!(!bed.is_asked("turn/start"));
        assert_eq!(bed.queue(), [("hello".to_owned(), true)]);
        assert_eq!(bed.state(), ConversationState::Idle);
    }
}

#[test]
fn a_message_read_before_the_connection_was_lost_does_not_go_again() {
    let mut bed = Bed::open();
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    let key = asked["clientUserMessageId"].as_str().expect("a key");
    let running = turn(
        TURN,
        "inProgress",
        None,
        json!([said("item-0000000000000001", key, "hello")]),
    );
    bed.come_back("active", json!([running]));
    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.kinds(), ["user hello", "end done"]);
    assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
}

/// What it was in the middle of is over with it.
#[test]
fn a_turn_that_ended_while_nobody_heard_leaves_nothing_open() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let compaction = json!({ "type": "contextCompaction", "id": "compaction-000000" });
    bed.begins(MAIN, TURN, compaction);
    let error = json!({ "message": "Reconnecting... 1/5", "codexErrorInfo": "other" });
    bed.note(
        "error",
        json!({ "threadId": MAIN, "turnId": TURN, "error": error, "willRetry": true }),
    );
    let retrying = |bed: &Bed| {
        let told = bed.items().into_iter().find_map(|item| match item.body {
            ItemBody::Notice { code, params } if code == "codex_retrying" => {
                Some((params["state"].clone(), item.fallback))
            }
            _ => None,
        });
        told.expect("a word on it")
    };
    let is_compacting = |bed: &Bed| bed.conversation.chat_desktop().compacting_since.is_some();
    let (state, words) = retrying(&bed);
    assert!(state == "retrying" && words.is_some() && is_compacting(&bed));

    let items = json!([said("item-0000000000000001", "key-1", "go")]);
    let ended = turn(TURN, "completed", Some(codex_bed::START_MS / 1000), items);
    bed.come_back("idle", json!([ended]));
    assert_eq!(retrying(&bed), ("over".to_owned(), None));
    assert!(!is_compacting(&bed));
    assert_eq!(bed.state(), ConversationState::Idle);
}

/// The history has 64 KiB of an output at most, and does not say that there was more.
#[test]
fn an_output_heard_whole_is_not_shortened_by_the_history() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    let mut ended = command("c1", "completed");
    ended["exitCode"] = json!(0);
    ended["aggregatedOutput"] = json!("x".repeat(100_000));
    bed.ends(MAIN, TURN, ended.clone());
    bed.turn_ended(MAIN, TURN, "completed");
    let total = |bed: &Bed| {
        let calls = bed.items().into_iter().filter_map(|item| match item.body {
            ItemBody::Tool(call) => call.output_total,
            _ => None,
        });
        calls.collect::<Vec<_>>()
    };
    assert_eq!(total(&bed), [100_000]);

    ended["aggregatedOutput"] = json!("x".repeat(65_536));
    let ended_at = Some(codex_bed::START_MS / 1000);
    let past = turn(TURN, "completed", ended_at, json!([over(ended)]));
    bed.come_back("idle", json!([past]));
    assert_eq!(total(&bed), [100_000]);
}

/// The history leaves out a command that went on after its turn; the server's own list has it.
#[test]
fn a_command_from_before_is_found_again() {
    let ended = turn(
        TURN,
        "completed",
        Some(1),
        json!([said("item-0000000000000001", "k", "go")]),
    );
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    bed.answer("thread/resume", opened(MAIN, "idle", Some(json!([ended]))));
    let listed = json!([{ "itemId": "c1", "processId": "4711", "command": "npm run dev" }]);
    bed.answer("thread/backgroundTerminals/list", page(listed));
    bed.answer("thread/list", page(json!([])));
    assert_eq!(bed.conversation.running_tasks().len(), 1);
    assert_eq!(bed.state(), ConversationState::Idle);
    bed.ends(MAIN, TURN, command("c1", "completed"));
    assert_eq!(bed.conversation.running_tasks().len(), 0);
}

#[test]
fn a_conversation_the_server_does_not_open_says_why() {
    let broken = "failed to load configuration: bad key";
    for (message, refusal) in [
        (broken, CodexRefusal::SettingsBroken(broken.to_owned())),
        (
            "it is full",
            CodexRefusal::ServerFailed("it is full".to_owned()),
        ),
    ] {
        let mut bed = Bed::with(config(CodexStart::New, PersonMessages::AfterTurn));
        bed.connect();
        bed.refuse("thread/start", message);
        assert_eq!(bed.conversation.refusal(), Some(refusal));
        assert!(bed.conversation.is_ended() && bed.is_closed);
        assert_eq!(bed.state(), ConversationState::Failed);
    }
}

/// Nobody had it open for a minute, and somebody comes back at the very moment the server lets
/// go of it.
#[test]
fn a_conversation_the_server_is_letting_go_of_is_asked_for_again() {
    let closing =
        format!("thread {MAIN} is closing; retry thread/resume after the thread is closed");
    let settings = json!({ "mcp_servers": { "notes": { "command": "notes" } } });
    let begins = || {
        let start = CodexStart::Resume {
            thread: MAIN.to_owned(),
        };
        let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
        let settings = settings.as_object().unwrap().clone();
        bed.conversation.opens_with(settings, true);
        bed.connect();
        bed
    };
    let mut bed = begins();
    assert!(bed.refuse("thread/resume", &closing)["config"].is_null());
    assert!(!bed.is_asked("thread/resume") && !bed.conversation.is_ended());
    bed.wait(1_000);
    // It forgot the settings meanwhile.
    let asked = bed.answer("thread/resume", opened(MAIN, "idle", None));
    assert_eq!(asked["config"], settings);
    assert_eq!(bed.state(), ConversationState::Idle);

    let mut bed = begins();
    for _ in 0..10 {
        bed.refuse("thread/resume", &closing);
        assert!(!bed.conversation.is_ended());
        bed.wait(1_000);
    }
    bed.refuse("thread/resume", &closing);
    assert!(bed.conversation.is_ended() && bed.is_closed);
    let refusal = CodexRefusal::ServerFailed(closing);
    assert_eq!(bed.conversation.refusal(), Some(refusal));
}

#[test]
fn a_blank_conversation_the_server_forgot_begins_anew() {
    let mut bed = Bed::open();
    bed.connect();
    bed.refuse("thread/resume", GONE);
    bed.answer("thread/start", opened(SUB, "idle", None));
    assert_eq!(bed.conversation.chat().session, SUB);
    bed.send("hello");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["threadId"], SUB);
}

/// The server opens one afresh that is given any settings, though they are those it has: what
/// that left running ends.
#[test]
fn a_conversation_that_is_kept_open_is_taken_up_without_its_settings() {
    let settings = json!({ "mcp_servers": { "notes": { "command": "notes" } } });
    let settings = settings.as_object().unwrap();
    let begins = |start: CodexStart| {
        let mut config = config(start, PersonMessages::AfterTurn);
        config.instructions = Some("Be brief.".to_owned());
        config.model = Some("gpt-5.5".to_owned());
        Bed::with(config)
    };
    let thread = MAIN.to_owned();
    let start = CodexStart::Resume {
        thread: thread.clone(),
    };
    let mut bed = begins(start.clone());
    bed.conversation.opens_with(settings.clone(), true);
    bed.connect();
    let (_, asked) = bed.asked("thread/resume");
    let expected = json!({
        "threadId": MAIN,
        "approvalsReviewer": "user",
        "excludeTurns": true,
        "initialTurnsPage": asked["initialTurnsPage"],
    });
    assert_eq!(asked, expected);

    let mut bed = begins(start);
    bed.conversation.opens_with(settings.clone(), false);
    bed.connect();
    let (_, asked) = bed.asked("thread/resume");
    assert_eq!(asked["config"], json!(settings));
    assert_eq!(asked["developerInstructions"], "Be brief.");
    assert_eq!(asked["model"], "gpt-5.5");

    // The server has nothing of it after all: it begins anew, with all of them.
    let mut bed = begins(CodexStart::Unheard { thread });
    bed.conversation.opens_with(settings.clone(), true);
    bed.connect();
    bed.refuse("thread/resume", GONE);
    let (_, asked) = bed.asked("thread/start");
    assert_eq!(asked["config"], json!(settings));
    assert_eq!(asked["developerInstructions"], "Be brief.");
}

/// It was one from before, whatever came of its history when it was read.
#[test]
fn a_conversation_from_before_is_never_begun_anew() {
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    bed.answer("thread/resume", opened(MAIN, "idle", None));
    assert_eq!(bed.state(), ConversationState::Idle);
    bed.connect();
    bed.refuse("thread/resume", GONE);
    assert!(!bed.is_asked("thread/start"));
    assert!(bed.conversation.is_ended() && bed.is_closed);
    assert!(bed.conversation.refusal().is_some());
}

fn before(item: &str, turn: &str) -> HistoryBoundary {
    HistoryBoundary::Before {
        item: item.to_owned(),
        reference: turn.to_owned(),
    }
}

/// Until it is read a window would take the conversation for a new one.
#[test]
fn a_past_nobody_read_yet_is_known_of() {
    let goes_on = |bed: &Bed| bed.conversation.history_boundary();
    let taken_up = |start| {
        let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
        let boundary = goes_on(&bed);
        bed.connect();
        assert_eq!(goes_on(&bed), boundary);
        (bed, boundary)
    };
    let thread = MAIN.to_owned();
    let items = json!([said("item-0000000000000001", "k1", "hello")]);
    let ended = turn(TURN, "completed", Some(1), items.clone());

    // The end of its last turn is asked for twice.
    let (mut bed, boundary) = taken_up(CodexStart::Resume {
        thread: thread.clone(),
    });
    assert_eq!(boundary, HistoryBoundary::Latest);
    let doubtful = turn(TURN, "interrupted", None, items);
    bed.answer(
        "thread/resume",
        opened(MAIN, "idle", Some(json!([doubtful]))),
    );
    assert_eq!(goes_on(&bed), HistoryBoundary::Latest);
    bed.wait(200);
    bed.answer("thread/turns/list", page(json!([ended])));
    assert_eq!(goes_on(&bed), HistoryBoundary::None);
    bed.connect();
    assert_eq!(goes_on(&bed), HistoryBoundary::None);

    let (mut bed, boundary) = taken_up(CodexStart::Fork {
        thread: thread.clone(),
        before_turn: None,
    });
    assert_eq!(boundary, HistoryBoundary::Latest);
    bed.answer("thread/fork", opened(SUB, "idle", None));
    assert_eq!(goes_on(&bed), HistoryBoundary::Latest);
    bed.answer("thread/turns/list", page(json!([ended])));
    assert_eq!(goes_on(&bed), HistoryBoundary::None);

    // It never will be.
    let (mut bed, _) = taken_up(CodexStart::Resume {
        thread: thread.clone(),
    });
    bed.refuse("thread/resume", GONE);
    assert!(bed.conversation.is_ended());
    assert_eq!(goes_on(&bed), HistoryBoundary::Latest);

    for blank in [CodexStart::New, CodexStart::Unheard { thread }] {
        assert_eq!(taken_up(blank).1, HistoryBoundary::None);
    }
}

/// What came of it is shown, and that there is more is known.
#[test]
fn a_past_that_could_not_be_read_whole_is_known_of() {
    const OLD: &str = "turn-0000000000000000";
    let goes_on = |bed: &Bed| bed.conversation.history_boundary();
    let old = |status, ended| {
        let items = json!([said("item-0000000000000000", "k0", "hello")]);
        turn(OLD, status, ended, items)
    };
    let forked = || {
        let start = CodexStart::Fork {
            thread: SUB.to_owned(),
            before_turn: None,
        };
        let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
        bed.connect();
        bed.answer("thread/fork", opened(MAIN, "idle", None));
        bed
    };

    // Nothing came: the next connection tells it, as what it is.
    let mut bed = forked();
    bed.refuse("thread/turns/list", "failed to read the thread");
    assert_eq!(bed.told(), ["new notice history_failed"]);
    assert_eq!(goes_on(&bed), HistoryBoundary::Latest);
    bed.come_back("idle", json!([old("completed", Some(1))]));
    let told = ["new notice history_failed", "user hello", "end done"];
    assert_eq!(bed.told(), told);
    assert_eq!(goes_on(&bed), HistoryBoundary::None);

    // A turn ran here before that: what is older has no place behind it.
    let mut bed = forked();
    bed.refuse("thread/turns/list", "failed to read the thread");
    bed.runs("go", TURN);
    bed.turn_ended(MAIN, TURN, "completed");
    let (told, stands) = (bed.told(), goes_on(&bed));
    assert!(matches!(&stands, HistoryBoundary::Before { reference, .. } if reference == TURN));
    let ran = turn(TURN, "completed", Some(2), json!([]));
    bed.come_back("idle", json!([ran, old("completed", Some(1))]));
    assert_eq!((bed.told(), goes_on(&bed)), (told, stands));

    // The conversation ends first.
    let mut bed = forked();
    bed.fact(CodexFact::Closing);
    bed.fact(CodexFact::RelayExited);
    assert_eq!(goes_on(&bed), HistoryBoundary::Latest);

    // Its newest turns came, and would have been asked for once more.
    for is_refused in [true, false] {
        let start = CodexStart::Resume {
            thread: MAIN.to_owned(),
        };
        let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
        bed.connect();
        let now = codex_bed::START_MS / 1000;
        let newest = json!([old("interrupted", Some(now))]);
        let mut answer = opened(MAIN, "idle", Some(newest));
        answer["initialTurnsPage"]["nextCursor"] = json!("older");
        bed.answer("thread/resume", answer);
        if is_refused {
            bed.wait(200);
            bed.refuse("thread/turns/list", "failed to read the thread");
        } else {
            bed.fact(CodexFact::Closing);
        }
        let mut shown = vec!["user hello", "notice turn_stopped", "end stopped"];
        shown.extend(is_refused.then_some("notice history_failed"));
        assert_eq!(bed.kinds(), shown);
        assert_eq!(goes_on(&bed), before("item-0000000000000000", OLD));
        assert_eq!(bed.conversation.older_cursor(), Some("older"));
    }
}

/// Another program took the last turns back meanwhile, so the page goes back further than what
/// is shown here.
#[test]
fn turns_from_before_the_oldest_shown_are_no_news() {
    let nth = |n: i64| {
        let items = json!([said(
            &format!("item-{n:016}"),
            &format!("k{n}"),
            &format!("m{n}")
        )]);
        turn(&format!("turn-{n:016}"), "completed", Some(n), items)
    };
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    let mut answer = opened(MAIN, "idle", Some(json!([nth(4), nth(3)])));
    answer["initialTurnsPage"]["nextCursor"] = json!("older");
    bed.answer("thread/resume", answer);
    let told = ["user m3", "end done", "user m4", "end done"];
    assert_eq!(bed.told(), told);
    bed.come_back("idle", json!([nth(3), nth(2), nth(1)]));
    assert_eq!(bed.told(), told);
    let stands = before("item-0000000000000003", "turn-0000000000000003");
    assert_eq!(bed.conversation.history_boundary(), stands);
}

/// The server was gone before it wrote down what it had taken, and the conversation with it.
#[test]
fn a_message_the_server_forgot_with_its_conversation_goes_again() {
    for is_answered in [true, false] {
        let mut bed = Bed::open();
        bed.send("hello");
        let (id, _) = bed.asked("turn/start");
        if is_answered {
            let turn = json!({ "id": TURN, "status": "inProgress", "items": [] });
            bed.hear(json!({ "id": id, "result": { "turn": turn } }));
        }
        bed.connect();
        bed.is_forgotten();
        bed.answer("thread/start", opened(SUB, "idle", None));
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked["threadId"], SUB);
        assert_eq!(asked["input"][0]["text"], "hello");
        bed.wait(60_000);
        assert!(!bed.is_asked("turn/start"));
    }
}

#[test]
fn a_relay_that_is_gone_ends_the_conversation() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    bed.fact(CodexFact::RelayExited);
    assert!(bed.conversation.is_ended());
    assert_eq!(bed.kinds(), ["user go", "bash error"]);
}

/// The relay gets no line through that is longer than a mebibyte: it cuts the long texts in it.
#[test]
fn a_page_with_too_much_in_it_is_read_again_in_parts() {
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    let past = |place: usize, text: &str| {
        let said = over(words(&format!("msg_000000000000000{place}"), text));
        turn(
            &format!("turn-000000000000000{place}"),
            "completed",
            Some(1),
            json!([said]),
        )
    };
    let cut = json!([4, 3, 2, 1].map(|place| past(place, "sta end")));
    let (id, _) = bed.asked("thread/resume");
    bed.hear(json!({
        "id": id,
        "result": opened(MAIN, "idle", Some(cut)),
        "_cut": [
            { "at": "/result/initialTurnsPage/data/1/items/0/text", "total": 900 },
            { "at": "/result/initialTurnsPage/data/2/items/0/text", "total": 900 },
        ],
    }));
    assert_eq!(bed.kinds(), Vec::<String>::new());

    let half = |turns: Value, next: Value| json!({ "data": turns, "nextCursor": next });
    let asked = bed.answer(
        "thread/turns/list",
        half(
            json!([past(4, "sta end"), past(3, "start to end")]),
            json!("older"),
        ),
    );
    assert_eq!(
        (&asked["limit"], &asked["cursor"]),
        (&json!(2), &Value::Null)
    );
    let (id, asked) = bed.asked("thread/turns/list");
    assert_eq!(
        (&asked["limit"], &asked["cursor"]),
        (&json!(2), &json!("older"))
    );
    bed.hear(json!({
        "id": id,
        "result": half(json!([past(2, "sta end"), past(1, "sta end")]), Value::Null),
        "_cut": [{ "at": "/result/data/0/items/0/text", "total": 900 }],
    }));
    let asked = bed.answer(
        "thread/turns/list",
        half(json!([past(2, "start to end")]), json!("oldest")),
    );
    assert_eq!(
        (&asked["limit"], &asked["cursor"]),
        (&json!(1), &json!("older"))
    );
    let said: Vec<String> = bed
        .kinds()
        .into_iter()
        .filter(|kind| kind != "end done")
        .collect();
    assert_eq!(
        said,
        [
            "says sta end",
            "says start to end",
            "says start to end",
            "says sta end"
        ]
    );
    assert!(!bed.is_asked("thread/turns/list"));
}
