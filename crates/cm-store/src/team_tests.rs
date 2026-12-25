use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::{HostAgentRecord, NewInstanceRecord};

pub(crate) fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

pub(crate) fn job(
    id: &str,
    leader: InstanceId,
    helper: InstanceId,
    state: &str,
    at: i64,
) -> TeamJobRecord {
    TeamJobRecord {
        id: id.into(),
        leader,
        helper: Some(helper),
        agent: None,
        helper_name: "Helper".into(),
        title: "Fix the tests".into(),
        state: state.into(),
        branch: format!("cm/lucky/{id}"),
        worktree: format!("/repo/.claude/worktrees/cm-lucky-{id}"),
        base: "0123abcd".into(),
        session_id: None,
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
        run_started_at: None,
        run_ended_at: None,
        created_at: Timestamp::from_millisecond(at).unwrap(),
        updated_at: Timestamp::from_millisecond(at).unwrap(),
        parent_conversation: None,
        parent_desktop: false,
        number: u32::try_from(at).unwrap() + 1,
        priority: "normal".into(),
        rank: at * 1024,
        eligibility: "{}".into(),
        depends_on: "[]".into(),
        folder: "/repo".into(),
        origin_cwd: None,
        base_ref: None,
        spec: None,
        criteria: None,
        round: 0,
        avoid_worker: None,
        team: None,
        role: None,
        goal: None,
        is_legacy: false,
        handovers: 0,
        avoid_cause: None,
        failed_members: None,
        asked_model: None,
        asked_effort: None,
    }
}

#[test]
fn saves_tasks_whole_and_lists_the_newest_first() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let helper = account(&mut store, "Helper");
    let mut first = job("t0001", main, helper, "working", 1);
    store.save_team_job(&first).unwrap();
    store
        .save_team_job(&job("t0002", main, helper, "starting", 2))
        .unwrap();
    first.state = "done".into();
    first.session_id = Some("4f1c".into());
    first.changed_files = Some(3);
    first.worked_seconds = 90;
    first.outcome = Some("{}".into());
    first.run_started_at = Some(Timestamp::from_millisecond(5).unwrap());
    first.run_ended_at = Some(Timestamp::from_millisecond(9).unwrap());
    first.parent_conversation = Some("0b5c7d2e-2222-4a5b-9c3d-00000000000b".into());
    first.parent_desktop = true;
    store.save_team_job(&first).unwrap();
    let jobs = store.list_team_jobs().unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].id, "t0002");
    assert_eq!(jobs[1], first);
    assert!(
        store
            .save_team_job(&job("t0003", main, InstanceId::generate(), "done", 3))
            .is_err()
    );
}

fn agent(store: &mut Store, id: &str, name: &str) {
    store
        .add_host_agent(&HostAgentRecord {
            id: id.into(),
            name: name.into(),
            kind: "codex".into(),
            cli: None,
            program: "/usr/local/bin/codex".into(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
            codex_home: None,
        })
        .unwrap();
}

#[test]
fn agent_tasks_have_no_helper_account_and_outlive_their_agent() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    agent(&mut store, "a0001", "Codex");
    let mut task = job("t0001", main, main, "done", 1);
    task.helper = None;
    task.agent = Some("a0001".into());
    task.helper_name = "Codex".into();
    task.task = Some("Fix it".into());
    store.save_team_job(&task).unwrap();
    store.remove_host_agent("a0001").unwrap();
    assert_eq!(store.list_team_jobs().unwrap(), [task.clone()]);
    assert_eq!(store.host_agent_ids_in_use().unwrap(), ["a0001"]);

    let mut both = task.clone();
    both.id = "t0002".into();
    both.helper = Some(main);
    assert!(
        store.save_team_job(&both).is_err(),
        "a helper or an agent, not both"
    );
    let mut neither = task;
    neither.id = "t0003".into();
    neither.agent = None;
    neither.state = "queued".into();
    store.save_team_job(&neither).unwrap();
    assert!(
        store.list_team_jobs().unwrap().contains(&neither),
        "a task that waits for its first start has no worker yet"
    );
}

#[test]
fn a_reset_removes_every_agent() {
    let mut store = Store::open_in_memory().unwrap();
    agent(&mut store, "a0001", "Codex");
    store.erase(&[], &[]).unwrap();
    assert!(store.list_host_agents().unwrap().is_empty());
}
