//! Stopping a Codex conversation, and ending it: what is interrupted, which commands end with it
//! and which go on, and what becomes of the person's words.

mod codex_bed;

use cm_chat::codex::{CodexFact, CodexStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::ConversationState;
use codex_bed::past::{open, over, turn};
use codex_bed::{
    Bed, MAIN, START_MS, SUB, command, config, names_the_subagent, opened, page, person, words,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const BEFORE: &str = "turn-0000000000000000";
const TURN: &str = "turn-0000000000000001";

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

#[test]
fn a_turn_is_interrupted_once_the_server_knows_it_and_its_words_stay() {
    let mut bed = Bed::open();
    bed.runs("hello", TURN);
    bed.begins(MAIN, TURN, words("msg_0000000000000001", ""));
    bed.note(
        "item/agentMessage/delta",
        json!({ "threadId": MAIN, "turnId": TURN, "itemId": "msg_0000000000000001", "delta": "Half" }),
    );
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.stop();
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": MAIN, "turnId": TURN }));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(
        bed.kinds(),
        [
            "user hello",
            "says Half",
            "notice turn_stopped",
            "end stopped"
        ]
    );
    assert_eq!(bed.state(), ConversationState::Idle);
    assert!(bed.queue().is_empty());
    assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })]);
    assert!(bed.has_nothing_to_send());
}

/// The server knows a turn by its id only once it said that it began, and keeps no trace of a
/// message whose turn was stopped before that stood in it.
#[test]
fn a_message_stopped_right_away_waits_for_the_person() {
    for is_answered_before in [true, false] {
        let mut bed = Bed::open();
        bed.send("hello");
        if is_answered_before {
            bed.answer("turn/start", started(TURN));
        }
        bed.stop();
        let asked = bed.answer("turn/interrupt", json!({}));
        assert_eq!(asked, json!({ "threadId": MAIN, "turnId": "" }));
        if !is_answered_before {
            bed.answer("turn/start", started(TURN));
        }
        bed.turn_started(MAIN, TURN);
        let asked = bed.answer("turn/interrupt", json!({}));
        assert_eq!(asked["turnId"], TURN);
        bed.turn_ended(MAIN, TURN, "interrupted");
        assert_eq!(bed.kinds(), ["notice turn_stopped"]);
        assert_eq!(bed.queue(), [("hello".to_owned(), true)]);
        assert_eq!(bed.state(), ConversationState::Idle);
        bed.wait(60_000);
        assert!(!bed.is_asked("turn/start"));

        let outcome = bed.act(json!({ "kind": "retry" }));
        assert!(outcome.is_ok());
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked["input"], json!([{ "type": "text", "text": "hello" }]));
    }
}

#[test]
fn a_stop_the_server_refuses_as_the_turn_did_not_begin_yet_is_asked_for_again() {
    let mut bed = Bed::open();
    bed.send("hello");
    bed.answer("turn/start", started(TURN));
    bed.stop();
    bed.refuse("turn/interrupt", "no active turn to interrupt");
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.turn_started(MAIN, TURN);
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked["turnId"], TURN);
}

/// What a turn did before it was stopped: `run a` starts a command, `say` and `look a` are what
/// the model did since, `next` begins another turn. Then what a stop ends.
const STOPS: [(&str, &[&str], &[&str]); 6] = [
    (
        "a server, spoken of, then another command",
        &["run a", "say", "run b"],
        &["b"],
    ),
    (
        "a long command, looked at again and again",
        &["run a", "look a", "look a"],
        &["a"],
    ),
    ("a long command, only spoken of", &["run a", "say"], &["a"]),
    ("two at once", &["run a", "run b"], &["a", "b"]),
    (
        "a server of an earlier turn",
        &["run a", "next", "run b"],
        &["b"],
    ),
    (
        "two, one after the other, with nothing said",
        &["run a", "look a", "run b"],
        &["a", "b"],
    ),
];

