// The test Linux runs git and Mac paths.
#![cfg(unix)]

use cm_model::InstanceId;
use cm_proto::{
    CrewClosedHow, CrewLandingState, CrewOutcome, CrewStopReason, CrewTaskState, TeamMemberRef,
};
use cm_store::{
    Store, TeamDispatchRecord, TeamGoalRecord, TeamIntegrationRecord, TeamJobRecord,
    TeamMemberRecord, TeamMergeItemRecord, TeamRoleRecord, TeamWorkerRecord,
};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::lead_port::CrewForLead;
use crate::crew::tests::{account, agent, setup, share};
use crate::events::EventBus;
use crate::team::integration::tests::local::LocalLinux;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn role(id: &str, name: Option<&str>, members: Vec<TeamMemberRecord>) -> TeamRoleRecord {
    TeamRoleRecord {
        id: id.into(),
        preset: name.is_none().then(|| id.to_owned()),
        name: name.map(str::to_owned),
        duty: name.map(|name| format!("Does {name}.")),
        avatar: r#"{"kind":"icon","icon":"code","color":"blue"}"#.into(),
        model: Some("opus".into()),
        effort: None,
        five_hour_switches: None,
        failures_switch: None,
        kinds: None,
        members,
    }
}

fn member(worker: TeamWorkerRecord, concurrency: u32) -> TeamMemberRecord {
    TeamMemberRecord {
        worker,
        name: String::new(),
        concurrency,
        model: None,
        effort: None,
    }
}

fn job(id: &str, state: &str, worker: &TeamWorkerRecord, leader: InstanceId) -> TeamJobRecord {
    let (helper, agent) = match worker {
        TeamWorkerRecord::Account(id) => (Some(*id), None),
        TeamWorkerRecord::Agent(id) => (None, Some(id.clone())),
        TeamWorkerRecord::Codex(_) => panic!("no old job ran on one"),
    };
    TeamJobRecord {
        id: id.into(),
        leader,
        helper,
        agent,
        helper_name: "Codex".into(),
        title: format!("Job {id}"),
        state: state.into(),
        branch: format!("cm/codex/{id}"),
        worktree: format!("/repo/.claude/worktrees/cm-codex-{id}"),
        base: "a".repeat(40),
        session_id: Some(format!("session-{id}")),
        model: None,
        effort: None,
        summary: Some("half way".into()),
        note: None,
        changed_files: None,
        timeout_minutes: 60,
        worked_seconds: 0,
        outcome: None,
        pending_message: None,
        task: None,
        cleaned: false,
        run_started_at: Some(at(1)),
        run_ended_at: None,
        created_at: at(1),
        updated_at: at(2),
        parent_conversation: None,
        parent_desktop: false,
        number: 1,
        priority: "normal".into(),
        rank: 1,
        eligibility: "{}".into(),
        depends_on: "[]".into(),
        folder: "/repo".into(),
        origin_cwd: None,
        base_ref: None,
        spec: Some("Do it.".into()),
        criteria: Some("It works.".into()),
        round: 0,
        avoid_worker: None,
        team: Some("gaaaaa".into()),
        role: Some("coding".into()),
        goal: Some("oaaaaa".into()),
        is_legacy: false,
        handovers: 0,
        avoid_cause: None,
        failed_members: None,
        asked_model: None,
        asked_effort: Some("high".into()),
    }
}

const UNFINISHED: [&str; 8] = [
    "queued",
    "starting",
    "working",
    "pausing",
    "paused",
    "review",
    "changes_requested",
    "waiting_answer",
];

struct Made {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: StoreHandle,
    lead: InstanceId,
    other: InstanceId,
}

