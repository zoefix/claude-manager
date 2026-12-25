//! What the model asks in passing: it works on, and the person answers it when they like, or
//! never.

mod codex_bed;

use cm_chat::codex::CodexFact;
use cm_chat::conversation::{CommandOutcome, CommandRefused, PersonMessages};
use cm_chat_proto::limits::MAX_QUEUE;
use cm_chat_proto::{
    CannotSend, Capability, CardAnswer, CardState, ChatCommandResult, ConversationState,
    QuestionAnswer, ViewerKind,
};
use codex_bed::past::{over, said, turn};
use codex_bed::{Bed, MAIN, START_MS, person, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";
const ASKED: &str = "call-000000000000001";
const WORDS: &str = "Which colour?\n- Blue\n- Red\n\nWhat is it called?";
/// Red it is, and its name is Ada, as the official app says so.
const REPLY: &str = concat!(
    "<send_user_message_question_reply>[",
    r#"{"questionItemId":"call-000000000000001","question":"Which colour?","answer":"Red"},"#,
    r#"{"questionItemId":"call-000000000000001","question":"What is it called?","answer":"Ada"}"#,
    "]</send_user_message_question_reply>",
);
/// The same as people read it.
const SHOWN: &str = "Which colour?\nRed\n\nWhat is it called?\nAda";
const ENDED: Option<i64> = Some(START_MS / 1000 - 50);

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn asks(text: &str, questions: &Value) -> Value {
    json!({
        "type": "agentMessage",
        "id": ASKED,
        "text": text,
        "phase": "final_answer",
        "delivery": "async",
        "questions": questions,
    })
}

fn asks_both() -> Value {
    let colour = json!({ "title": "Which colour?", "options": ["Blue", "Red"] });
    let name = json!({ "title": "What is it called?", "options": null });
    asks(WORDS, &json!([colour, name]))
}

/// A turn that asked, and goes on.
fn asking() -> Bed {
    let mut bed = Bed::open();
    bed.runs("make a page", TURN);
    bed.whole(MAIN, TURN, &asks_both());
    bed
}

/// The turn is over, and the card is there still.
fn asked() -> Bed {
    let mut bed = asking();
    bed.turn_ended(MAIN, TURN, "completed");
    assert_waits(&bed);
    bed
}

fn assert_waits(bed: &Bed) {
    assert_eq!(bed.card_states(), [CardState::Pending]);
    assert!(bed.queue().is_empty());
}

fn answering(answers: Value) -> Value {
    let answer = json!({ "kind": "question", "answers": answers });
    json!({ "kind": "answer", "card": ASKED, "answer": answer })
}

fn red_ada() -> Value {
    answering(json!([{ "labels": ["Red"] }, { "labels": [], "other": "Ada" }]))
}

fn put_away() -> Value {
    let answer = json!({ "kind": "question", "answers": [], "isSkipped": true });
    json!({ "kind": "answer", "card": ASKED, "answer": answer })
}

fn act(bed: &mut Bed, action: Value) {
    let outcome = bed.act(action);
    assert_done(&outcome);
}

fn assert_done(outcome: &CommandOutcome) {
    let is_done = matches!(outcome, Ok(ChatCommandResult::Done));
    assert!(is_done, "{outcome:?}");
}

/// Its card says who answered, and what.
#[track_caller]
fn assert_answered(bed: &Bed, whose: ViewerKind) {
    let states = bed.card_states();
    let [CardState::Answered { answer, by, .. }] = states.as_slice() else {
        panic!("{states:?}");
    };
    let red = QuestionAnswer {
        labels: vec!["Red".to_owned()],
        other: None,
    };
    let ada = QuestionAnswer {
        labels: Vec::new(),
        other: Some("Ada".to_owned()),
    };
    let expected = CardAnswer::Question {
        answers: vec![red, ada],
        is_skipped: false,
    };
    assert_eq!((answer, *by), (&expected, whose));
}

fn says(words: &str) -> Value {
    json!([{ "type": "text", "text": words }])
}

/// The turn that asked as the history has it, with `more` in it after that.
fn past(more: Option<Value>) -> Value {
    let message = format!("item-of-{TURN}-0000");
    let mut items = vec![said(&message, "key-1", "make a page"), over(asks_both())];
    items.extend(more);
    turn(TURN, "completed", ENDED, Value::Array(items))
}

fn past_next(key: &str, message: &str) -> Value {
    let items = json!([said("item-0000000000000002", key, message)]);
    turn(NEXT, "completed", ENDED, items)
}

#[test]
fn nothing_waits_for_an_answer_to_what_is_asked_in_passing() {
    let mut bed = asking();
    assert_waits(&bed);
    assert_eq!(bed.kinds(), ["user make a page", "card waits"]);
    assert_eq!(bed.state(), ConversationState::Replying);
    let (id, card) = bed.cards().remove(0);
    assert_eq!(id, ASKED);
    assert!(card.ask.is_in_passing());

    bed.whole(MAIN, TURN, &words("msg_0000000000000001", "I go on"));
    bed.turn_ended(MAIN, TURN, "completed");
    let shown = ["user make a page", "card waits", "says I go on", "end done"];
    assert_eq!(bed.kinds(), shown);
    assert_eq!(bed.state(), ConversationState::Idle);
    bed.wait(60_000);
    assert!(bed.has_nothing_to_send());
}

/// The parent of a sub-session follows what that says, and no cards.
#[test]
fn the_questions_are_told_as_words_first() {
    let told = asking().told();
    let words = format!("says {WORDS}");
    assert!(
        told.ends_with(&[words, "card waits".to_owned()]),
        "{told:?}"
    );
}

#[test]
fn an_answer_goes_to_the_model_while_it_works() {
    let mut bed = asking();
    act(&mut bed, red_ada());
    assert_answered(&bed, ViewerKind::Desktop);
    let sent = bed.answer("turn/steer", json!({ "turnId": TURN }));
    assert_eq!(sent["input"], says(REPLY));
    assert_eq!(sent["expectedTurnId"], TURN);
    assert_eq!(bed.queue(), [(SHOWN.to_owned(), false)]);

    bed.whole(MAIN, TURN, &person("item-0000000000000002", &sent));
    assert!(bed.queue().is_empty());
    let user = format!("user {SHOWN}");
    assert_eq!(bed.kinds(), ["user make a page", "card answered", &user]);
    assert_answered(&bed, ViewerKind::Desktop);
}

#[test]
fn an_answer_begins_a_turn_where_none_runs() {
    let mut bed = asked();
    act(&mut bed, red_ada());
    assert_eq!(bed.state(), ConversationState::Replying);
    let sent = bed.answer("turn/start", started(NEXT));
    assert_eq!(sent["input"], says(REPLY));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &sent));
    let user = format!("user {SHOWN}");
    let shown = ["user make a page", "card answered", "end done", &user];
    assert_eq!(bed.kinds(), shown);
    assert_answered(&bed, ViewerKind::Desktop);

    let again = bed.act(red_ada());
    let is_told = matches!(again, Ok(ChatCommandResult::AlreadyAnswered { .. }));
    assert!(is_told, "{again:?}");
    assert!(!bed.is_asked("turn/steer"));
}