/// Lives through `steps` as `thread`; the turn it is in at the end, and the commands that run.
fn live(bed: &mut Bed, thread: &str, steps: &[&str]) -> (String, Vec<String>) {
    let mut turn = TURN.to_owned();
    let mut running = Vec::new();
    for (place, step) in steps.iter().enumerate() {
        match step.split_once(' ') {
            Some(("run", id)) => {
                bed.begins(thread, &turn, command(id, "inProgress"));
                running.push(id.to_owned());
            }
            Some((_, id)) => bed.note(
                "item/commandExecution/terminalInteraction",
                json!({ "threadId": thread, "turnId": turn, "itemId": id, "processId": id, "stdin": "" }),
            ),
            None if *step == "say" => {
                let said = words(&format!("msg_{place:016}"), "It runs.");
                bed.whole(thread, &turn, &said);
            }
            None => {
                bed.turn_ended(thread, &turn, "completed");
                turn = "turn-0000000000000002".to_owned();
                bed.turn_started(thread, &turn);
            }
        }
    }
    (turn, running)
}

/// Every command that still runs, as the server lists them.
fn listed(running: &[String]) -> Value {
    let one = |id: &String| json!({ "itemId": id, "processId": format!("p-{id}"), "command": id });
    page(running.iter().map(one).collect())
}

fn stopped_commands(bed: &mut Bed, thread: &str, running: &[String]) -> Vec<String> {
    let asked = bed.answer("thread/backgroundTerminals/list", listed(running));
    assert_eq!(asked["threadId"], thread);
    let mut stopped = Vec::new();
    while bed.is_asked("thread/backgroundTerminals/terminate") {
        let asked = bed.answer(
            "thread/backgroundTerminals/terminate",
            json!({ "terminated": true }),
        );
        assert_eq!(asked["threadId"], thread);
        let process = asked["processId"].as_str().expect("a process");
        stopped.push(process.trim_start_matches("p-").to_owned());
    }
    stopped.sort();
    stopped
}

#[test]
fn a_stop_ends_the_commands_the_model_waits_for_and_no_other() {
    for (title, steps, ended) in STOPS {
        let mut bed = Bed::open();
        bed.runs("go", TURN);
        let (turn, running) = live(&mut bed, MAIN, steps);
        bed.stop();
        let asked = bed.answer("turn/interrupt", json!({}));
        assert_eq!(asked["turnId"], turn, "{title}");
        bed.turn_ended(MAIN, &turn, "interrupted");
        assert_eq!(bed.other_lines(), Vec::<Value>::new(), "{title}");
        assert_eq!(stopped_commands(&mut bed, MAIN, &running), ended, "{title}");
        assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })], "{title}");
        let left = running.len() - ended.len();
        assert_eq!(bed.conversation.running_tasks().len(), left, "{title}");
    }
}

#[test]
fn a_stop_ends_what_a_subagent_waits_for_too() {
    for (title, steps, ended) in STOPS {
        let mut bed = Bed::open();
        bed.runs("go", "turn-of-the-main-one");
        bed.whole(MAIN, "turn-of-the-main-one", &names_the_subagent());
        bed.turn_started(SUB, TURN);
        let (turn, running) = live(&mut bed, SUB, steps);
        bed.stop();
        let mut asked = vec![
            bed.answer("turn/interrupt", json!({})),
            bed.answer("turn/interrupt", json!({})),
        ];
        asked.sort_by_key(|asked| asked["threadId"].to_string());
        let interrupted = [
            json!({ "threadId": MAIN, "turnId": "turn-of-the-main-one" }),
            json!({ "threadId": SUB, "turnId": turn }),
        ];
        assert_eq!(asked, interrupted, "{title}");
        bed.turn_ended(MAIN, "turn-of-the-main-one", "interrupted");
        assert_eq!(bed.other_lines(), Vec::<Value>::new(), "{title}");
        bed.turn_ended(SUB, &turn, "interrupted");
        assert_eq!(stopped_commands(&mut bed, SUB, &running), ended, "{title}");
        assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })], "{title}");
    }
}