/// A team as `0063` kept it: 程式設計 with three members, a role of the person's own, tasks in
/// every state, tasks of before teams, a goal with an integration branch that landed, a paused
/// member.
fn made() -> Made {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let lead = account(&mut store, "Boss");
    let other = account(&mut store, "Lucky");
    agent(&mut store, "a0001", "Codex");
    share(&mut store, &root, &[lead]);
    let codex = TeamWorkerRecord::Agent("a0001".into());
    store
        .create_team(&TeamRecord {
            id: "gaaaaa".into(),
            name: Some("Editor".into()),
            from_account: Some(lead),
            folders: vec!["/repo".into()],
            five_hour_switches: false,
            failures_switch: true,
            failures_before_switch: 3,
            ask_before_landing: true,
            factory_running: true,
            roles: vec![
                role(
                    "lead",
                    None,
                    vec![member(TeamWorkerRecord::Account(lead), 2)],
                ),
                role(
                    "coding",
                    None,
                    vec![
                        member(codex.clone(), 4),
                        member(TeamWorkerRecord::Account(other), 1000),
                        member(TeamWorkerRecord::Account(lead), 1),
                    ],
                ),
                role("raaaaa", Some("翻譯"), vec![member(codex.clone(), 1)]),
            ],
            dispatch: TeamDispatchRecord::default(),
            created_at: at(1),
            updated_at: at(1),
        })
        .unwrap();
    store
        .set_team_memory("gaaaaa", "Run just check.", 0, "lead", at(3))
        .unwrap();
    store
        .set_team_worker_hold(&TeamWorkerRecord::Account(other), true, at(3))
        .unwrap();
    let goal = |id: &str, is_archived| TeamGoalRecord {
        id: id.into(),
        team: "gaaaaa".into(),
        title: "Ship".into(),
        folder: "/repo/app".into(),
        session: Some("lead-session".into()),
        lead: Some(lead),
        state: "running".into(),
        is_archived,
        lead_changes: "[]".into(),
        created_at: at(1),
        updated_at: at(1),
    };
    store.save_team_goal(&goal("oaaaaa", false)).unwrap();
    store.save_team_goal(&goal("obbbbb", true)).unwrap();
    store
        .save_team_integration(&TeamIntegrationRecord {
            team: "gaaaaa".into(),
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
            branch: "cm/goal/oaaaaa".into(),
            base: "b".repeat(40),
            head: None,
            work_branch: Some("main".into()),
            synced: None,
            worktree: Some("/repo/.claude/worktrees/cm-goal-oaaaaa".into()),
            state: "landed".into(),
            problem: None,
            note: None,
            last_check: None,
            final_rounds: 0,
            landed: Some(
                r#"{"into":"main","commit":"cccccccccccccccccccccccccccccccccccccccc","isFastForward":true,"at":"2026-11-30T00:00:00Z","by":"lead"}"#
                    .into(),
            ),
            created_at: at(1),
            updated_at: at(1),
        })
        .unwrap();
    for (index, state) in UNFINISHED.iter().enumerate() {
        let mut record = job(&format!("ta00{index}"), state, &codex, lead);
        if *state == "queued" {
            record.agent = None;
            record.depends_on = r#"["ta001"]"#.into();
        }
        if *state == "paused" {
            record.pending_message = Some("also the docs".into());
        }
        if *state == "working" {
            record.helper = Some(other);
            record.agent = None;
            record.role = Some("coding".into());
        }
        store.save_team_job(&record).unwrap();
    }
    for (id, state) in [
        ("tb001", "done"),
        ("tb002", "done"),
        ("tb003", "done"),
        ("tb004", "failed"),
        ("tb005", "cancelled"),
    ] {
        let mut record = job(id, state, &codex, lead);
        record.cleaned = id == "tb001";
        store.save_team_job(&record).unwrap();
    }
    for (id, state) in [("tb001", "merged"), ("tb003", "conflict")] {
        store
            .save_team_merge_item(&TeamMergeItemRecord {
                job: id.into(),
                goal: "oaaaaa".into(),
                repository: "/repo".into(),
                state: state.into(),
                commit: "d".repeat(40),
                queued_at: at(2),
                at: at(2),
                conflict_files: Vec::new(),
                integration_job: None,
                rounds: 0,
                merge_commit: (state == "merged").then(|| "e".repeat(40)),
                note: None,
            })
            .unwrap();
    }
    for (id, state) in [("tc001", "done"), ("tc002", "working")] {
        let mut record = job(id, state, &codex, lead);
        record.is_legacy = true;
        record.role = None;
        record.goal = None;
        store.save_team_job(&record).unwrap();
    }
    Made {
        _dir: dir,
        root,
        store: StoreHandle::new(store),
        lead,
        other,
    }
}

