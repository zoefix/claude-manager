//! A project of the old teams, from the database the version before wrote: it becomes a project
//! of the crew's, and its goal goes on in the same conversation, branch and tasks.

use std::path::Path;

use cm_proto::{
    CrewMember, CrewStopReason, CrewTask, CrewTaskState, DeleteInstance, InstancePatch,
    TeamMemberRef, UpdateInstance, method,
};
use cm_store::{
    Store, TeamDispatchRecord, TeamGoalRecord, TeamIntegrationRecord, TeamJobRecord,
    TeamMemberRecord, TeamRecord, TeamRoleRecord, TeamWorkerRecord,
};
use jiff::Timestamp;
use serde_json::json;

use crate::support::{Whole, commit, git, report};

const TEAM: &str = "gaaaaa";
const GOAL: &str = "oaaaaa";
const SESSION: &str = "0f3a52c4-6a0e-4f0e-9c39-1b7a3de1a001";
const THREAD: &str = "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5";

/// What is in `state.db` as 0.1.5x left it: nothing of the crew's, the engines' or granted
/// sessions', nor what a phone's terminal added to its row and to the activity, nor proxies that
/// go through another or time zones that follow one, nor places for Linux disks, nor which of
/// Claude and Codex an account has, at migration 63.
fn take_back(state: &Path) {
    let conn = rusqlite::Connection::open(state).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'crew\\_%' ESCAPE '\\'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(tables.len() > 10, "{tables:?}");
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    for table in tables {
        conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
    }
    conn.execute_batch(
        "DROP TABLE conversation_engines; DROP TABLE engine_sign_ins; \
         DROP TABLE conversation_last_engines; DROP TABLE engine_unverified; \
         DROP TABLE engine_offers; \
         ALTER TABLE instances DROP COLUMN engine; \
         ALTER TABLE host_agents DROP COLUMN codex_home; \
         ALTER TABLE remote_phones DROP COLUMN can_terminal; \
         ALTER TABLE remote_phones DROP COLUMN features; \
         ALTER TABLE remote_audit DROP COLUMN amount; \
         DROP TABLE plugin_grant_refusals; DROP TABLE plugin_grants; \
         DROP TABLE claude_models; \
         DROP TRIGGER hidden_proxy_not_a_front; \
         DROP TRIGGER hidden_proxy_not_a_front_change; \
         DROP TRIGGER front_proxy_not_hidden; \
         DROP INDEX proxies_front; \
         ALTER TABLE proxies DROP COLUMN front_id; \
         ALTER TABLE instances DROP COLUMN region_follow; \
         ALTER TABLE instances DROP COLUMN region_proxy_id; \
         ALTER TABLE instances DROP COLUMN region_before; \
         DROP TABLE disk_leftovers; DROP TABLE disk_moves; \
         ALTER TABLE instances DROP COLUMN disk_location_id; \
         DROP TABLE disk_locations; \
         DROP TABLE codex_threads; DROP TABLE codex_accounts; \
         ALTER TABLE instances DROP COLUMN has_codex; \
         ALTER TABLE instances DROP COLUMN has_claude; \
         PRAGMA user_version = 63",
    )
    .unwrap();
}

struct Old {
    boss: cm_model::InstanceId,
    lucky: cm_model::InstanceId,
    agent: String,
    repo: String,
    base: String,
    goal_tree: String,
    task_tree: String,
}