/// Which of them run nobody can say then.
#[test]
fn commands_the_server_would_not_list_are_not_taken_for_ended() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("a", "inProgress"));
    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(MAIN, TURN, "interrupted");
    bed.refuse("thread/backgroundTerminals/list", "it is busy");
    assert!(!bed.is_asked("thread/backgroundTerminals/terminate"));
    assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })]);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert_eq!(bed.conversation.running_tasks().len(), 1);
}

#[test]
fn what_was_put_into_the_turn_and_not_read_waits_again() {
    let mut bed = Bed::open_for(cm_chat::conversation::PersonMessages::NextStep);
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("a", "inProgress"));
    bed.send("and this");
    let asked = bed.answer("turn/steer", json!({ "turnId": TURN }));
    assert_eq!(asked["expectedTurnId"], TURN);
    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(MAIN, TURN, "interrupted");
    let words: Vec<String> = bed.queue().into_iter().map(|(words, _)| words).collect();
    let goes_again = bed.is_asked("turn/start");
    assert!(words == ["and this"] || goes_again, "{words:?}");
}

/// A review runs by another id than its items come under, and only that one stops it.
#[test]
fn a_review_is_stopped_by_the_id_the_server_runs_it_by() {
    let mut bed = Bed::open();
    let review =
        json!({ "type": "enteredReviewMode", "id": "review-000000000000", "review": "changes" });
    bed.turn_started(MAIN, "turn-of-the-reviewer");
    bed.whole(MAIN, "turn-of-the-review", &review);
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.stop();
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked["turnId"], "turn-of-the-reviewer");
    bed.turn_ended(MAIN, "turn-of-the-review", "interrupted");
    assert_eq!(bed.state(), ConversationState::Idle);
}

#[test]
fn an_idle_conversation_ends_at_once() {
    let mut bed = Bed::open();
    bed.fact(CodexFact::Closing);
    assert!(bed.is_closed);
    assert!(bed.has_nothing_to_send());
}

#[test]
fn the_end_of_the_conversation_leaves_nothing_running() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    bed.turn_started(SUB, "turn-of-the-subagent");
    bed.begins(MAIN, TURN, command("a", "inProgress"));
    bed.fact(CodexFact::Closing);
    bed.answer("turn/interrupt", json!({}));
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(SUB, "turn-of-the-subagent", "interrupted");
    bed.turn_ended(MAIN, TURN, "interrupted");
    let mut cleaned = Vec::new();
    while bed.is_asked("thread/backgroundTerminals/clean") {
        assert!(!bed.is_closed);
        let asked = bed.answer("thread/backgroundTerminals/clean", json!({}));
        cleaned.push(asked["threadId"].clone());
    }
    cleaned.sort_by_key(Value::to_string);
    assert_eq!(cleaned, [MAIN, SUB]);
    assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })]);
    assert!(bed.is_closed);
}

#[test]
fn the_end_does_not_wait_for_a_server_that_says_nothing() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.fact(CodexFact::Closing);
    bed.wait(3_900);
    assert!(!bed.is_closed);
    bed.wait(200);
    assert!(bed.is_closed);
}

/// One that is taken up only to stop what the server goes on with.
fn taken_up() -> Bed {
    let thread = MAIN.to_owned();
    let mut bed = Bed::with(config(
        CodexStart::Resume { thread },
        PersonMessages::AfterTurn,
    ));
    bed.connect();
    bed
}

/// Nothing else of it runs, and once its commands are ended the relay may go.
fn assert_ends(bed: &mut Bed) {
    bed.answer("thread/backgroundTerminals/list", page(json!([])));
    bed.answer("thread/list", page(json!([])));
    assert!(!bed.is_closed);
    let asked = bed.answer("thread/backgroundTerminals/clean", json!({}));
    assert_eq!(asked["threadId"], MAIN);
    assert_eq!(bed.other_lines(), [json!({ "type": "tidy" })]);
    assert!(bed.is_closed);
    bed.wait(60_000);
    assert!(bed.has_nothing_to_send());
}

