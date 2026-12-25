use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use crate::crew::{CrewMemberRecord, CrewProjectRecord};
use crate::crew_asks::CrewAskRecord;
use crate::crew_goals::{CrewGoalRecord, CrewLineupRecord, CrewWorkerStateRecord};
use crate::crew_messages::{
    CrewConversion, CrewConvertedTask, CrewImageRecord, CrewMessageRecord, CrewNewsRecord,
};
use crate::crew_tasks::{CrewHistoryRecord, CrewTaskFilter, CrewTaskRecord, MAX_CREW_HISTORY};
use crate::teams::TeamWorkerRecord;
use crate::{HostAgentRecord, Store};

pub(crate) fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn store() -> (tempfile::TempDir, Store, InstanceId) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("state.db")).unwrap();
    let account = crate::team::tests::account(&mut store, "Work");
    store
        .add_host_agent(&HostAgentRecord {
            id: "a0001".into(),
            name: "Codex".into(),
            kind: "codex".into(),
            cli: None,
            program: "/usr/bin/codex".into(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: None,
            created_at: at(0),
            codex_home: None,
        })
        .unwrap();
    (dir, store, account)
}

fn member(id: &str, name: &str, worker: TeamWorkerRecord, is_lead: bool) -> CrewMemberRecord {
    CrewMemberRecord {
        id: id.into(),
        name: name.into(),
        avatar: r#"{"kind":"text","text":"A","color":"slate"}"#.into(),
        worker,
        worker_name: String::new(),
        is_lead,
        model: None,
        effort: None,
        tier: None,
        seats: 2,
        note: None,
        engine: None,
        is_held: false,
        held_by: None,
        template: None,
    }
}

fn project(account: InstanceId) -> CrewProjectRecord {
    CrewProjectRecord {
        id: "gaaaaa".into(),
        name: None,
        from_account: None,
        folders: r#"["/repo"]"#.into(),
        capacities: "[]".into(),
        ask_before_landing: false,
        settings: None,
        members: vec![
            member(
                "maaaab",
                "Front",
                TeamWorkerRecord::Agent("a0001".into()),
                false,
            ),
            member("maaaaa", "Lead", TeamWorkerRecord::Account(account), true),
        ],
        created_at: at(1),
        updated_at: at(1),
    }
}

pub(crate) fn goal(id: &str) -> CrewGoalRecord {
    CrewGoalRecord {
        id: id.into(),
        project: "gaaaaa".into(),
        title: "Ship".into(),
        folder: "/repo".into(),
        session: None,
        lead: None,
        lead_provider: Provider::Claude,
        state: "idle".into(),
        lead_changes: "[]".into(),
        repository: None,
        branch: None,
        base: None,
        work_branch: None,
        worktree: None,
        landing: None,
        is_archived: false,
        created_at: at(1),
        updated_at: at(1),
    }
}