async fn converted(made: &Made) -> std::sync::Arc<Crew> {
    run(&made.store, &made.root, Language::ZhTw).await.unwrap();
    let setup = setup(
        &made.root,
        &made.store,
        &EventBus::new(),
        &LocalLinux::new(),
    );
    let crew = Crew::new(setup);
    crew.load().await.unwrap();
    crew
}

#[tokio::test]
async fn a_team_becomes_a_project_with_a_card_for_each_member() {
    let made = made();
    let crew = converted(&made).await;
    let project = crew.project("gaaaaa").unwrap();
    assert_eq!(project.view.name.as_deref(), Some("Editor"));
    assert_eq!(project.view.folders, ["/repo"]);
    assert!(project.view.ask_before_landing);
    assert_eq!(project.handbook.text, "Run just check.");
    assert_eq!(project.handbook.by, Some(cm_proto::TeamActor::Lead));
    let cards: Vec<(&str, bool, u32, bool)> = project
        .view
        .members
        .iter()
        .map(|card| (card.name.as_str(), card.is_lead, card.seats, card.is_held))
        .collect();
    assert_eq!(
        cards,
        [
            ("駕駛員", true, 2, false),
            ("程式設計", false, 4, false),
            ("程式設計 2", false, 256, true),
            ("程式設計 3", false, 1, false),
            ("翻譯", false, 1, false),
        ]
    );
    let translator = &project.view.members[4];
    assert_eq!(translator.note.as_deref(), Some("Does 翻譯."));
    assert_eq!(translator.model.as_deref(), Some("opus"));
    assert_eq!(translator.worker, TeamMemberRef::Agent("a0001".into()));
    let converted = made.store.call(|store| store.crew_converted_teams());
    assert_eq!(converted.await.unwrap(), ["gaaaaa"]);
    assert_eq!(made.lead, crew.leads("gaaaaa")[0].worker_account());
}

trait Account {
    fn worker_account(&self) -> InstanceId;
}

