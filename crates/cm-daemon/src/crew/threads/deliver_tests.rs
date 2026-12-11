//! Every cell of 〈送達〉's table, and the digest a task has.

use std::sync::Arc;

use cm_proto::{CrewCondition, CrewPostKind as Kind, CrewTaskState as State, TeamMemberRef};
use cm_store::CrewPostRecord;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::board::{Hold, Run};
use crate::crew::threads::DIGEST_HEADER;
use crate::crew::workers::SignIn;

const KINDS: [Kind; 5] = [
    Kind::Question,
    Kind::Answer,
    Kind::Decision,
    Kind::Warning,
    Kind::System,
];

fn run(is_in_turn: bool) -> Run {
    Run {
        id: 1,
        input: tokio::sync::mpsc::channel(1).0,
        began: tokio::time::Instant::now(),
        sign_in: SignIn::from(&TeamMemberRef::Agent("a0001".into())),
        is_started: true,
        is_accepted: true,
        session: None,
        is_in_turn,
        is_ending: false,
        is_replaced: false,
        is_watched: false,
        settled: None,
        chat: None,
        host: None,
        poke: Arc::default(),
    }
}

fn in_state(state: State) -> Task {
    let mut task = task("tbbbbb");
    task.state = state;
    task.started_at = Some(Timestamp::UNIX_EPOCH);
    task
}

fn waiting_for(reason: &str) -> Task {
    let mut task = in_state(State::Waiting);
    task.live.wait = Some(serde_json::from_value(json!({"reason": reason})).unwrap());
    task
}

fn held(when: ReadWhen) -> Placement {
    Placement::Digest {
        stage: Stage::Held,
        when,
    }
}

fn later(when: ReadWhen) -> Placement {
    Placement::Digest {
        stage: Stage::Later,
        when,
    }
}

/// Where each kind goes, a member asking.
fn row(task: &Task, is_live: bool) -> Vec<Placement> {
    KINDS
        .iter()
        .map(|kind| place(task, *kind, *kind == Kind::Question, false, is_live, false))
        .collect()
}

#[test]
fn a_working_task_reads_at_its_next_step_or_as_its_turn_ends() {
    let mut working = in_state(State::Working);
    working.live.run = Some(run(true));
    assert_eq!(row(&working, true), vec![held(ReadWhen::NextStep); 5]);
    assert_eq!(row(&working, false), vec![held(ReadWhen::TurnEnd); 5]);
    working.live.run = Some(run(false));
    assert_eq!(row(&working, false), vec![held(ReadWhen::NextStep); 5]);
    working.live.run = None;
    assert_eq!(row(&working, true), vec![held(ReadWhen::AtStart); 5]);
}

#[test]
fn one_that_waits_for_the_answer_goes_on_with_it_and_reads_the_rest_when_it_wakes() {
    let mut waiting = waiting_for("condition");
    waiting.live.hold = Some(Hold {
        watch: "w1".into(),
        condition: CrewCondition::Answer {
            thread: "hthread".into(),
            from: Some("taaaaa".into()),
        },
        deadline: Timestamp::UNIX_EPOCH,
    });
    assert!(awaits(&waiting, "hthread"));
    assert!(!awaits(&waiting, "hother"));
    assert_eq!(
        place(&waiting, Kind::Answer, false, true, false, false),
        Placement::WakesWait
    );
    assert_eq!(
        place(&waiting, Kind::Answer, false, false, false, false),
        held(ReadWhen::AtStart),
        "another thread's answer"
    );
    assert_eq!(
        place(&waiting, Kind::Decision, false, true, false, false),
        Placement::WakesWait,
        "a decision in its thread answers it too"
    );
    for kind in [Kind::Question, Kind::Warning, Kind::System] {
        assert_eq!(
            place(&waiting, kind, kind == Kind::Question, true, false, false),
            held(ReadWhen::AtStart),
            "{kind:?}"
        );
    }
}