pub(crate) fn task(id: &str, goal: &str, state: &str) -> CrewTaskRecord {
    CrewTaskRecord {
        seq: 0,
        id: id.into(),
        goal: goal.into(),
        project: "gaaaaa".into(),
        title: format!("Task {id}"),
        reference: None,
        member: Some("maaaab".into()),
        member_name: "Front".into(),
        worker: "agent:a0001".into(),
        worker_name: "Codex".into(),
        model: None,
        effort: None,
        tier: None,
        state: state.into(),
        rank: 0,
        question: None,
        stop: None,
        outcome: None,
        summary: None,
        closed: (state == "closed").then(|| r#"{"how":"merged"}"#.to_owned()),
        changes: None,
        depends_on: "[]".into(),
        uses: "[]".into(),
        workspace: "own".into(),
        branch: None,
        base: None,
        worktree: None,
        session: None,
        has_transcript: false,
        is_read_only: false,
        created_at: at(1),
        started_at: None,
        settled_at: None,
        since: at(1),
        scope: "[]".into(),
        variant: None,
        forked_from: None,
        review: None,
        standing: None,
        hand_in: None,
        verification: None,
    }
}

pub(crate) fn with_goal() -> (tempfile::TempDir, Store, InstanceId) {
    let (dir, mut store, account) = store();
    store.save_crew_project(&project(account)).unwrap();
    store.save_crew_goal(&goal("oaaaaa")).unwrap();
    (dir, store, account)
}

#[test]
fn a_project_keeps_its_members_leads_first_with_their_workers_names() {
    let (_dir, mut store, account) = store();
    store.save_crew_project(&project(account)).unwrap();
    let saved = store.crew_project("gaaaaa").unwrap().unwrap();
    let members: Vec<(&str, &str)> = saved
        .members
        .iter()
        .map(|member| (member.id.as_str(), member.worker_name.as_str()))
        .collect();
    assert_eq!(members, [("maaaaa", "Work"), ("maaaab", "Codex")]);

    assert!(
        store
            .set_crew_handbook("gaaaaa", "notes", "user", at(5))
            .unwrap()
    );
    let mut changed = saved;
    changed.members.truncate(1);
    changed.name = Some("Editor".into());
    store.save_crew_project(&changed).unwrap();
    let saved = store.crew_projects().unwrap().remove(0);
    assert_eq!(saved.name.as_deref(), Some("Editor"));
    assert_eq!(saved.members.len(), 1);
    let handbook = store.crew_handbook("gaaaaa").unwrap().unwrap();
    assert_eq!(
        handbook.text, "notes",
        "saving a project keeps its handbook"
    );

    let mut write = |text: &str, by: &str| {
        store.set_crew_handbook("gaaaaa", text, by, at(6)).unwrap();
        store.crew_handbook("gaaaaa").unwrap().unwrap().before
    };
    assert_eq!(write("theirs", "lead").as_deref(), Some("notes"));
    assert_eq!(
        write("theirs again", "lead").as_deref(),
        Some("notes"),
        "the way back is to what the person wrote"
    );
    assert_eq!(write("mine", "user"), None);
    assert_eq!(write("theirs", "lead").as_deref(), Some("mine"));

    store.remove_host_agent("a0001").unwrap();
    assert!(store.delete_crew_project("gaaaaa").unwrap());
    assert!(!store.delete_crew_project("gaaaaa").unwrap());
}

#[test]
fn a_page_lists_newest_first_and_filters_by_state_member_and_words() {
    let (_dir, mut store, _) = with_goal();
    let tasks: Vec<(CrewTaskRecord, String)> = (0..10)
        .map(|index| {
            let state = if index < 6 { "closed" } else { "waiting" };
            let mut task = task(&format!("taaaa{index}"), "oaaaaa", state);
            task.title = format!("100% of {index}_x");
            task.reference = (index == 3).then(|| "ISSUE-7".into());
            (task, "s".repeat(32 * 1024))
        })
        .collect();
    let seqs = store.add_crew_tasks(&tasks).unwrap();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(store.open_crew_tasks().unwrap().len(), 4);
    assert_eq!(store.crew_closed_counts().unwrap(), [("oaaaaa".into(), 6)]);

    let mut filter = CrewTaskFilter {
        goal: Some("oaaaaa".into()),
        states: vec!["closed"],
        limit: 4,
        ..CrewTaskFilter::default()
    };
    let (page, total) = store.crew_task_page(&filter).unwrap();
    assert_eq!(total, 6);
    let ids: Vec<&str> = page.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(ids, ["taaaa5", "taaaa4", "taaaa3", "taaaa2"]);
    filter.before = page.last().map(|task| task.seq);
    let (page, total) = store.crew_task_page(&filter).unwrap();
    assert_eq!((page.len(), total), (2, 6));

    let of_both = |project: &str| CrewTaskFilter {
        project: Some(project.into()),
        goal: Some("oaaaaa".into()),
        states: vec!["closed"],
        limit: 100,
        ..CrewTaskFilter::default()
    };
    assert_eq!(store.crew_task_page(&of_both("gaaaaa")).unwrap().1, 6);
    assert_eq!(
        store.crew_task_page(&of_both("gbbbbb")).unwrap().1,
        0,
        "the project's and the goal's, both"
    );

    let words = |text: &str| CrewTaskFilter {
        project: Some("gaaaaa".into()),
        text: Some(text.into()),
        limit: 100,
        ..CrewTaskFilter::default()
    };
    assert_eq!(store.crew_task_page(&words("issue-7")).unwrap().1, 1);
    assert_eq!(store.crew_task_page(&words("100%")).unwrap().1, 10);
    assert_eq!(store.crew_task_page(&words("2_x")).unwrap().1, 1);
    assert_eq!(
        store.crew_task_page(&words("2%x")).unwrap().1,
        0,
        "no wildcards"
    );
    let closed = store
        .closed_crew_tasks(&["taaaa1".into(), "taaaa9".into(), "tzzzzz".into()])
        .unwrap();
    assert_eq!(closed.len(), 1);
}

#[test]
fn an_accounts_card_has_work_until_its_tasks_are_closed() {
    let (_dir, mut store, account) = with_goal();
    let work = |store: &Store, account| {
        Provider::ALL.map(|provider| store.has_crew_work(account, provider).unwrap())
    };
    assert_eq!(work(&store, account), [false, false]);
    let mut given = task("taaaa1", "oaaaaa", "done");
    given.member = Some("maaaaa".into());
    store
        .add_crew_tasks(&[(given.clone(), String::new())])
        .unwrap();
    assert_eq!(work(&store, account), [true, false]);
    store
        .conn
        .execute(
            "UPDATE crew_members SET provider = 'codex' WHERE id = 'maaaaa'",
            [],
        )
        .unwrap();
    assert_eq!(work(&store, account), [false, true]);
    assert_eq!(work(&store, InstanceId::generate()), [false, false]);
    // Its card is Claude's again, and the conversation it goes on in is still with Codex.
    let mut saved = store.crew_project("gaaaaa").unwrap().unwrap();
    assert_eq!(saved.members[0].worker, TeamWorkerRecord::Codex(account));
    saved.members[0].worker = TeamWorkerRecord::Account(account);
    store.save_crew_project(&saved).unwrap();
    given.worker = TeamWorkerRecord::Codex(account).key();
    store.save_crew_task(&given).unwrap();
    assert_eq!(work(&store, account), [true, true]);
    given.state = "closed".into();
    given.closed = Some(r#"{"how":"merged"}"#.into());
    store.save_crew_task(&given).unwrap();
    assert_eq!(work(&store, account), [false, false]);
}

#[test]
fn a_task_whose_card_is_gone_keeps_no_account_busy() {
    let (_dir, mut store, account) = with_goal();
    let mut saved = store.crew_project("gaaaaa").unwrap().unwrap();
    let card = member("mcodex", "Codex", TeamWorkerRecord::Codex(account), false);
    saved.members.push(card);
    store.save_crew_project(&saved).unwrap();
    let mut given = task("taaaa1", "oaaaaa", "stopped");
    given.member = Some("mcodex".into());
    given.worker = TeamWorkerRecord::Codex(account).key();
    store.add_crew_tasks(&[(given, String::new())]).unwrap();
    assert!(store.has_crew_work(account, Provider::Codex).unwrap());
    saved.members.retain(|member| member.id != "mcodex");
    store.save_crew_project(&saved).unwrap();
    assert!(!store.has_crew_work(account, Provider::Codex).unwrap());
}

/// An account's two are two workers, on cards of their own and as the lead of a goal.
#[test]
fn a_card_and_a_goal_keep_which_of_an_accounts_two_they_are() {
    let (_dir, mut store, account) = store();
    let mut project = project(account);
    let card = member("mcodex", "Other", TeamWorkerRecord::Codex(account), false);
    project.members.push(card);
    store.save_crew_project(&project).unwrap();
    let cards = |store: &Store| -> Vec<(TeamWorkerRecord, String)> {
        let saved = store.crew_project("gaaaaa").unwrap().unwrap();
        let cards = saved.members.into_iter();
        cards.map(|card| (card.worker, card.worker_name)).collect()
    };
    let agent = TeamWorkerRecord::Agent("a0001".into());
    let expected = |claude: &str, codex: &str| {
        [
            (TeamWorkerRecord::Account(account), claude.to_owned()),
            (agent.clone(), "Codex".to_owned()),
            (TeamWorkerRecord::Codex(account), codex.to_owned()),
        ]
    };
    let has = |store: &Store, claude: bool, codex: bool| {
        let sql = "UPDATE instances SET has_claude = ?1, has_codex = ?2";
        store.conn.execute(sql, [claude, codex]).unwrap();
    };
    has(&store, true, true);
    assert_eq!(cards(&store), expected("Work · Claude", "Work · Codex"));
    // Written again as it was read, each stays what it is.
    let saved = store.crew_project("gaaaaa").unwrap().unwrap();
    store.save_crew_project(&saved).unwrap();
    assert_eq!(cards(&store), expected("Work · Claude", "Work · Codex"));
    let provider_of = |store: &Store, id: &str| -> String {
        let sql = "SELECT provider FROM crew_members WHERE id = ?1";
        store.conn.query_row(sql, [id], |row| row.get(0)).unwrap()
    };
    let kept = ["maaaaa", "maaaab", "mcodex"].map(|id| provider_of(&store, id));
    assert_eq!(kept, ["claude", "claude", "codex"]);
    has(&store, false, true);
    assert_eq!(cards(&store), expected("Work · Claude", "Work"));
    // Its Codex was taken off: the card left of it still says whose it was.
    has(&store, true, false);
    assert_eq!(cards(&store), expected("Work", "Work · Codex"));

    let mut led = goal("oaaaaa");
    store.save_crew_goal(&led).unwrap();
    for provider in [Provider::Codex, Provider::Claude] {
        (led.lead, led.lead_provider) = (Some(account), provider);
        store.save_crew_goal(&led).unwrap();
        assert_eq!(store.crew_goals().unwrap(), [led.clone()]);
    }
}

#[test]
fn a_task_added_with_anothers_change_is_kept_with_it_or_not_at_all() {
    let (_dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[(task("taaaaa", "oaaaaa", "done"), "spec".into())])
        .unwrap();
    let mut author = store.crew_task("taaaaa").unwrap().unwrap();
    author.verification = Some(r#"{"state":"waiting","review":"tbbbbb"}"#.into());
    let review = (task("tbbbbb", "oaaaaa", "waiting"), "look".to_owned());
    store
        .add_crew_tasks_saving(std::slice::from_ref(&review), Some(&author))
        .unwrap();
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap(), author);
    assert!(store.crew_task("tbbbbb").unwrap().is_some());

    // The same review again fails: the change to the author goes with it.
    let mut again = author.clone();
    again.verification = Some(r#"{"state":"passed"}"#.into());
    assert!(
        store
            .add_crew_tasks_saving(&[review], Some(&again))
            .is_err()
    );
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap(), author);
}

#[test]
fn a_tasks_changes_texts_and_history_are_kept() {
    let (_dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[(task("taaaaa", "oaaaaa", "waiting"), "spec".into())])
        .unwrap();
    let mut changed = store.crew_task("taaaaa").unwrap().unwrap();
    changed.state = "done".into();
    changed.outcome = Some("succeeded".into());
    changed.started_at = Some(at(9));
    changed.verification = Some(r#"{"state":"passed","member":"maaaab"}"#.into());
    store.save_crew_task(&changed).unwrap();
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap(), changed);
    store.set_crew_task_report("taaaaa", "report").unwrap();
    assert_eq!(
        store.crew_task_texts("taaaaa").unwrap(),
        Some(("spec".into(), Some("report".into())))
    );
    for index in 0..i64::from(MAX_CREW_HISTORY) + 5 {
        let entry = CrewHistoryRecord {
            at: at(index),
            speaker: None,
            what: "note".into(),
            text: Some(index.to_string()),
            plugin: None,
        };
        store.add_crew_history("taaaaa", &entry).unwrap();
    }
    let history = store.crew_history("taaaaa").unwrap();
    assert_eq!(history.len(), MAX_CREW_HISTORY as usize);
    assert_eq!(history[0].text.as_deref(), Some("5"), "the oldest go");
}

#[test]
fn a_task_moves_to_another_goal_of_its_project_only() {
    let (_dir, mut store, _) = with_goal();
    store.save_crew_goal(&goal("obbbbb")).unwrap();
    let mut done = task("taaaaa", "oaaaaa", "done");
    done.settled_at = Some(at(5));
    store.add_crew_tasks(&[(done, "spec".into())]).unwrap();
    let line = |id: &str, state: &str| CrewAskRecord {
        id: id.into(),
        goal: "oaaaaa".into(),
        task: Some("taaaaa".into()),
        kind: "report".into(),
        body: r#"{"text":"Rotate the key."}"#.into(),
        state: state.into(),
        answer: None,
        answered_by: None,
        created_at: at(4),
        answered_at: None,
        plugin: None,
    };
    store.add_crew_ask(&line("qaaaaa", "open")).unwrap();
    store.add_crew_ask(&line("qbbbbb", "dismissed")).unwrap();
    assert_eq!(store.crew_goal_settled_at("obbbbb").unwrap(), None);
    let moved = |second| CrewHistoryRecord {
        at: at(second),
        speaker: Some("lead".into()),
        what: "moved".into(),
        text: Some("to goal “B” (obbbbb)".into()),
        plugin: None,
    };

    assert!(
        store
            .set_crew_task_goal("taaaaa", "obbbbb", &moved(9))
            .unwrap()
    );
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap().goal, "obbbbb");
    let goal_of = |store: &Store, ask: &str| store.crew_ask(ask).unwrap().unwrap().goal;
    assert_eq!(
        goal_of(&store, "qaaaaa"),
        "obbbbb",
        "an open ask goes along"
    );
    assert_eq!(goal_of(&store, "qbbbbb"), "oaaaaa", "a settled one stays");
    assert_eq!(store.crew_history("taaaaa").unwrap(), [moved(9)]);
    assert_eq!(
        store.crew_goal_settled_at("obbbbb").unwrap(),
        Some(at(9)),
        "new work for the goal it came to"
    );
    assert_eq!(store.crew_goal_settled_at("oaaaaa").unwrap(), None);

    assert!(
        !store
            .set_crew_task_goal("taaaaa", "onone0", &moved(10))
            .unwrap()
    );
    assert!(
        !store
            .set_crew_task_goal("tnone0", "oaaaaa", &moved(10))
            .unwrap()
    );
    assert_eq!(store.crew_task("taaaaa").unwrap().unwrap().goal, "obbbbb");
    assert_eq!(store.crew_history("taaaaa").unwrap().len(), 1);

    for index in 0..i64::from(MAX_CREW_HISTORY) {
        let entry = CrewHistoryRecord {
            at: at(1),
            speaker: None,
            what: "note".into(),
            text: Some(index.to_string()),
            plugin: None,
        };
        store.add_crew_history("taaaaa", &entry).unwrap();
    }
    let history = store.crew_history("taaaaa").unwrap();
    assert_eq!(history.len(), MAX_CREW_HISTORY as usize + 1);
    assert_eq!(history[0], moved(9), "when it moved stays");
    assert_eq!(store.crew_goal_settled_at("obbbbb").unwrap(), Some(at(9)));
}

#[test]
fn unread_messages_keep_their_pictures_until_read() {
    let (_dir, mut store, _) = with_goal();
    store
        .add_crew_tasks(&[(task("taaaaa", "oaaaaa", "waiting"), String::new())])
        .unwrap();
    let image = CrewImageRecord {
        media_type: "image/png".into(),
        view: "{}".into(),
        data: vec![1, 2, 3],
    };
    store
        .add_crew_message(&CrewMessageRecord {
            id: "s1".into(),
            task: "taaaaa".into(),
            speaker: "you".into(),
            text: "look".into(),
            images: vec![image.clone()],
            at: at(1),
        })
        .unwrap();
    assert_eq!(store.crew_messages().unwrap()[0].images, [], "read apart");
    assert_eq!(store.crew_message_images("s1").unwrap(), [image]);
    store.remove_crew_message("s1").unwrap();
    assert!(store.crew_messages().unwrap().is_empty());
    assert!(store.crew_message_images("s1").unwrap().is_empty());
}

#[test]
fn news_lineups_pause_and_rests_are_kept() {
    let (_dir, mut store, _) = with_goal();
    let news = |text: &str, wakes| CrewNewsRecord {
        id: 0,
        goal: "oaaaaa".into(),
        kind: "done".into(),
        task: None,
        body: text.into(),
        wakes,
        at: at(1),
    };
    let first = store.add_crew_news(&news("1", true)).unwrap();
    let second = store.add_crew_news(&news("2", false)).unwrap();
    assert_eq!(store.crew_news(Some("oaaaaa")).unwrap().len(), 2);
    store.remove_crew_news(&[first]).unwrap();
    assert_eq!(store.crew_news(None).unwrap()[0].id, second);

    let lineup = |id: &str| CrewLineupRecord {
        id: id.into(),
        project: "gaaaaa".into(),
        goal: "oaaaaa".into(),
        conversation: "c".into(),
        body: "{}".into(),
        applied: None,
        state: "pending".into(),
        decided_by: None,
        created_at: at(2),
        decided_at: None,
    };
    assert!(store.add_crew_lineup(&lineup("laaaaa")).unwrap().is_empty());
    let superseded = store.add_crew_lineup(&lineup("laaaab")).unwrap();
    assert_eq!(superseded[0].state, "superseded");
    let decided = store
        .decide_crew_lineup("laaaab", "applied", "user", at(3), Some("[]"))
        .unwrap()
        .unwrap();
    assert_eq!(decided.applied.as_deref(), Some("[]"));
    assert_eq!(
        store
            .decide_crew_lineup("laaaab", "dismissed", "user", at(4), None)
            .unwrap(),
        None
    );
    assert_eq!(store.crew_lineups("gaaaaa", at(0)).unwrap().len(), 2);

    assert_eq!(store.crew_pause().unwrap(), None);
    store.set_crew_pause(Some(at(7))).unwrap();
    store.set_crew_pause(Some(at(8))).unwrap();
    assert_eq!(store.crew_pause().unwrap(), Some(at(7)), "since the first");
    store.set_crew_pause(None).unwrap();
    assert_eq!(store.crew_pause().unwrap(), None);

    let rest = CrewWorkerStateRecord {
        worker: "agent:a0001".into(),
        state: "resting".into(),
        until: Some(at(9)),
        problem: None,
        detail: Some("limit".into()),
        since: at(1),
    };
    store.save_crew_worker_state(&rest).unwrap();
    assert_eq!(store.crew_worker_states().unwrap(), [rest]);
    store.clear_crew_worker_state("agent:a0001").unwrap();
    assert!(store.crew_worker_states().unwrap().is_empty());
}

#[test]
fn the_conversion_writes_everything_once() {
    let (_dir, mut store, account) = store();
    assert!(!store.is_crew_converted().unwrap());
    let conversion = CrewConversion {
        projects: vec![project(account)],
        handbooks: vec![("gaaaaa".into(), "notes".into(), "lead".into(), at(2))],
        goals: vec![goal("oaaaaa")],
        tasks: vec![CrewConvertedTask {
            task: task("tabcd", "oaaaaa", "stopped"),
            spec: "spec".into(),
            report: Some("report".into()),
            history: vec![CrewHistoryRecord {
                at: at(1),
                speaker: None,
                what: "created".into(),
                text: None,
                plugin: None,
            }],
            message: None,
        }],
        news: Vec::new(),
        paused: Some(at(2)),
    };
    assert!(store.convert_to_crew(&conversion, at(3)).unwrap());
    assert_eq!(store.crew_pause().unwrap(), Some(at(2)));
    assert!(store.is_crew_converted().unwrap());
    assert_eq!(store.crew_converted_teams().unwrap(), ["gaaaaa"]);
    assert!(!store.convert_to_crew(&conversion, at(4)).unwrap());
    assert_eq!(store.crew_projects().unwrap().len(), 1);
    assert_eq!(
        store
            .crew_handbook("gaaaaa")
            .unwrap()
            .unwrap()
            .by
            .as_deref(),
        Some("lead")
    );
    assert_eq!(store.crew_history("tabcd").unwrap().len(), 1);
    assert!(store.is_crew_task_id_taken("tabcd").unwrap());

    // A conversion that cannot be written whole leaves nothing and is tried again.
    let (_dir, mut store, _) = self::store();
    let mut broken = conversion;
    broken.tasks[0].task.goal = "onothe".into();
    assert!(store.convert_to_crew(&broken, at(3)).is_err());
    assert!(!store.is_crew_converted().unwrap());
    assert!(store.crew_projects().unwrap().is_empty());
    assert_eq!(store.crew_pause().unwrap(), None);
}

/// Nothing a project's deletion clears outlives 「移除所有資料」.
#[test]
fn a_reset_clears_what_is_kept_of_projects_beside_them() {
    let (_dir, mut store, account) = store();
    let conversion = CrewConversion {
        projects: vec![project(account)],
        ..CrewConversion::default()
    };
    assert!(store.convert_to_crew(&conversion, at(3)).unwrap());
    store
        .set_crew_handbook("gaaaaa", "Run just check.", "user", at(4))
        .unwrap();
    store
        .set_crew_handbook("gaaaaa", "Run just test.", "lead", at(5))
        .unwrap();
    store.agree_crew_cleanup("gaaaaa", at(6)).unwrap();
    store.erase(&[account], &[]).unwrap();
    let kept: Vec<String> = {
        let mut statement = store.conn.prepare("SELECT key FROM crew_meta").unwrap();
        let keys = statement.query_map([], |row| row.get(0)).unwrap();
        keys.collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(kept, ["converted_at"]);
    assert!(store.is_crew_converted().unwrap());
    assert!(store.crew_converted_teams().unwrap().is_empty());
}

/// A project is called after its account only while it has neither a name nor a folder.
#[test]
fn a_project_called_after_its_account_gets_a_name_before_the_account_goes() {
    let (_dir, mut store, account) = store();
    let plain = CrewProjectRecord {
        from_account: Some(account),
        folders: "[]".into(),
        members: Vec::new(),
        ..project(account)
    };
    let others = [
        ("gnamed", Some("Editor"), "[]"),
        ("gplace", None, r#"["/repo"]"#),
    ];
    store.save_crew_project(&plain).unwrap();
    for (id, name, folders) in others {
        let other = CrewProjectRecord {
            id: id.into(),
            name: name.map(str::to_owned),
            folders: folders.into(),
            ..plain.clone()
        };
        store.save_crew_project(&other).unwrap();
    }
    let named = store.name_crew_projects_of_account(account, "Work 的專案");
    assert_eq!(named.unwrap(), 1);
    store.delete_instance(account, false).unwrap();
    let name = |id: &str| store.crew_project(id).unwrap().unwrap().name;
    assert_eq!(name("gaaaaa").as_deref(), Some("Work 的專案"));
    assert_eq!(name("gnamed").as_deref(), Some("Editor"));
    assert_eq!(name("gplace"), None, "its folder names it");
}

/// What tasks of before the rewrite left is nobody's to clean up before the person agreed.
#[test]
fn old_tasks_worktrees_are_listed_until_the_person_agrees() {
    let (_dir, mut store, _account) = with_goal();
    let closed = |id: &str, worktree: Option<&str>| {
        let mut task = task(id, "oaaaaa", "closed");
        task.worktree = worktree.map(str::to_owned);
        (task, "spec".to_owned())
    };
    let tasks = [
        closed("told1", Some("/repo/.claude/worktrees/cm-a-told1")),
        closed("told2", Some("/repo/.claude/worktrees/cm-a-told2")),
        closed("told3", None),
        closed("tnew01", Some("/repo/.claude/worktrees/cm-a-tnew01")),
        closed("tnew02", Some("/repo/.claude/worktrees/cm-a-tnew02")),
    ];
    let seqs = store.add_crew_tasks(&tasks).unwrap();
    store
        .add_crew_history(
            "told1",
            &CrewHistoryRecord {
                at: at(2),
                speaker: None,
                what: "kept".into(),
                text: Some("a secret".into()),
                plugin: None,
            },
        )
        .unwrap();
    let swept = |store: &Store, after| -> Vec<String> {
        let found = store.crew_tasks_with_worktrees(after, 2).unwrap();
        found.into_iter().map(|task| task.id).collect()
    };
    assert_eq!(swept(&store, 0), ["tnew01", "tnew02"]);
    assert_eq!(swept(&store, seqs[3]), ["tnew02"], "a page at a time");
    assert!(!store.is_crew_cleanup_agreed("gaaaaa").unwrap());
    let (old, total) = store.crew_old_worktrees("gaaaaa", 1).unwrap();
    assert_eq!(total, 2);
    assert_eq!(
        (old[0].id.as_str(), old[0].kept.as_deref()),
        ("told1", Some("a secret"))
    );
    assert!(store.crew_old_worktrees("gbbbbb", 9).unwrap().0.is_empty());

    store.agree_crew_cleanup("gaaaaa", at(3)).unwrap();
    store.agree_crew_cleanup("gaaaaa", at(4)).unwrap();
    assert!(store.is_crew_cleanup_agreed("gaaaaa").unwrap());
    assert!(!store.is_crew_cleanup_agreed("gbbbbb").unwrap());
    assert_eq!(swept(&store, 0), ["told1", "told2"]);
    store
        .forget_crew_worktree("told1", "/repo/.claude/worktrees/cm-a-told1")
        .unwrap();
    assert_eq!(store.crew_old_worktrees("gaaaaa", 9).unwrap().1, 1);
    store.delete_crew_project("gaaaaa").unwrap();
    assert!(!store.is_crew_cleanup_agreed("gaaaaa").unwrap());
}

#[test]
fn an_answer_to_a_phone_is_kept_until_it_is_too_old() {
    let (_dir, mut store, account) = store();
    store
        .keep_crew_answer("k1", "first", at(10), at(0))
        .unwrap();
    store
        .keep_crew_answer("k2", "other", at(20), at(0))
        .unwrap();
    assert_eq!(
        store.crew_answer("k1", at(10)).unwrap().as_deref(),
        Some("first")
    );
    assert_eq!(store.crew_answer("k1", at(11)).unwrap(), None, "too old");
    assert_eq!(store.crew_answer("k", at(0)).unwrap(), None);
    store
        .keep_crew_answer("k1", "again", at(30), at(15))
        .unwrap();
    assert_eq!(
        store.crew_answer("k1", at(0)).unwrap().as_deref(),
        Some("again")
    );
    store.keep_crew_answer("k3", "new", at(40), at(25)).unwrap();
    assert_eq!(store.crew_answer("k2", at(0)).unwrap(), None, "let go of");
    // What else is kept beside the projects stays.
    store.save_crew_project(&project(account)).unwrap();
    store.agree_crew_cleanup("gaaaaa", at(6)).unwrap();
    store.keep_crew_answer("k4", "new", at(90), at(80)).unwrap();
    assert!(store.is_crew_cleanup_agreed("gaaaaa").unwrap());
}

#[test]
fn what_phones_were_told_goals_wait_for_is_kept_until_it_is_written_again() {
    let (_dir, mut store, account) = store();
    assert_eq!(store.crew_told().unwrap(), None);
    store.keep_crew_told("{\"oaaaaa\":\"no_lead\"}").unwrap();
    store.keep_crew_answer("k1", "x", at(90), at(80)).unwrap();
    assert_eq!(
        store.crew_told().unwrap().as_deref(),
        Some("{\"oaaaaa\":\"no_lead\"}")
    );
    store.keep_crew_told("{}").unwrap();
    assert_eq!(store.crew_told().unwrap().as_deref(), Some("{}"));
    store.erase(&[account], &[]).unwrap();
    assert_eq!(store.crew_told().unwrap(), None);
}

#[test]
fn what_the_crew_opened_is_known_until_its_project_goes() {
    let (_dir, mut store, account) = with_goal();
    let mut working = task("taaaaa", "oaaaaa", "working");
    working.worker = format!("account:{account}");
    working.session = Some("s1".into());
    // This computer's own Claude Code works on this one: not listed among the accounts', but
    // the crew's all the same.
    let mut here = task("tbbbbb", "oaaaaa", "working");
    here.session = Some("S9".into());
    store
        .add_crew_tasks(&[(working, "Do it.".into()), (here, "Do that.".into())])
        .unwrap();
    store.keep_crew_session("S2", "taaaaa").unwrap();
    // As earlier versions kept it.
    store.keep_crew_session("s2", "oaaaaa").unwrap();
    store.keep_crew_session("s1", "taaaaa").unwrap();
    store.keep_crew_session("s3", "tccccc").unwrap();
    let mut sessions = store.crew_sessions().unwrap();
    sessions.sort();
    assert_eq!(sessions, ["s1", "s2", "s3"]);
    for session in ["s1", "s2", "S2", "s3", "s9"] {
        assert!(store.is_crew_session(session).unwrap(), "{session}");
    }
    assert!(!store.is_crew_session("s4").unwrap());
    let ids = ["oaaaaa", "taaaaa", "tbbbbb"].map(str::to_owned);
    assert_eq!(store.crew_work_ids().unwrap(), ids.into());
    assert_eq!(store.crew_sessions_since(at(7)).unwrap(), at(7));
    assert_eq!(store.crew_sessions_since(at(9)).unwrap(), at(7));
    store.delete_crew_project("gaaaaa").unwrap();
    assert_eq!(store.crew_sessions().unwrap(), ["s3"], "another's stays");
    assert!(!store.is_crew_session("s1").unwrap());
}

#[test]
fn a_closed_tasks_conversations_are_known_by_when_it_was_closed() {
    let (_dir, mut store, _account) = with_goal();
    let closed = |id: &str, since: i64| {
        let mut closed = task(id, "oaaaaa", "closed");
        closed.since = at(since);
        (closed, "Do it.".to_owned())
    };
    let mut open = task("tddddd", "oaaaaa", "done");
    open.since = at(20);
    store
        .add_crew_tasks(&[
            closed("taaaaa", 10),
            closed("tbbbbb", 20),
            closed("tccccc", 30),
            (open, "Do it.".into()),
        ])
        .unwrap();
    // One was given to another member in between: its earlier conversation counts too.
    for (session, task) in [
        ("s1", "taaaaa"),
        ("s2", "tbbbbb"),
        ("S3", "tbbbbb"),
        ("s4", "tccccc"),
        ("s5", "tddddd"),
        ("s6", "oaaaaa"),
    ] {
        store.keep_crew_session(session, task).unwrap();
    }
    let found = |store: &Store, after, until, limit| {
        store
            .closed_crew_sessions(at(after), at(until), limit)
            .unwrap()
            .into_iter()
            .map(|found| (found.session, found.task, found.closed_at))
            .collect::<Vec<_>>()
    };
    let of = |session: &str, task: &str, closed| (session.to_owned(), task.to_owned(), at(closed));
    let all = [
        of("s4", "tccccc", 30),
        of("s2", "tbbbbb", 20),
        of("s3", "tbbbbb", 20),
        of("s1", "taaaaa", 10),
    ];
    assert_eq!(found(&store, 0, 30, 9), all);
    assert_eq!(found(&store, 0, 30, 1), all[..1]);
    assert_eq!(found(&store, 10, 29, 9), all[1..3], "after, and until");
}