impl Account for cm_proto::CrewMember {
    fn worker_account(&self) -> InstanceId {
        match self.worker {
            TeamMemberRef::Account(account) => account,
            TeamMemberRef::Codex(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown => {
                panic!("not an account's Claude")
            }
        }
    }
}

#[tokio::test]
async fn goals_keep_their_conversation_branch_and_landing() {
    let made = made();
    let crew = converted(&made).await;
    let goal = CrewForLead::goal(crew.as_ref(), "oaaaaa").unwrap();
    assert_eq!(goal.session.as_deref(), Some("lead-session"));
    assert_eq!(goal.lead, Some(TeamMemberRef::Account(made.lead)));
    let view = crew.goal_view("oaaaaa").unwrap();
    assert_eq!(view.branch.as_deref(), Some("cm/goal/oaaaaa"));
    let landing = view.landing.unwrap();
    assert_eq!(landing.state, CrewLandingState::Landed);
    assert_eq!(landing.into, "main");
    assert!(crew.goal_view("obbbbb").unwrap().is_archived);
    let git = crew.goal_git("oaaaaa").unwrap();
    assert_eq!(git.placed.repository.as_deref(), Some("/repo"));
    assert_eq!(git.accounts[0], made.lead);
}

#[tokio::test]
async fn unfinished_tasks_stop_with_everything_they_have() {
    let made = made();
    let crew = converted(&made).await;
    for (index, before) in UNFINISHED.iter().enumerate() {
        let task = crew.task_view(&format!("ta00{index}")).await.unwrap();
        assert_eq!(task.state, CrewTaskState::Stopped, "{before}");
        let stop = task.stop.unwrap();
        assert_eq!(stop.reason, CrewStopReason::Update);
        assert!(stop.detail.unwrap().starts_with("before the update: "));
        assert_eq!(task.goal, "oaaaaa");
        assert_eq!(task.next, cm_proto::CrewNext::Lead);
    }
    let working = crew.task_view("ta002").await.unwrap();
    assert_eq!(working.worker, TeamMemberRef::Account(made.other));
    assert_eq!(working.member_name, "程式設計 2");
    assert_eq!(working.session.as_deref(), Some("session-ta002"));
    assert_eq!(working.branch.as_deref(), Some("cm/codex/ta002"));
    assert!(working.worktree.unwrap().ends_with("cm-codex-ta002"));
    let queued = crew.task_view("ta000").await.unwrap();
    assert_eq!(queued.depends_on, ["ta001"]);
    assert_eq!(queued.member_name, "程式設計", "its role's first");
    assert_eq!(
        (queued.branch, queued.session),
        (None, None),
        "it never started"
    );
    let paused = crew.task_view("ta004").await.unwrap();
    assert_eq!(paused.unread, 1, "what it had not read");
    let detail = crew.task_detail("ta001").await.unwrap();
    assert_eq!(detail.spec, "Do it.\n\nDone when:\nIt works.");
    assert_eq!(detail.effort.as_deref(), Some("high"));
    assert_eq!(detail.history.len(), 2);

    // Accepted, but still in the old merge queue: 駕駛員 merges it now.
    let unmerged = crew.task_view("tb003").await.unwrap();
    assert_eq!(unmerged.state, CrewTaskState::Stopped);
}

#[tokio::test]
async fn ended_and_older_tasks_are_closed() {
    let made = made();
    let crew = converted(&made).await;
    let closed = |id: &'static str| {
        let crew = std::sync::Arc::clone(&crew);
        async move {
            let task = crew.task_view(id).await.unwrap();
            assert_eq!(task.state, CrewTaskState::Closed, "{id}");
            (task.closed.clone().unwrap(), task)
        }
    };
    let (merged, task) = closed("tb001").await;
    assert_eq!(
        (merged.how, merged.commit),
        (CrewClosedHow::Merged, Some("e".repeat(40)))
    );
    assert_eq!(task.worktree, None, "it was cleaned up");
    assert_eq!(closed("tb002").await.0.how, CrewClosedHow::Accepted);
    let (failed, task) = closed("tb004").await;
    assert_eq!(
        (failed.how, task.outcome),
        (CrewClosedHow::Kept, Some(CrewOutcome::Failed))
    );
    assert_eq!(closed("tb005").await.0.how, CrewClosedHow::Kept);
    for id in ["tc001", "tc002"] {
        let (_, task) = closed(id).await;
        assert!(!task.input.can_continue, "read only");
        let goal = crew.goal_view(&task.goal).unwrap();
        assert!(goal.is_archived);
        assert_eq!(goal.title, "舊協作紀錄");
        let refused = crew
            .send(id, &crate::crew::actions::By::You, "go on", &[], false)
            .await
            .unwrap_err();
        assert!(refused.message.contains("only be read"));
        assert!(!crew.has_task(id));
    }
    assert_eq!(crew.goal_view("oaaaaa").unwrap().counts.closed, 4);
}

#[tokio::test]
async fn the_lead_hears_once_what_stopped_and_is_not_woken_for_it() {
    let made = made();
    let crew = converted(&made).await;
    let note = crew.take_conversion_note("oaaaaa").unwrap();
    for id in ["ta000", "ta007", "tb003"] {
        assert!(note.contains(id), "{note}");
    }
    assert!(!note.contains("tb001") && note.contains("working"));
    let (rules, tasks) = note.split_once("\n<data ").unwrap();
    assert!(
        !rules.contains("ta000") && tasks.contains("ta000"),
        "{note}"
    );
    assert_eq!(crew.take_conversion_note("oaaaaa"), None);
    assert_eq!(crew.take_conversion_note("obbbbb"), None, "archived");
    assert!(CrewForLead::news(crew.as_ref(), "oaaaaa").is_none());
}