/// Whatever else is in its message, the server takes that for one of another kind.
#[test]
fn an_answer_goes_before_what_waits_and_alone() {
    let mut bed = asking();
    bed.send("then test it");
    bed.send("and ship it");
    act(&mut bed, red_ada());
    assert_eq!(bed.queue()[0], ("then test it".to_owned(), false));
    // The turn takes nothing more.
    bed.refuse("turn/steer", "no active turn to steer");
    let waiting: Vec<String> = bed.queue().into_iter().map(|(words, _)| words).collect();
    assert_eq!(waiting, [SHOWN, "then test it", "and ship it"]);
    bed.turn_ended(MAIN, TURN, "completed");

    let sent = bed.answer("turn/start", started(NEXT));
    assert_eq!(sent["input"], says(REPLY));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &sent));
    bed.turn_ended(MAIN, NEXT, "completed");
    let (_, sent) = bed.asked("turn/start");
    assert_eq!(sent["input"], says("then test it\n\nand ship it"));
    assert_answered(&bed, ViewerKind::Desktop);
}

#[test]
fn an_answer_given_without_a_connection_goes_once_there_is_one() {
    let mut bed = asked();
    bed.hear(json!({ "type": "closed" }));
    act(&mut bed, red_ada());
    assert_answered(&bed, ViewerKind::Desktop);
    assert_eq!(bed.queue(), [(SHOWN.to_owned(), false)]);
    bed.come_back("idle", json!([past(None)]));
    let (_, sent) = bed.asked("turn/start");
    assert_eq!(sent["input"], says(REPLY));
    assert_answered(&bed, ViewerKind::Desktop);
}