#[test]
fn one_that_waits_having_started_reads_everything_at_its_start() {
    for reason in ["seat", "memory", "capacity", "quota", "chats", "condition"] {
        assert_eq!(
            row(&waiting_for(reason), false),
            vec![held(ReadWhen::AtStart); 5],
            "{reason}"
        );
    }
}

#[test]
fn questions_to_one_that_cannot_answer_go_to_the_pilot() {
    let mut never = in_state(State::Waiting);
    never.started_at = None;
    let tasks = [
        ("never started", never),
        ("dependency", waiting_for("dependency")),
        ("resting", waiting_for("resting")),
        ("paused", waiting_for("paused")),
    ];
    for (name, task) in tasks {
        let mut expected = vec![held(ReadWhen::AtStart); 5];
        expected[0] = Placement::PassUp { can_wake: false };
        assert_eq!(row(&task, false), expected, "{name}");
        // The pilot's or the person's own question waits for its start.
        assert_eq!(
            place(&task, Kind::Question, false, false, false, false),
            held(ReadWhen::AtStart),
            "{name}"
        );
    }
    assert_eq!(
        place(
            &waiting_for("seat"),
            Kind::Question,
            true,
            false,
            false,
            true
        ),
        Placement::PassUp { can_wake: false },
        "an unavailable worker"
    );
}

#[test]
fn one_that_asks_reads_after_its_answer() {
    assert_eq!(
        row(&in_state(State::Asking), true),
        vec![later(ReadWhen::AfterItsAnswer); 5]
    );
}

#[test]
fn one_that_is_done_stopped_or_being_merged_keeps_it_for_later_and_its_questions_go_up() {
    let mut closing = in_state(State::Done);
    closing.live.is_closing = true;
    let mut working_closing = in_state(State::Working);
    working_closing.live.is_closing = true;
    for (name, task, can_wake) in [
        ("done", in_state(State::Done), true),
        ("stopped", in_state(State::Stopped), true),
        // Being merged or closed, it never goes on: it is no task to wake.
        ("merging", closing, false),
        ("closing while it works", working_closing, false),
    ] {
        let mut expected = vec![later(ReadWhen::Later); 5];
        expected[0] = Placement::PassUp { can_wake };
        assert_eq!(row(&task, true), expected, "{name}");
        assert_eq!(
            place(&task, Kind::Question, false, false, true, false),
            later(ReadWhen::Later),
            "the pilot's question to {name}"
        );
    }
}

#[test]
fn a_closed_task_gets_nothing() {
    assert_eq!(
        row(&in_state(State::Closed), true),
        vec![Placement::NotSent; 5]
    );
}

fn post(id: &str, kind: &str, text: &str) -> CrewPostRecord {
    CrewPostRecord {
        seq: 1,
        id: id.into(),
        thread: format!("h{id}"),
        goal: "oaaaaa".into(),
        kind: kind.into(),
        author: "task".into(),
        author_task: Some("taaaaa".into()),
        author_member: None,
        author_name: Some("Back".into()),
        is_to_all: false,
        paths: "[]".into(),
        text: text.into(),
        fact: None,
        due_at: None,
        due_left: None,
        created_at: Timestamp::UNIX_EPOCH,
        from_text: false,
    }
}

fn digests(task: &Task) -> usize {
    task.live
        .unread
        .iter()
        .filter(|unread| unread.board.is_some())
        .count()
}