impl Old {
    /// Its team: 駕駛員, 程式設計 done by Codex and Lucky, one goal, and two tasks of it.
    fn write(&self, state: &Path) {
        let at = Timestamp::from_second(1_790_000_000).unwrap();
        let mut store = Store::open(state).unwrap();
        let member = |worker, concurrency| TeamMemberRecord {
            worker,
            name: String::new(),
            concurrency,
            model: None,
            effort: None,
        };
        let role = |id: &str, members| TeamRoleRecord {
            id: id.into(),
            preset: Some(id.into()),
            name: None,
            duty: None,
            avatar: r#"{"kind":"icon","icon":"code","color":"blue"}"#.into(),
            model: None,
            effort: None,
            five_hour_switches: None,
            failures_switch: None,
            kinds: None,
            members,
        };
        let codex = TeamWorkerRecord::Agent(self.agent.clone());
        store
            .create_team(&TeamRecord {
                id: TEAM.into(),
                name: Some("Editor".into()),
                from_account: None,
                folders: vec![self.repo.clone()],
                five_hour_switches: true,
                failures_switch: true,
                failures_before_switch: 2,
                ask_before_landing: false,
                factory_running: true,
                roles: vec![
                    role(
                        "lead",
                        vec![member(TeamWorkerRecord::Account(self.boss), 1)],
                    ),
                    role(
                        "coding",
                        vec![
                            member(codex.clone(), 2),
                            member(TeamWorkerRecord::Account(self.lucky), 1),
                        ],
                    ),
                ],
                dispatch: TeamDispatchRecord::default(),
                created_at: at,
                updated_at: at,
            })
            .unwrap();
        store
            .save_team_goal(&TeamGoalRecord {
                id: GOAL.into(),
                team: TEAM.into(),
                title: "Fix the login page".into(),
                folder: self.repo.clone(),
                session: Some(SESSION.into()),
                lead: Some(self.boss),
                state: "running".into(),
                is_archived: false,
                lead_changes: "[]".into(),
                created_at: at,
                updated_at: at,
            })
            .unwrap();
        store
            .save_team_integration(&TeamIntegrationRecord {
                team: TEAM.into(),
                goal: GOAL.into(),
                repository: self.repo.clone(),
                branch: format!("cm/goal/{GOAL}"),
                base: self.base.clone(),
                head: None,
                work_branch: Some("main".into()),
                synced: None,
                worktree: Some(self.goal_tree.clone()),
                state: "idle".into(),
                problem: None,
                note: None,
                last_check: None,
                final_rounds: 0,
                landed: None,
                created_at: at,
                updated_at: at,
            })
            .unwrap();
        store.save_team_job(&self.job("ta001", at)).unwrap();
        let mut queued = self.job("ta002", at);
        queued.state = "queued".into();
        queued.agent = None;
        queued.branch = String::new();
        queued.worktree = String::new();
        queued.session_id = None;
        queued.depends_on = r#"["ta001"]"#.into();
        store.save_team_job(&queued).unwrap();
    }

    /// A task Codex works on.
    fn job(&self, id: &str, at: Timestamp) -> TeamJobRecord {
        TeamJobRecord {
            id: id.into(),
            leader: self.boss,
            helper: None,
            agent: Some(self.agent.clone()),
            helper_name: "Codex".into(),
            title: "The page".into(),
            state: "working".into(),
            branch: "cm/codex/ta001".into(),
            worktree: self.task_tree.clone(),
            base: self.base.clone(),
            session_id: Some(THREAD.into()),
            model: None,
            effort: None,
            summary: None,
            note: None,
            changed_files: None,
            timeout_minutes: 60,
            worked_seconds: 0,
            outcome: None,
            pending_message: None,
            task: None,
            cleaned: false,
            run_started_at: Some(at),
            run_ended_at: None,
            created_at: at,
            updated_at: at,
            parent_conversation: None,
            parent_desktop: false,
            number: 1,
            priority: "normal".into(),
            rank: 1,
            eligibility: "{}".into(),
            depends_on: "[]".into(),
            folder: self.repo.clone(),
            origin_cwd: None,
            base_ref: None,
            spec: Some("Write the page half.".into()),
            criteria: None,
            round: 0,
            avoid_worker: None,
            team: Some(TEAM.into()),
            role: Some("coding".into()),
            goal: Some(GOAL.into()),
            is_legacy: false,
            handovers: 0,
            avoid_cause: None,
            failed_members: None,
            asked_model: None,
            asked_effort: None,
        }
    }
}

