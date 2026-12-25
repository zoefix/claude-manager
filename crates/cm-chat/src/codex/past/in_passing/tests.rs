use cm_chat_proto::{CardAnswer, CardState, ItemBody, QuestionAnswer, Timestamp, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::codex::in_passing::Questions;
use crate::codex::past::tests::{answered, said, time, told, turn, with};
use crate::codex::past::{PastTurn, items, turns_of};

const ROW: &str = "q1@t1";
const WORDS: &str = "Go on?\n- Yes\n- No";
const REPLY: &str = concat!(
    "<send_user_message_question_reply>",
    r#"[{"questionItemId":"q1","question":"Go on?","answer":"Yes"}]"#,
    "</send_user_message_question_reply>",
);

fn asks(after: i64) -> Value {
    let questions = json!([{ "title": "Go on?", "options": ["Yes", "No"] }]);
    let asks = json!({
        "phase": "final_answer",
        "delivery": "async",
        "questions": questions,
    });
    with(answered("q1", WORDS, after), asks)
}

/// A turn that asked, with `more` in it after that.
fn asking(more: &[Value]) -> Value {
    let goes_on = answered("m1", "I go on.", 20);
    let mut items = vec![said("u1", "make a page", 0), asks(10), goes_on];
    items.extend_from_slice(more);
    turn("t1", "completed", &items)
}

/// The turn after it, which `message` opened.
fn next(message: &str) -> Value {
    let done = answered("m2", "Done.", 1_010);
    turn("t2", "completed", &[said("u2", message, 1_000), done])
}

fn body(turns: &[PastTurn]) -> &ItemBody {
    let mut rows = turns.iter().flat_map(|turn| &turn.rows);
    &rows.find(|row| row.id == ROW).expect("what was asked").body
}

/// The state of the card the page shows.
#[track_caller]
fn state(turns: &[PastTurn]) -> &CardState {
    match body(turns) {
        ItemBody::Card(card) if card.ask.is_in_passing() => &card.state,
        other => panic!("{other:?}"),
    }
}

/// What the conversation that is taken up with `turns` shows of it.
fn taken_up(turns: &[PastTurn]) -> ItemBody {
    let asked = turns.iter().flat_map(|turn| turn.asked.clone()).collect();
    let mut changed = Questions::default().read_again(asked);
    assert_eq!(changed.len(), 1);
    let (row, body) = changed.remove(0);
    assert_eq!(row, ROW);
    body
}

fn yes(at: Timestamp) -> CardState {
    let answer = QuestionAnswer {
        labels: vec!["Yes".to_owned()],
        other: None,
    };
    CardState::Answered {
        answer: CardAnswer::Question {
            answers: vec![answer],
            is_skipped: false,
        },
        by: ViewerKind::Unknown,
        at,
        viewer: None,
        label: None,
    }
}

fn words() -> ItemBody {
    ItemBody::Assistant {
        text: WORDS.to_owned(),
        text_total: None,
        is_streaming: false,
    }
}

#[test]
fn what_was_asked_in_passing_was_answered_by_the_message_that_says_so() {
    let turns = turns_of(&[asking(&[]), next(REPLY)]);
    assert_eq!(state(&turns), &yes(time(1_000)));
    assert_eq!(
        told(&turns[1].rows),
        ["user: Yes", "assistant: Done.", "end: Done"]
    );

    // The model may have read it while it went on.
    let turns = turns_of(&[asking(&[said("u2", REPLY, 30)]), next("and test it")]);
    assert_eq!(state(&turns), &yes(time(30)));
    assert_eq!(&taken_up(&turns), body(&turns));

    // A turn's items may have no times: then it was as that began.
    let untimed = with(said("u2", REPLY, 0), json!({ "startedAtMs": null }));
    let turns = turns_of(&[asking(&[]), turn("t2", "completed", &[untimed])]);
    assert_eq!(state(&turns), &yes(time(0)));
}

#[test]
fn whatever_else_was_said_next_leaves_a_question_as_it_was_said() {
    let turns = turns_of(&[asking(&[]), next("make it red")]);
    assert_eq!(body(&turns), &words());
    assert_eq!(taken_up(&turns), words());
    // Another app may answer it even then.
    let late = with(next(REPLY), json!({ "id": "t3", "rootTurnId": "t3" }));
    let turns = turns_of(&[asking(&[]), next("make it red"), late]);
    assert_eq!(state(&turns), &yes(time(1_000)));
}

/// To look at the past is not to be asked: only the conversation that is taken up asks again.
#[test]
fn a_question_nothing_was_said_after_is_open() {
    let report = next("[Sub-session update]\n\nIt is done.");
    let stopped = turn("t2", "interrupted", &[]);
    for turns in [
        vec![asking(&[])],
        vec![asking(&[]), report],
        vec![asking(&[]), stopped],
    ] {
        let shown = items(&turns).into_iter().find(|item| item.id == ROW);
        assert_eq!(shown.expect("what was asked").body, words());
        let turns = turns_of(&turns);
        assert_eq!(body(&turns), &words());
        let ItemBody::Card(card) = taken_up(&turns) else {
            panic!("not asked again");
        };
        assert_eq!(card.state, CardState::Pending);
        assert!(!card.is_waited_for());
    }
}

/// The page may begin after the question, or end before the answer.
#[test]
fn an_answer_reads_as_plain_words_without_its_question() {
    let turns = turns_of(&[next(REPLY)]);
    assert_eq!(told(&turns[0].rows)[0], "user: Yes");
    assert!(turns[0].asked.is_empty());
}