/// There is no time to read again what came cut, nor any need: what runs is on the page.
#[test]
fn the_end_does_not_wait_for_a_long_history() {
    let runs = turn(
        TURN,
        "inProgress",
        None,
        json!([open(command("c1", "inProgress"))]),
    );
    let said = over(words("msg_0000000000000001", "sta end"));
    let before = turn(BEFORE, "completed", Some(1), json!([said]));
    let mut bed = taken_up();
    let (id, _) = bed.asked("thread/resume");
    bed.hear(json!({
        "id": id,
        "result": opened(MAIN, "active", Some(json!([runs, before]))),
        "_cut": [{ "at": "/result/initialTurnsPage/data/1/items/0/text", "total": 900 }],
    }));
    let (late, _) = bed.asked("thread/turns/list");
    bed.fact(CodexFact::Closing);
    assert!(!bed.is_closed);
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": MAIN, "turnId": TURN }));
    bed.hear(json!({ "id": late, "result": page(json!([before])) }));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_ends(&mut bed);
}

/// The server called its newest turn interrupted, and would be asked once more whether it is.
#[test]
fn the_end_does_not_wait_for_a_history_in_doubt() {
    // It has yet to begin.
    let mut bed = taken_up();
    let early = json!([turn(TURN, "interrupted", None, json!([]))]);
    bed.answer("thread/resume", opened(MAIN, "active", Some(early)));
    assert!(bed.has_nothing_to_send());
    bed.fact(CodexFact::Closing);
    let asked = bed.answer("turn/interrupt", json!({}));
    assert_eq!(asked, json!({ "threadId": MAIN, "turnId": "" }));
    bed.turn_started(MAIN, TURN);
    assert_eq!(bed.answer("turn/interrupt", json!({}))["turnId"], TURN);
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_ends(&mut bed);

    // It is over.
    let mut bed = taken_up();
    let late = json!([turn(TURN, "interrupted", Some(START_MS / 1000), json!([]))]);
    bed.answer("thread/resume", opened(MAIN, "idle", Some(late)));
    bed.fact(CodexFact::Closing);
    assert!(!bed.is_asked("turn/interrupt"));
    assert_ends(&mut bed);
}

/// Of the turns missed while the connection was gone it reads no more either.
#[test]
fn the_end_does_not_wait_for_turns_that_were_missed() {
    let mut bed = Bed::open();
    bed.runs("go", BEFORE);
    bed.turn_ended(MAIN, BEFORE, "completed");
    bed.connect();
    let mut answer = opened(
        MAIN,
        "active",
        Some(json!([turn(TURN, "inProgress", None, json!([]))])),
    );
    answer["initialTurnsPage"]["nextCursor"] = json!("older");
    bed.answer("thread/resume", answer);
    assert_eq!(bed.asked("thread/turns/list").1["cursor"], "older");
    bed.fact(CodexFact::Closing);
    assert_eq!(bed.answer("turn/interrupt", json!({}))["turnId"], TURN);
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_ends(&mut bed);
}

#[test]
fn what_is_said_while_the_server_compacts_goes_once_that_is_over() {
    let mut bed = Bed::open_for(cm_chat::conversation::PersonMessages::NextStep);
    let compaction = json!({ "type": "contextCompaction", "id": "compaction-000000" });
    bed.turn_started(MAIN, TURN);
    bed.begins(MAIN, TURN, compaction.clone());
    bed.send("hello");
    assert!(!bed.is_asked("turn/steer") && !bed.is_asked("turn/start"));
    bed.ends(MAIN, TURN, compaction);
    bed.turn_ended(MAIN, TURN, "completed");
    let asked = bed.answer("turn/start", started("turn-0000000000000002"));
    bed.turn_started(MAIN, "turn-0000000000000002");
    let said = person("msg_0000000000000009", &asked);
    bed.whole(MAIN, "turn-0000000000000002", &said);
    assert_eq!(bed.kinds(), ["notice codex_compacted", "user hello"]);
}