impl Old {
    /// The repository as the version before left it: the goal's worktree and a task's, with
    /// work that is not committed.
    fn make(whole: &Whole) -> Self {
        let base = git(&whole.repo, &["rev-parse", "HEAD"]);
        let trees = whole.repo.join(".claude").join("worktrees");
        let goal_tree = trees.join(format!("cm-goal-{GOAL}"));
        let task_tree = trees.join("cm-codex-ta001");
        let goal_branch = format!("cm/goal/{GOAL}");
        let made = [
            (&goal_tree, goal_branch.as_str()),
            (&task_tree, "cm/codex/ta001"),
        ];
        for (tree, branch) in made {
            let tree = tree.to_str().unwrap();
            git(
                &whole.repo,
                &["worktree", "add", "-q", "-b", branch, tree, &base],
            );
        }
        commit(&task_tree, "page.txt", "half a page\n");
        std::fs::write(task_tree.join("app.txt"), "hello, page\n").unwrap();
        Self {
            boss: whole.boss,
            lucky: whole.lucky,
            agent: whole.agent.clone(),
            repo: whole.repo.to_str().unwrap().into(),
            base,
            goal_tree: goal_tree.to_str().unwrap().into(),
            task_tree: task_tree.to_str().unwrap().into(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_of_the_version_before_goes_on_as_a_project() {
    let whole = Whole::start().await;
    let old = Old::make(&whole);
    let task_tree = std::path::PathBuf::from(&old.task_tree);
    let whole = whole
        .restarted(|state| {
            take_back(state);
            old.write(state);
        })
        .await;
    // Git runs in an account's Linux. One of the version before starts once its proxy told its
    // time zone, and no proxy answers here.
    for id in [whole.boss, whole.lucky] {
        let patch = InstancePatch {
            follow_proxy_region: Some(false),
            ..InstancePatch::default()
        };
        whole
            .cli
            .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
            .await
            .unwrap();
    }

    let project = whole.project_now(TEAM).await;
    let names: Vec<&str> = project
        .members
        .iter()
        .map(|card: &CrewMember| card.name.as_str())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(project.members[0].is_lead);
    assert_eq!(
        project.members[1].worker,
        TeamMemberRef::Agent(whole.agent.clone())
    );
    let goal = whole.goal_now(TEAM, GOAL).await;
    assert_eq!(goal.session.as_deref(), Some(SESSION));
    let stopped = |task: &CrewTask| {
        task.state == CrewTaskState::Stopped
            && task.stop.as_ref().unwrap().reason == CrewStopReason::Update
    };
    for task in ["ta001", "ta002"] {
        assert!(stopped(&whole.task(task).await), "{task}");
    }
    assert!(
        std::fs::read_to_string(task_tree.join("app.txt"))
            .unwrap()
            .contains("page")
    );
    // Nothing runs it.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(stopped(&whole.task("ta001").await));

    // The person opens it and speaks: the same conversation, told what became of its tasks.
    let mut lead = whole.opened(TEAM, GOAL, "How far is it?").await;
    assert_eq!(lead.chat.started_with()["isResumed"], true);
    assert_eq!(lead.chat.started_with()["session"], SESSION);
    assert_eq!(
        lead.first.trim(),
        "How far is it?",
        "the person's words alone"
    );
    let started = lead.chat.started_with();
    let told = started["leadInstructions"].as_str().unwrap();
    for words in ["ta001", "ta002", "Do nothing on account of it"] {
        assert!(told.contains(words), "{words}: {told}");
    }

    // Its task goes on in its thread, branch and worktree, and the goal lands.
    lead.call("send", json!({"task": "ta001", "text": "Go on, please."}))
        .await;
    let codex = whole.codex.run("ta001", 1).await;
    assert_eq!((codex.how(), codex.thread()), ("thread/resume", THREAD));
    codex.given("Go on, please.").await;
    commit(&task_tree, "page.txt", "a whole page\n");
    let mut tools = whole.agent_tools(&codex.server()).await;
    report(&mut tools, "The page is whole").await;
    codex.tell("say", "Done.");
    lead.hears_after("lead", "t2", "The page is whole").await;
    let merged = lead.call("merge", json!({"tasks": ["ta001"]})).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    lead.call("close", json!({"task": "ta002", "how": "discarded"}))
        .await;
    let landed = lead.call("land", json!({})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    let read = |file: &str| std::fs::read_to_string(whole.repo.join(file)).unwrap();
    assert_eq!(read("page.txt"), "a whole page\n");
    assert_eq!(
        read("app.txt"),
        "hello, page\n",
        "what was not committed came along"
    );
    assert_eq!(whole.worktrees().len(), 1, "{:?}", whole.worktrees());

    // Once: the next start converts nothing again.
    let whole = whole.restarted(|_| {}).await;
    assert_eq!(whole.project_now(TEAM).await.members.len(), 3);
    assert_eq!(whole.tasks(GOAL, true).await.len(), 2);
    whole.stop().await;
}

/// What `conn` says in the state the daemon left.
fn change(state: &Path, sql: &str) {
    let conn = rusqlite::Connection::open(state).unwrap();
    conn.execute_batch(sql).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversion_that_fails_runs_nothing_and_is_tried_again() {
    let whole = Whole::start().await;
    let old = Old::make(&whole);
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON crew_projects \
        BEGIN SELECT RAISE(ABORT, 'no'); END;";
    let whole = whole
        .restarted(|state| {
            take_back(state);
            old.write(state);
            change(state, refuse);
        })
        .await;
    let said = whole
        .cli
        .call::<method::CrewProjects>(())
        .await
        .unwrap_err();
    assert!(
        said.to_string().contains("could not be taken over"),
        "{said}"
    );
    // The old scheduling has none of it either.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert!(whole.codex.runs().is_empty());
    let whole = whole
        .restarted(|state| change(state, "DROP TRIGGER refuse;"))
        .await;
    assert_eq!(whole.project_now(TEAM).await.members.len(), 3);
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crew_that_cannot_be_read_runs_nothing_and_loses_nothing() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let lead = whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();
    drop(lead);
    // What waits for the goal's lead.
    let waits = whole.data().join("crew-leads").join(format!("{goal}.next"));
    let whole = whole
        .restarted(|state| {
            std::fs::write(&waits, r#"{"queued":["and the docs"]}"#).unwrap();
            change(state, "ALTER TABLE crew_goals RENAME TO crew_goals_away;");
        })
        .await;
    let said = whole
        .cli
        .call::<method::CrewProjects>(())
        .await
        .unwrap_err();
    assert!(said.to_string().contains("could not be read"), "{said}");
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(waits.exists(), "nothing is deleted");
    let whole = whole
        .restarted(|state| change(state, "ALTER TABLE crew_goals_away RENAME TO crew_goals;"))
        .await;
    assert_eq!(whole.goal_now(&project.id, &goal).await.id, goal);
    whole.stop().await;
}

/// All work was paused as the version before ended, and one team is called after its account,
/// which is deleted then.
#[tokio::test(flavor = "multi_thread")]
async fn the_pause_comes_along_and_a_project_keeps_the_name_of_an_account_that_goes() {
    let whole = Whole::start().await;
    let lucky = whole.lucky;
    let whole = whole
        .restarted(|state| {
            take_back(state);
            let at = Timestamp::from_second(1_790_000_000).unwrap();
            let team = TeamRecord {
                id: TEAM.into(),
                name: None,
                from_account: Some(lucky),
                folders: Vec::new(),
                five_hour_switches: true,
                failures_switch: true,
                failures_before_switch: 2,
                ask_before_landing: false,
                factory_running: true,
                roles: Vec::new(),
                dispatch: TeamDispatchRecord::default(),
                created_at: at,
                updated_at: at,
            };
            Store::open(state).unwrap().create_team(&team).unwrap();
            let conn = rusqlite::Connection::open(state).unwrap();
            conn.execute("INSERT INTO team_pause (id, since) VALUES (1, 5000)", [])
                .unwrap();
        })
        .await;
    let pause = whole
        .cli
        .call::<method::CrewPauseStateGet>(())
        .await
        .unwrap();
    assert!(pause.paused);
    assert_eq!(pause.since.map(|since| since.as_millisecond()), Some(5000));

    let project = whole.project_now(TEAM).await;
    assert_eq!((project.name, project.from_account), (None, Some(lucky)));
    whole
        .cli
        .call::<method::InstanceDelete>(DeleteInstance {
            id: lucky,
            confirm: "claude2".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let project = whole.project_now(TEAM).await;
    assert!(
        project
            .name
            .as_deref()
            .is_some_and(|name| name.contains("Lucky")),
        "{project:?}"
    );
    whole.stop().await;
}