#[test]
fn an_answer_taken_back_before_it_went_is_asked_for_again() {
    let mut bed = asked();
    bed.hear(json!({ "type": "closed" }));
    act(&mut bed, red_ada());
    let entry = bed.viewer().queue[0].id.clone();
    let outcome = bed.act(json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true }));
    let Ok(ChatCommandResult::Withdrawn { text, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(text, SHOWN);
    assert_waits(&bed);
    act(&mut bed, red_ada());
    assert_answered(&bed, ViewerKind::Desktop);
}

#[test]
fn whatever_else_is_said_next_leaves_the_questions_as_they_were_said() {
    for is_ours in [true, false] {
        let mut bed = asked();
        let next = if is_ours {
            bed.send("make it red");
            assert_eq!(bed.card_states(), [CardState::Pending]);
            let sent = bed.answer("turn/start", started(NEXT));
            person("item-0000000000000002", &sent)
        } else {
            said("item-0000000000000002", "theirs", "make it red")
        };
        bed.turn_started(MAIN, NEXT);
        bed.whole(MAIN, NEXT, &next);
        let words = format!("says {WORDS}");
        let shown = ["user make a page", &words, "end done", "user make it red"];
        assert_eq!(bed.kinds(), shown);
        let late = bed.act(red_ada());
        assert!(matches!(late, Err(CommandRefused::NoCard)), "{late:?}");
    }
}

/// It waited for the turn's end, or was given to the turn, and is read once the questions are
/// there.
#[test]
fn what_the_person_wrote_before_leaves_the_card() {
    for when in [PersonMessages::AfterTurn, PersonMessages::NextStep] {
        let mut bed = Bed::open_for(when);
        bed.runs("make a page", TURN);
        bed.send("then test it");
        let (turn, sent) = if when == PersonMessages::NextStep {
            let sent = bed.answer("turn/steer", json!({ "turnId": TURN }));
            bed.whole(MAIN, TURN, &asks_both());
            (TURN, sent)
        } else {
            bed.whole(MAIN, TURN, &asks_both());
            bed.turn_ended(MAIN, TURN, "completed");
            let sent = bed.answer("turn/start", started(NEXT));
            bed.turn_started(MAIN, NEXT);
            (NEXT, sent)
        };
        assert_eq!(sent["input"], says("then test it"));
        bed.whole(MAIN, turn, &person("item-0000000000000002", &sent));
        assert_waits(&bed);
        bed.turn_ended(MAIN, turn, "completed");

        // What they say from now on goes past the questions.
        bed.runs("never mind", "turn-0000000000000003");
        assert!(bed.cards().is_empty());
    }
}

/// One message is made of what was written before and after: they have gone on.
#[test]
fn what_goes_along_with_an_older_message_counts_as_well() {
    let mut bed = Bed::open();
    bed.runs("make a page", TURN);
    bed.send("then test it");
    bed.whole(MAIN, TURN, &asks_both());
    bed.send("make it red");
    bed.turn_ended(MAIN, TURN, "completed");
    let sent = bed.answer("turn/start", started(NEXT));
    assert_eq!(sent["input"], says("then test it\n\nmake it red"));
    assert_eq!(bed.card_states(), [CardState::Pending]);
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &sent));
    assert!(bed.cards().is_empty());
}

