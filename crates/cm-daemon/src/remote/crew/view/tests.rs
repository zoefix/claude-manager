//! Everything a phone reads of 協作, from things that hold what it must not see: no path of this
//! computer, worktree, host, address or link is left in any of it.

use std::path::PathBuf;

use cm_proto::TeamActor::{Lead, User};
use cm_proto::{TeamJobEvent, TeamJobEvents, TeamJobItem, TeamTranscript};
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde_json::json;

use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;
use crate::remote::testing::leaky::leaks;

async fn viewing() -> (Fixture, View) {
    let fixture = fixture().await;
    let view = View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2: true,
        crew3: false,
        crew4: false,
        codex: false,
    };
    (fixture, view)
}

#[track_caller]
fn is_kept<T: Serialize>(shown: &T) -> String {
    let text = serde_json::to_string(shown).expect("JSON");
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(!text.contains("/Users/"), "{text}");
    text
}

#[tokio::test]
async fn nothing_a_phone_reads_names_a_place_of_this_computer() {
    let (_fixture, view) = viewing().await;
    let task = is_kept(&view.task(&sample::task("t1a2b3", "asking", "you")));
    assert!(task.contains(r#""text":"Keep a.rs?""#), "{task}");
    assert!(task.contains(r#""title":"Edit a.rs""#), "{task}");
    assert!(task.contains("z•••@example.com is not signed in"), "{task}");
    let detail = is_kept(&view.detail(&sample::detail()));
    assert!(detail.contains("Look in src."), "{detail}");
    let goal = is_kept(&view.goal(&sample::goal("o1a2b3")));
    assert!(goal.contains(r#""title":"Fix app/a.rs""#), "{goal}");
    let project = is_kept(&view.project(&sample::project()));
    assert!(project.contains(r#""location":"~""#), "{project}");
    assert!(project.contains(r#""note":"Only ~/app""#), "{project}");
    let note = format!("Only {}/app", sample::HOME);
    assert_eq!(view.as_kept("Only ~/app".into(), &note), note, "sent back");
    assert_eq!(view.as_kept("Only ~/web".into(), &note), "Only ~/web");
    for state in ["ready", "working", "resting", "unavailable"] {
        is_kept(&view.worker(&sample::worker(state)));
    }
    is_kept(&view.lineup(&sample::lineup()));
    // Whatever it came to: what keeps a merged task's worktree is said too.
    for result in ["refused", "merged", "nothing"] {
        let merge: cm_proto::CrewMerge = serde_json::from_value(json!({
            "task": sample::task_json("t1a2b3", "done", "lead"), "result": result, "files": [],
            "reason": format!("{}/x-REASON-SECRET/tree has changes", sample::HOME),
        }))
        .expect("a merge");
        let merged = is_kept(&view.merge(&merge));
        assert!(merged.contains("…/tree has changes"), "{merged}");
    }
    // One the project's queue took went, and says so to a phone that cannot read why.
    let handed: cm_proto::CrewMerge = serde_json::from_value(json!({
        "task": sample::task_json("t1a2b3", "done", "lead"), "result": "handed_in", "files": [],
    }))
    .expect("a merge");
    let shown = view.merge(&handed);
    assert_eq!(shown.result, cm_remote::api::CrewMergeResult::HandedIn);
    assert!(shown.is_handed_in);
    let older = view.clone().for_phone(Sight::default()).merge(&handed);
    assert_eq!(older.result, cm_remote::api::CrewMergeResult::Merged);
    assert!(older.is_handed_in && older.reason == shown.reason);
    assert!(
        shown
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("merge queue")),
        "{shown:?}"
    );
}

#[tokio::test]
async fn what_a_task_runs_with_is_cleaned_and_cut() {
    let (_fixture, view) = viewing().await;
    let mut task = sample::task("t1a2b3", "working", "member");
    task.worker = TeamMemberRef::Agent("a0001".into());
    task.model = Some(format!("{}/models/x.gguf", sample::HOME));
    task.effort = Some("e\u{7}".repeat(200));
    task.tier = Some("zoe-MAIL-SECRET@example.com\nmore".into());
    let shown = view.task(&task);
    is_kept(&shown);
    assert_eq!(shown.runs.model.as_deref(), Some("…/x.gguf"));
    assert_eq!(shown.runs.effort, Some("e".repeat(200)));
    assert_eq!(shown.runs.tier.as_deref(), Some("z•••@example.com"));
    task.model = Some("漢".repeat(1000));
    let name = view.task(&task).runs.model_name.expect("a name");
    assert!(name.len() <= cm_remote::api::limits::CREW_RUNS_BYTES);
}

#[tokio::test]
async fn a_transcript_says_what_was_said_and_nothing_a_tool_was_given() {
    let (_fixture, view) = viewing().await;
    let task = sample::task("t1a2b3", "working", "member");
    let places = view.places_of(&task);
    let tree = task.worktree.clone().expect("a worktree");
    let items = [
        TeamJobItem::Started {
            model: Some("gpt-5.5".into()),
            session: Some("SESSION-SECRET".into()),
        },
        TeamJobItem::Text {
            text: format!("I edit {tree}/a.rs"),
            group: None,
            parent: None,
        },
        TeamJobItem::Thinking {
            text: "THINKING-SECRET".into(),
            parent: None,
        },
        TeamJobItem::Tool {
            id: "c1".into(),
            name: "Write".into(),
            input: json!({"file_path": format!("{tree}/a.rs"), "content": "INPUT-SECRET"}),
            parent: None,
        },
        TeamJobItem::ToolResult {
            id: "c1".into(),
            output: "OUTPUT-SECRET".into(),
            is_error: false,
            images: 0,
        },
        TeamJobItem::Notice {
            text: format!("{tree}/x: zoe-MAIL-SECRET@example.com"),
            is_error: true,
        },
    ];
    let events: Vec<TeamJobEvent> = items
        .into_iter()
        .zip(1..)
        .map(|(item, seq)| TeamJobEvent {
            seq,
            at: sample::AT.parse().expect("a time"),
            item,
        })
        .collect();
    let input = cm_proto::TeamInput {
        is_live: true,
        can_continue: true,
    };
    let page = view.transcript(
        &TeamTranscript {
            job: "t1a2b3".into(),
            events: events.clone(),
            next: 7,
            first: 1,
            has_earlier: false,
            has_later: false,
            input,
        },
        &places,
    );
    let shown = is_kept(&page);
    assert!(shown.contains("I edit a.rs"), "{shown}");
    assert_eq!((page.from, page.to, page.next), (1, 7, 7));
    let pushed = view.task_events(
        &TeamJobEvents {
            job: "t1a2b3".into(),
            events,
            next: 7,
            input,
        },
        &places,
    );
    is_kept(&pushed);
    assert_eq!(pushed.events, page.events);
}

#[tokio::test]
async fn any_folder_of_the_project_reads_from_its_name_on_wherever_it_is() {
    let (fixture, view) = viewing().await;
    let folders = view.crew.folders_of(&fixture.project);
    let folder = folders.first().expect("a folder");
    let name = crate::remote::api::machine::folder_name(folder);
    let mut lineup = sample::lineup();
    lineup.project.clone_from(&fixture.project);
    lineup.intro = format!("For {folder}/src.");
    let shown = is_kept(&view.lineup(&lineup));
    assert!(shown.contains(&format!("For {name}/src.")), "{shown}");
    let mut task = sample::task("t1a2b3", "working", "member");
    task.project.clone_from(&fixture.project);
    task.title = format!("Edit {folder}/a.rs");
    let shown = is_kept(&view.task(&task));
    assert!(shown.contains(&format!("Edit {name}/a.rs")), "{shown}");
}

#[tokio::test]
async fn a_goal_of_an_account_that_is_gone_has_no_conversation() {
    let (fixture, view) = viewing().await;
    let mut goal = sample::goal("o1a2b3");
    goal.session = Some("0192F0C1-2345-7ABC-8DEF-0123456789EF".into());
    assert_eq!(view.goal(&goal).chat, None, "its account is not here");
    let boss = TeamMemberRef::Account(fixture.account());
    goal.lead.as_mut().expect("a lead").worker = boss;
    let shown = view.goal(&goal);
    let chat = shown.chat.expect("the last one's record");
    assert_eq!(chat.instance, account(fixture.account()));
    assert_eq!(chat.session, "0192f0c1-2345-7abc-8def-0123456789ef");
    assert!(!shown.is_chat_live);
    goal.session = None;
    assert_eq!(view.goal(&goal).chat, None, "it never ran");
}

#[tokio::test]
async fn a_landing_the_person_set_aside_is_only_open_on_a_phone() {
    use cm_remote::api::{CrewGoalNeed, CrewLandingProblem, CrewLandingState};
    let (_fixture, view) = viewing().await;
    let mut goal = sample::goal("o1a2b3");
    goal.state = cm_proto::CrewGoalState::Idle;
    let blocked = view.goal(&goal);
    assert_eq!(blocked.need, Some(CrewGoalNeed::Landing));
    let landing = blocked.landing.expect("a landing");
    assert_eq!(landing.state, CrewLandingState::Blocked);
    assert_eq!(landing.problem, Some(CrewLandingProblem::Dirty));

    goal.landing.as_mut().expect("a landing").dismissed = Some(cm_proto::CrewLandingDismissed {
        problem: cm_proto::CrewLandingProblem::Dirty,
        commit: None,
        at: jiff::Timestamp::UNIX_EPOCH,
    });
    let shown = view.goal(&goal);
    assert_eq!(shown.need, None);
    let landing = shown.landing.expect("a landing");
    assert_eq!((landing.state, landing.ahead), (CrewLandingState::Open, 1));
    assert_eq!((landing.problem, landing.files), (None, Vec::new()));
}

#[tokio::test]
async fn a_rule_waiting_for_the_person_is_not_what_a_phone_counts_as_needing_them() {
    let (_fixture, view) = viewing().await;
    let mut goal = sample::goal("o1a2b3");
    goal.counts.needs_you = 2;
    let rule = |id: &str, state| cm_proto::CrewRule {
        id: id.into(),
        goal: goal.id.clone(),
        kind: cm_proto::CrewRuleKind::Prefix,
        value: "cargo test".into(),
        reason: None,
        state,
        proposed_at: jiff::Timestamp::UNIX_EPOCH,
        decided_at: None,
        hits: 0,
        hit_at: None,
    };
    goal.rules = vec![
        rule("r1", cm_proto::CrewRuleState::Proposed),
        rule("r2", cm_proto::CrewRuleState::Active),
    ];
    let shown = is_kept(&view.goal(&goal));
    assert!(shown.contains(r#""needsYou":1"#), "{shown}");
    assert!(!shown.contains("cargo test"), "{shown}");
    let item = |kind: &str| -> cm_proto::CrewInboxItem {
        serde_json::from_value(json!({
            "key": format!("{kind}:o1a2b3:k1"), "kind": kind, "goal": "o1a2b3", "id": "k1",
            "at": sample::AT,
        }))
        .expect("an item")
    };
    assert!(!shows_on_phones(&item("rule")));
    assert!(shows_on_phones(&item("approval")));
}

#[tokio::test]
async fn a_project_says_when_its_lead_changed_the_handbook_until_the_person_writes_it() {
    let (fixture, view) = viewing().await;
    let shown = || {
        let projects = view.crew.projects();
        view.project(projects.first().expect("a project"))
            .handbook_changed_at
    };
    assert_eq!(shown(), None);
    let by_person = || view.crew.set_handbook(&fixture.project, "Test.", User);
    by_person().await.expect("set");
    assert_eq!(shown(), None);
    let by_lead = view
        .crew
        .set_handbook(&fixture.project, "Test it all.", Lead)
        .await
        .expect("set");
    assert_eq!(shown(), by_lead.updated_at);
    assert!(shown().is_some());
    by_person().await.expect("set");
    assert_eq!(shown(), None);
}

#[tokio::test]
async fn an_approval_or_refusal_goes_without_its_command() {
    let (_fixture, view) = viewing().await;
    let mut detail = sample::detail();
    detail.history = serde_json::from_value(json!([
        {"at": sample::AT, "by": "lead", "what": "approved", "text": "make COMMAND-SECRET"},
        {"at": sample::AT, "by": "you", "what": "denied", "text": "rm COMMAND-SECRET"},
        {"at": sample::AT, "by": "lead", "what": "messaged", "text": "Go on."},
    ]))
    .expect("events");
    let shown = is_kept(&view.detail(&detail));
    assert!(!shown.contains("COMMAND-SECRET"), "{shown}");
    assert!(shown.contains("Go on."), "{shown}");
}

#[tokio::test]
async fn a_command_passed_on_is_the_persons_and_goes_without_its_words() {
    let (_fixture, view) = viewing().await;
    let mut task = sample::task("t1a2b3", "asking", "lead");
    let question = task.question.as_mut().expect("a question");
    question.to = cm_proto::CrewQuestionTo::Lead;
    question.kind = Some(cm_proto::CrewQuestionKind::Command);
    // Shown to a crew2 phone, so not a secret here.
    question.command = Some("make COMMAND-WORDS".into());
    question.summary = Some("Builds SUMMARY-SECRET".into());
    let asked = is_kept(&view.task(&task));
    assert!(asked.contains(r#""to":"lead""#), "{asked}");
    task.question.as_mut().expect("a question").passed_on = Some(cm_proto::CrewPassedOn {
        advice: Some(cm_proto::CrewAdvice {
            approve: true,
            note: Some("ADVICE-SECRET".into()),
        }),
        at: sample::AT.parse().expect("a time"),
    });
    let passed = is_kept(&view.task(&task));
    assert!(passed.contains(r#""to":"you""#), "{passed}");
    // A crew2 phone reads the whole command to decide on it; the words about it stay here.
    assert!(passed.contains("make COMMAND-WORDS"), "{passed}");
    for secret in ["SUMMARY-SECRET", "ADVICE-SECRET"] {
        assert!(!passed.contains(secret), "{passed}");
    }
    let older = View {
        crew2: false,
        crew3: false,
        crew4: false,
        ..view
    };
    let shown = is_kept(&older.task(&task));
    assert!(shown.contains(r#""to":"you""#), "{shown}");
    for hidden in ["COMMAND-WORDS", "SUMMARY-SECRET", "ADVICE-SECRET"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}