#[test]
fn posts_join_one_digest_after_the_other_messages_and_block_only_when_they_must() {
    let mut task = in_state(State::Working);
    join_digest(&mut task, &post("p1", "warning", "API changed"), "Back");
    assert!(!task.has_unread(), "a warning does not hold up a merge");
    assert!(!task.blocks_settling(), "nor a report");
    task.push_message(Unread {
        id: "s1".into(),
        from: cm_proto::CrewSpeaker::Lead,
        text: "from the pilot".into(),
        has_images: false,
        stage: Stage::Held,
        board: None,
    });
    assert_eq!(digests(&task), 1);
    join_digest(&mut task, &post("p2", "question", "Which field?"), "Back");
    join_digest(&mut task, &post("p2", "question", "Which field?"), "Back");
    assert_eq!(digests(&task), 1, "new posts join the digest that waits");
    let digest = task.live.unread.last().unwrap();
    assert_eq!(digest.board.as_ref().unwrap().posts.len(), 2);
    assert!(digest.text.starts_with(DIGEST_HEADER));
    assert!(digest.text.contains("API changed") && digest.text.contains("Which field?"));
    assert!(
        task.has_unread() && task.blocks_settling(),
        "a question does"
    );

    // The pilot's words that come later still come first.
    task.push_message(Unread {
        id: "s2".into(),
        from: cm_proto::CrewSpeaker::You,
        text: "from you".into(),
        has_images: false,
        stage: Stage::Held,
        board: None,
    });
    let order: Vec<&str> = task
        .live
        .unread
        .iter()
        .map(|unread| unread.id.as_str())
        .collect();
    assert_eq!(&order[..2], ["s1", "s2"]);

    // Given to its run, the next posts make a new digest.
    task.live.unread.last_mut().unwrap().stage = Stage::Sent;
    join_digest(&mut task, &post("p3", "warning", "Also this"), "Back");
    assert_eq!(digests(&task), 2);
    assert!(leave_digest(&mut task, &["p3".into()]));
    assert_eq!(digests(&task), 1, "an empty digest goes");
}

#[test]
fn a_digest_of_one_that_stops_waits_until_it_goes_on() {
    let mut task = in_state(State::Working);
    join_digest(&mut task, &post("p1", "warning", "API changed"), "Back");
    task.apply(
        crate::crew::board::state::Event::Report(cm_proto::CrewOutcome::Succeeded),
        Timestamp::now(),
    )
    .unwrap();
    assert_eq!(task.live.unread[0].stage, Stage::Later);
    assert!(!task.has_unread() && !task.blocks_settling());
    join_digest(&mut task, &post("p2", "decision", "Use email"), "Back");
    assert_eq!(
        task.live.unread[0].stage,
        Stage::Later,
        "it stays for later"
    );
    assert!(
        !task.has_unread(),
        "kept for later, a decision does not hold up a merge"
    );
    task.apply(crate::crew::board::state::Event::Wait, Timestamp::now())
        .unwrap();
    assert_eq!(
        task.live.unread[0].stage,
        Stage::Held,
        "read once it goes on"
    );
    assert!(task.blocks_settling());
}

#[test]
fn a_digest_never_grows_past_its_cap_and_says_how_many_more_wait() {
    let mut task = in_state(State::Working);
    let long = "x".repeat(1900);
    for number in 0..40 {
        let kind = if number == 39 { "question" } else { "warning" };
        join_digest(
            &mut task,
            &post(&format!("p{number:02}"), kind, &long),
            "Back",
        );
    }
    assert_eq!(digests(&task), 1);
    let digest = task.live.unread.last().unwrap();
    let board = digest.board.as_ref().unwrap();
    assert!(digest.text.len() <= 24 * 1024, "{}", digest.text.len());
    assert!(!board.more.is_empty());
    assert_eq!(board.posts.len() + board.more.len(), 40);
    assert!(digest.text.ends_with(&format!(
        "{} more posts for you are on the board: board (op read) gives them.",
        board.more.len()
    )));
    assert!(board.blocks, "the question past the cap still holds it up");

    // Read on the board, the question no longer holds the digest up: warnings never do.
    let questions = vec!["p39".to_owned()];
    assert!(leave_digest(&mut task, &questions));
    let board = task.live.unread.last().unwrap().board.as_ref().unwrap();
    assert!(!board.blocks);
    assert!(!task.blocks_settling() && !task.has_unread());
}