/// The app itself passes on what a sub-session says, or a teammate.
#[test]
fn what_is_not_the_persons_leaves_the_card() {
    for words in ["[Sub-session update]\n\nIt is done.", "The task is done."] {
        let mut bed = asking();
        bed.next_step(words);
        let sent = bed.answer("turn/steer", json!({ "turnId": TURN }));
        bed.whole(MAIN, TURN, &person("item-0000000000000002", &sent));
        assert_eq!(bed.card_states(), [CardState::Pending]);
    }
}

#[test]
fn an_answer_given_elsewhere_is_one_here_too() {
    let mut bed = asked();
    bed.turn_started(MAIN, NEXT);
    let theirs = said("item-0000000000000002", "theirs", REPLY);
    bed.whole(MAIN, NEXT, &theirs);
    let user = format!("user {SHOWN}");
    let shown = ["user make a page", "card answered", "end done", &user];
    assert_eq!(bed.kinds(), shown);
    assert_answered(&bed, ViewerKind::Unknown);

    let mut bed = asked();
    bed.come_back("idle", json!([past_next("theirs", REPLY), past(None)]));
    let mut kinds = bed.kinds();
    assert_eq!(kinds.pop().as_deref(), Some("end done"));
    assert_eq!(kinds, shown);
    assert_answered(&bed, ViewerKind::Unknown);
}

#[test]
fn a_card_put_away_stays_away() {
    let mut bed = asked();
    act(&mut bed, put_away());
    let words = format!("says {WORDS}");
    let shown = ["user make a page", &words, "end done"];
    assert_eq!(bed.kinds(), shown);
    assert!(bed.has_nothing_to_send() && bed.queue().is_empty());
    bed.come_back("idle", json!([past(None)]));
    assert_eq!(bed.kinds(), shown);
}

#[test]
fn a_stop_leaves_the_card() {
    let mut bed = asking();
    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(bed.card_states(), [CardState::Pending]);
    act(&mut bed, red_ada());
    assert_answered(&bed, ViewerKind::Desktop);
}

#[test]
fn the_card_outlives_the_connection() {
    // The turn's end was not heard the second time.
    for mut bed in [asked(), asking()] {
        bed.come_back("idle", json!([past(None)]));
        assert_waits(&bed);
        assert_eq!(bed.kinds(), ["user make a page", "card waits", "end done"]);
        act(&mut bed, red_ada());
        let (_, sent) = bed.asked("turn/start");
        assert_eq!(sent["input"], says(REPLY));
    }
}

#[test]
fn the_next_engine_asks_what_nobody_answered() {
    let bed = Bed::resumed("idle", json!([past(None)]));
    assert_waits(&bed);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert_eq!(bed.kinds(), ["user make a page", "card waits", "end done"]);

    let bed = Bed::resumed("idle", json!([past_next("key-2", "red"), past(None)]));
    assert!(bed.cards().is_empty());
    let bed = Bed::resumed("idle", json!([past_next("key-2", REPLY), past(None)]));
    assert_answered(&bed, ViewerKind::Unknown);
    let answer = over(said("item-0000000000000002", "key-2", REPLY));
    let bed = Bed::resumed("idle", json!([past(Some(answer))]));
    assert_answered(&bed, ViewerKind::Unknown);
}

