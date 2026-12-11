use cm_proto::{
    CrewAsk, CrewCondition, CrewHandIn, CrewQuestion, CrewQuestionTo, CrewStop, CrewStopReason,
    CrewUrgency, CrewWatchState,
};
use jiff::Timestamp;

use super::*;
use crate::crew::board::view::About;

fn page() -> CrewHandover {
    CrewHandover {
        goal: "oabc12".into(),
        at: Timestamp::UNIX_EPOCH,
        tasks: Vec::new(),
        watches: Vec::new(),
        waits: Vec::new(),
        jobs: Vec::new(),
        asks: Vec::new(),
        answered: Vec::new(),
        merged: Vec::new(),
        notes: Vec::new(),
        planned: None,
    }
}

fn facts(page: CrewHandover) -> Facts {
    Facts {
        page,
        landing: None,
        words: HashMap::new(),
    }
}

fn time(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn task(id: &str, state: CrewTaskState) -> CrewTask {
    let about = About {
        has_card: true,
        is_live: true,
        needs_person: false,
        is_stuck: false,
    };
    let mut view = crate::crew::board::record::tests::task(id).view(about);
    view.state = state;
    view
}

fn question(id: &str, text: &str) -> CrewQuestion {
    CrewQuestion {
        id: id.into(),
        text: text.into(),
        options: Vec::new(),
        to: CrewQuestionTo::Lead,
        at: Timestamp::UNIX_EPOCH,
        command: None,
        kind: None,
        summary: None,
        passed_on: None,
        reminded: None,
        script: None,
    }
}

fn watch(id: &str, task: Option<&str>, note: &str) -> CrewWatch {
    CrewWatch {
        id: id.into(),
        project: "gabc12".into(),
        goal: "oabc12".into(),
        task: task.map(str::to_owned),
        condition: CrewCondition::File {
            path: "/repo/build/done".into(),
        },
        note: Some(note.into()),
        deadline: time("2026-12-07T09:00:00Z"),
        state: CrewWatchState::Pending,
        detail: None,
        at: time("2026-12-07T07:00:00Z"),
        ended_at: None,
    }
}

/// Text `text` is found in, after `from`; where it ends.
fn after(text: &str, from: usize, part: &str) -> usize {
    let found = text[from..].find(part);
    assert!(found.is_some(), "{part:?} after {from} in {text}");
    from + found.unwrap_or_default() + part.len()
}

#[test]
fn nothing_kept_is_nothing_said() {
    assert_eq!(compose(&facts(page())), "");
}

#[test]
fn the_page_says_each_part_newest_first_and_leaves_secrets_out() {
    let key = format!("ghp_{}", "a1".repeat(18));
    let page = CrewHandover {
        watches: vec![CrewWatch {
            condition: CrewCondition::Time {
                at: time("2026-12-07T09:00:00Z"),
            },
            ..watch("w1", None, "look at the deploy")
        }],
        jobs: vec![CrewJob {
            id: "c1.d1".into(),
            project: "gabc12".into(),
            goal: Some("oabc12".into()),
            task: Some("t0002".into()),
            command: format!("GITHUB_TOKEN={key} ./deploy.sh"),
            is_detached: true,
            state: cm_proto::CrewJobState::Running,
            exit_code: None,
            started_at: time("2026-12-07T07:30:00Z"),
            ended_at: None,
            tail: None,
            pid: Some(42),
            log: None,
        }],
        asks: vec![CrewAsk {
            id: "k1".into(),
            goal: "oabc12".into(),
            task: None,
            kind: CrewAskKind::Question,
            text: "Ship it on Friday?".into(),
            options: vec!["Yes".into(), "No".into()],
            recommended: None,
            at: time("2026-12-07T06:00:00Z"),
            urgency: CrewUrgency::Normal,
            due: None,
            reminded: None,
        }],
        answered: vec![
            CrewHandoverAnswer {
                id: "k3".into(),
                kind: CrewAskKind::Question,
                text: "Keep the old API?".into(),
                answer: Some("No".into()),
                at: time("2026-12-07T05:00:00Z"),
            },
            CrewHandoverAnswer {
                id: "k2".into(),
                kind: CrewAskKind::Report,
                text: "Restart the server".into(),
                answer: None,
                at: time("2026-12-07T04:00:00Z"),
            },
        ],
        merged: vec![CrewHandoverMerge {
            task: "t0001".into(),
            title: "Login form".into(),
            member_name: "Codex".into(),
            at: time("2026-12-07T03:00:00Z"),
        }],
        ..page()
    };
    let text = compose(&facts(page));
    let order = [
        "Waiting for the person:\n- you asked with ask_user",
        "You watch (timers too):\n- w1: the time",
        "your note: look at the deploy",
        "Jobs running:\n- c1.d1 (of t0002): `",
        "The person answered today:\n- your question “Keep the old API?”: answered “No”",
        "- a report's line “Restart the server”: dismissed",
        "Merged today:\n- t0001 “Login form” (Codex) at",
    ];
    let mut from = 0;
    for part in order {
        from = after(&text, from, part);
    }
    assert!(!text.contains(&key), "{text}");
}

#[test]
fn a_long_page_is_cut_and_says_how_much_more_there_is() {
    let merged = (0..400)
        .map(|number| CrewHandoverMerge {
            task: format!("t{number:04}"),
            title: "長".repeat(30),
            member_name: "Codex".into(),
            at: Timestamp::UNIX_EPOCH,
        })
        .collect();
    let text = compose(&facts(CrewHandover { merged, ..page() }));
    assert!(text.len() <= MAX_BYTES, "{}", text.len());
    assert!(text.ends_with("more: `tasks` lists them all."), "{text}");
}

/// 09JFB2J1, SRPTGR5E: a new pilot reads what each task asks, came to, stopped on or said last,
/// the hand-ins under way and what members wait for, without reading every task.
#[test]
fn the_page_tells_what_each_task_asks_came_to_and_said_last() {
    let key = format!("ghp_{}", "b2".repeat(18));
    let mut command = task("t0001a", CrewTaskState::Asking);
    command.question = Some(CrewQuestion {
        command: Some(format!("cargo publish\nexport TOKEN={key}")),
        kind: Some(CrewQuestionKind::Command),
        ..question("q2", "To publish the build.")
    });
    let mut asks = task("t0002a", CrewTaskState::Asking);
    asks.question = Some(CrewQuestion {
        options: vec!["Inter".into(), "System".into()],
        ..question("q3", "Which font?")
    });
    let mut done = task("t0003a", CrewTaskState::Done);
    done.summary = Some("Login works; tests pass.".into());
    let mut stopped = task("t0004a", CrewTaskState::Stopped);
    stopped.stop = Some(CrewStop {
        reason: CrewStopReason::Error,
        detail: Some("429 Too Many Requests".into()),
        cause: None,
    });
    let mut queued = task("t0005a", CrewTaskState::Done);
    queued.hand_in = Some(CrewHandIn {
        state: CrewHandInState::Queued,
        id: Some("#12".into()),
        position: Some(2),
        reason: None,
        commit: None,
        merged_commit: None,
        by_hand: false,
        is_released: false,
        at: time("2026-12-07T08:00:00Z"),
        checked_at: None,
        returned: 0,
    });
    let waiting = task("t0006a", CrewTaskState::Waiting);
    let mut words = HashMap::new();
    words.insert("t0003a".to_owned(), "Login works; tests pass.".to_owned());
    words.insert(
        "t0004a".to_owned(),
        format!("{} The API refused me again.", "Retrying. ".repeat(40)),
    );
    let facts = Facts {
        page: CrewHandover {
            tasks: vec![command, asks, done, stopped, queued, waiting],
            waits: vec![watch("w2", Some("t0006a"), "the build writes it")],
            ..page()
        },
        landing: None,
        words,
    };
    let text = compose(&facts);
    let mut from = 0;
    for part in [
        "Tasks that ask:\n- t0001a",
        "\n  command of question q2: `cargo publish ",
        "; why: “To publish the build.”",
        "\n- t0002a",
        "\n  question q3: “Which font?” (options: Inter / System)",
        "Tasks done, not closed:\n- t0003a",
        "\n  conclusion: “Login works; tests pass.”",
        "\n- t0005a",
        "Tasks stopped:\n- t0004a",
        "\n  what it said: “429 Too Many Requests”",
        "\n  its member said last: “…",
        "The API refused me again.”",
        "Tasks waiting:\n- t0006a",
        "Hand-ins under way:\n- t0005a “Do it”: in the project's queue, place 2, its id there #12; since",
        "Members wait:\n- w2 of t0006a: for the file /repo/build/done to appear or change (until",
        "); its note: “the build writes it”",
    ] {
        from = after(&text, from, part);
    }
    assert!(!text.contains(&key), "{text}");
    assert_eq!(
        text.matches("Login works").count(),
        1,
        "what it said last is its conclusion: {text}"
    );
    assert!(!text.contains("more to tell"), "{text}");
}

/// 09JFB2J1: forty-five tasks that ask are all named; what they ask goes as far as room is left,
/// and the rest is to be read.
#[test]
fn details_go_as_far_as_room_is_left_and_say_how_many_more() {
    let tasks: Vec<CrewTask> = (0..45)
        .map(|number| {
            let mut asking = task(&format!("t{number:04x}a"), CrewTaskState::Asking);
            asking.question = Some(CrewQuestion {
                options: vec!["Left way".repeat(8), "Right way".repeat(8)],
                ..question(&format!("q{number}"), &"Which way? ".repeat(30))
            });
            asking
        })
        .collect();
    let words = tasks
        .iter()
        .map(|task| (task.id.clone(), "Here is what I found. ".repeat(20)))
        .collect();
    let text = compose(&Facts {
        page: CrewHandover { tasks, ..page() },
        landing: None,
        words,
    });
    assert!(text.len() <= MAX_BYTES, "{}", text.len());
    for number in 0..45 {
        assert!(
            text.contains(&format!("\n- t{number:04x}a “")),
            "{number}: {text}"
        );
    }
    let told = text.matches("\n  question q").count();
    assert!(told > 0 && told < 45, "{told}: {text}");
    assert!(text.contains("\n  question q0: “Which way?"), "{text}");
    assert!(!text.contains("\n  question q44: "), "{text}");
    let said = text.matches("\n  its member said last: ").count();
    assert!(said <= told, "{said} {told}");
    let more = format!(
        "…{} more have more to tell: `read` them, up to 10 in one call.",
        45 - said
    );
    assert!(text.ends_with(&more), "{told} {said} {text}");
}