#[tokio::test]
async fn it_happens_once_and_nothing_old_changes() {
    let made = made();
    let old = |store: &mut Store| {
        Ok((
            store.list_teams()?,
            store.list_team_jobs()?,
            store.all_team_goals()?,
            store.all_team_integrations()?,
        ))
    };
    let before = made.store.call(old).await.unwrap();
    let crew = converted(&made).await;
    let first = crew.projects();
    assert_eq!(made.store.call(old).await.unwrap(), before);

    // A team made after it stays as it is, and nothing is converted twice.
    made.store
        .call(|store| {
            let mut team = store.list_teams()?.remove(0);
            team.id = "gbbbbb".into();
            team.from_account = None;
            team.roles.clear();
            store.create_team(&team)
        })
        .await
        .unwrap();
    let crew = converted(&made).await;
    assert_eq!(crew.projects(), first);
    let converted = made.store.call(|store| store.crew_converted_teams());
    assert_eq!(converted.await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_fresh_database_converts_to_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::new(Store::open_in_memory().unwrap());
    run(&store, dir.path(), Language::En).await.unwrap();
    let is_done = store.call(|store| store.is_crew_converted()).await.unwrap();
    assert!(is_done);
}

#[tokio::test]
async fn a_goal_with_very_many_tasks_is_converted_all_the_same() {
    let made = made();
    let codex = TeamWorkerRecord::Agent("a0001".into());
    let lead = made.lead;
    made.store
        .call(move |store| {
            for number in 0..900 {
                let mut record = job(
                    &format!("u{number:04}").replace('u', "t"),
                    "paused",
                    &codex,
                    lead,
                );
                record.id = format!("t{number:04}");
                record.title = "很長的標題".repeat(24);
                store.save_team_job(&record)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let crew = converted(&made).await;
    let note = crew.take_conversion_note("oaaaaa").unwrap();
    assert!(note.len() < 8 * 1024, "{}", note.len());
    assert!(note.contains("more: tasks lists them all"), "{note}");
    assert!(note.contains("\n</data "), "{note}");
}

#[tokio::test]
async fn a_task_of_another_repository_is_only_a_record() {
    let made = made();
    let codex = TeamWorkerRecord::Agent("a0001".into());
    let lead = made.lead;
    made.store
        .call(move |store| {
            for (id, folder) in [
                ("ta100", "/repo2"),
                ("ta101", "/repo/app"),
                ("ta102", "/elsewhere"),
            ] {
                let mut record = job(id, "working", &codex, lead);
                record.folder = folder.into();
                store.save_team_job(&record)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let crew = converted(&made).await;
    assert_eq!(
        crew.task_view("ta101").await.unwrap().state,
        CrewTaskState::Stopped
    );
    for (id, folder) in [("ta100", "/repo2"), ("ta102", "/elsewhere")] {
        let detail = crew.task_detail(id).await.unwrap();
        assert_eq!(detail.task.closed.unwrap().how, CrewClosedHow::Kept, "{id}");
        assert!(!detail.task.input.can_continue, "only read");
        let last = detail.history.last().unwrap().text.clone().unwrap();
        assert!(
            last.contains(folder) && last.contains(&format!("cm/codex/{id}")),
            "{last}"
        );
    }
    assert!(!super::plan::is_within("/repo2", "/repo"));
    assert!(super::plan::is_within("/repo/app", "/repo"));
}

#[tokio::test]
async fn values_the_new_tables_would_refuse_are_cut_or_left_out() {
    let made = made();
    made.store
        .call(move |store| {
            let mut team = store.list_teams()?.remove(0);
            team.roles[1].model = Some(String::new());
            team.roles[1].effort = Some("e".repeat(33));
            team.roles[2].name = Some("\0".into());
            team.name = Some("n".repeat(300));
            store.save_team(&team)?;
            let mut odd = store.list_team_jobs()?.remove(0);
            odd.id = "t-from-long-ago".into();
            store.save_team_job(&odd)?;
            Ok(())
        })
        .await
        .unwrap();
    let before = made
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap()
        .len();
    let crew = converted(&made).await;
    let project = crew.project("gaaaaa").unwrap();
    for member in &project.view.members {
        assert!(!member.name.is_empty() && !member.name.contains('\0'));
        assert_ne!(member.model.as_deref(), Some(""));
        assert!(member.effort.as_deref().is_none_or(|it| it.len() <= 32));
    }
    assert_eq!(project.view.name.unwrap().len(), 256);
    let kept = crew
        .list(crate::crew::actions::Query {
            project: Some("gaaaaa".into()),
            goal: None,
            states: Vec::new(),
            member: None,
            reference: None,
            text: None,
            after: None,
            limit: None,
        })
        .await
        .unwrap();
    assert_eq!(kept.total as usize, before - 1);
}