/// What waits is kept as it goes to the server, and read as what was said.
#[test]
fn the_next_engine_sends_an_answer_that_did_not_go() {
    let mut bed = asked();
    bed.hear(json!({ "type": "closed" }));
    bed.send("then test it");
    act(&mut bed, red_ada());
    let read: Vec<String> = bed
        .conversation
        .untaken()
        .into_iter()
        .map(|one| one.text)
        .collect();
    assert_eq!(read, [SHOWN, "then test it"]);

    let mut next = bed.next_engine();
    next.come_back("idle", json!([past(None)]));
    assert_answered(&next, ViewerKind::Unknown);
    let sent = next.answer("turn/start", started(NEXT));
    assert_eq!(sent["input"], says(REPLY));
    assert_eq!(next.queue(), [("then test it".to_owned(), false)]);
}

/// The server has the answer, and nobody heard so: it is not given twice.
#[test]
fn an_answer_the_server_has_is_not_given_again() {
    let mut bed = asked();
    act(&mut bed, red_ada());
    let (_, sent) = bed.asked("turn/start");
    let key = sent["clientUserMessageId"]
        .as_str()
        .expect("a key")
        .to_owned();
    bed.come_back("idle", json!([past_next(&key, REPLY), past(None)]));
    assert_answered(&bed, ViewerKind::Desktop);
    bed.wait(60_000);
    assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
}

#[test]
fn the_end_of_the_conversation_leaves_the_questions_as_they_were_said() {
    let mut bed = asked();
    bed.fact(CodexFact::Closing);
    bed.fact(CodexFact::RelayExited);
    let words = format!("says {WORDS}");
    assert_eq!(bed.kinds(), ["user make a page", &words, "end done"]);
}

#[test]
fn an_answer_that_does_not_fit_is_refused() {
    let mut bed = asked();
    let allow = json!({ "kind": "permission", "decision": "allow" });
    for action in [
        answering(json!([{ "labels": ["Red"] }])),
        answering(json!([{ "labels": ["Green"] }, { "labels": [], "other": "Ada" }])),
        answering(json!([{ "labels": ["Red", "Blue"] }, { "labels": [], "other": "Ada" }])),
        json!({ "kind": "answer", "card": ASKED, "answer": allow }),
    ] {
        let outcome = bed.act(action);
        let is_refused = matches!(outcome, Err(CommandRefused::AnswerMismatch));
        assert!(is_refused, "{outcome:?}");
    }
    assert_waits(&bed);
    assert!(bed.has_nothing_to_send());
}

#[test]
fn an_answer_there_is_no_room_for_leaves_the_card() {
    let mut bed = asking();
    for n in 0..MAX_QUEUE {
        bed.send(&format!("more {n}"));
    }
    let outcome = bed.act(red_ada());
    let is_refused = matches!(outcome, Err(CommandRefused::Busy(CannotSend::QueueFull)));
    assert!(is_refused, "{outcome:?}");
    assert_eq!(bed.card_states(), [CardState::Pending]);
}

/// A phone shows two to four options, and has no box of its own words for a card without any. One
/// that knows of Codex shows what there is, and that box.
#[test]
fn a_phone_answers_what_it_can_show() {
    let mut bed = asked();
    let outcome = bed.act_on_the_phone(red_ada());
    let is_refused = matches!(outcome, Err(CommandRefused::DesktopOnly));
    assert!(is_refused, "{outcome:?}");
    assert_waits(&bed);

    assert_done(&bed.act_on_a_phone_given(&[Capability::Codex], red_ada()));
    let (_, sent) = bed.asked("turn/start");
    assert_eq!(sent["input"][0]["text"], REPLY);
    assert_answered(&bed, ViewerKind::Phone);

    let mut bed = Bed::open();
    bed.runs("make a page", TURN);
    let question = json!({ "title": "Go on?", "options": ["Yes", "No"] });
    bed.whole(MAIN, TURN, &asks("Go on?\n- Yes\n- No", &json!([question])));
    assert_waits(&bed);
    let outcome = bed.act_on_the_phone(answering(json!([{ "labels": ["Yes"] }])));
    assert_done(&outcome);
    let (_, sent) = bed.asked("turn/steer");
    let words = sent["input"][0]["text"].as_str().expect("words");
    assert!(words.contains(r#""answer":"Yes""#), "{words}");
}
