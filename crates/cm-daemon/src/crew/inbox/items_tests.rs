use std::collections::HashSet;

use cm_proto::{
    CrewAdvice, CrewAsk, CrewGoalWaiting, CrewHandIn, CrewHandInCommands, CrewHandInState,
    CrewHandbook, CrewLanding, CrewMember, CrewPassedOn, CrewProject, CrewQuestion, CrewQuestionTo,
    CrewUrgency, CrewWait, CrewWiderFolder, TeamColor, TeamMemberRef, TeamRoleAvatar,
};
use cm_store::CrewGoalRecord;
use pretty_assertions::assert_eq;
use tokio::time::Instant;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::directory::Project;
use crate::crew::inbox::PendingLineup;
use crate::crew::workers::Worker;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn member() -> CrewMember {
    CrewMember {
        id: "maaaaa".into(),
        name: "Front".into(),
        avatar: TeamRoleAvatar::Text {
            text: "F".into(),
            color: TeamColor::Slate,
        },
        worker: TeamMemberRef::Agent("a0001".into()),
        worker_name: String::new(),
        is_lead: false,
        model: None,
        effort: None,
        tier: None,
        seats: 1,
        note: None,
        engine: None,
        is_held: false,
        spec_template: Vec::new(),
        handbook_sections: Vec::new(),
        held_by: None,
        is_verifier: false,
    }
}

fn goal(id: &str) -> Goal {
    Goal::from_record(CrewGoalRecord {
        id: id.into(),
        project: "gaaaaa".into(),
        title: format!("Goal {id}"),
        folder: "/w".into(),
        session: None,
        lead: None,
        lead_provider: cm_model::Provider::default(),
        state: "idle".into(),
        lead_changes: "[]".into(),
        repository: None,
        branch: None,
        base: None,
        work_branch: None,
        worktree: None,
        landing: None,
        is_archived: false,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: at(50),
    })
}

fn state(goals: &[&str], tasks: Vec<Task>, ask_before_landing: bool) -> State {
    let mut state = State {
        projects: vec![Project {
            view: CrewProject {
                id: "gaaaaa".into(),
                name: None,
                from_account: None,
                folders: Vec::new(),
                members: vec![member()],
                capacities: Vec::new(),
                ask_before_landing,
                hand_in: None,
                keep_merged_worktrees: false,
                spare_worktrees: 0,
                member_commands: Vec::new(),
                member_read_folders: Vec::new(),
                machine_command: None,
                dashboard_command: None,
                leads_open_goals: true,
                max_open_goals: 12,
                board: cm_proto::CrewBoardMode::On,
                board_ignored: Vec::new(),
                default_verifier: None,
                news_minutes: 5,
                max_watches: 32,
                switch_codex_accounts: false,
                created_at: Timestamp::UNIX_EPOCH,
                updated_at: Timestamp::UNIX_EPOCH,
            },
            handbook: CrewHandbook {
                project: "gaaaaa".into(),
                text: String::new(),
                updated_at: None,
                by: None,
                before: None,
            },
        }],
        ..State::default()
    };
    for id in goals {
        state.goals.insert((*id).to_owned(), goal(id));
    }
    for task in tasks {
        state.tasks.insert(task.id.clone(), task);
    }
    state
}

fn asking(id: &str, to: CrewQuestionTo, command: Option<&str>) -> Task {
    let mut task = task(id);
    task.state = CrewTaskState::Asking;
    task.question = Some(CrewQuestion {
        id: "q1".into(),
        text: "Which one?".into(),
        options: vec!["a".into()],
        to,
        at: at(10),
        command: command.map(str::to_owned),
        kind: None,
        summary: None,
        passed_on: None,
        reminded: None,
        script: None,
        is_once_only: false,
    });
    task
}

fn resting(id: &str, goal: &str, since: i64) -> Task {
    let mut task = task(id);
    task.goal = goal.into();
    task.since = at(since);
    task.live.wait = Some(CrewWait::of(CrewWaitReason::Resting));
    task
}

fn handed_in(id: &str, state: CrewHandInState, reason: Option<&str>, by_hand: bool) -> Task {
    let mut task = task(id);
    task.state = CrewTaskState::Done;
    task.settled_at = Some(at(10));
    task.hand_in = Some(CrewHandIn {
        state,
        id: None,
        position: None,
        reason: reason.map(str::to_owned),
        commit: None,
        merged_commit: None,
        by_hand,
        is_released: false,
        at: at(20),
        checked_at: None,
        returned: 0,
    });
    task
}

fn trouble(state: &mut State, problem: CrewProblem) {
    let worker = Worker {
        kind: Kind::Unavailable {
            problem,
            since: jiff::Timestamp::now(),
            check_at: Instant::now(),
            wait: std::time::Duration::from_secs(60),
            is_seen_ended: false,
            is_trying: false,
        },
        detail: "no".into(),
        told: HashSet::new(),
    };
    let sign_in = SignIn::from(TeamMemberRef::Agent("a0001".into()));
    state.workers.insert(sign_in, worker);
}

fn kinds(of: &OfGoal) -> Vec<(CrewInboxKind, &str)> {
    of.items
        .iter()
        .map(|item| (item.kind, item.key.as_str()))
        .collect()
}

#[test]
fn only_what_is_asked_of_the_person_is_theirs() {
    let tasks = vec![
        asking("taaaa1", CrewQuestionTo::You, None),
        asking("taaaa2", CrewQuestionTo::Lead, None),
        asking("taaaa3", CrewQuestionTo::You, Some("git push")),
    ];
    let state = state(&["oaaaaa"], tasks, false);
    let goal = &state.goals["oaaaaa"];
    let of = state.goal_inbox(goal);
    assert_eq!(
        kinds(&of),
        [
            (CrewInboxKind::Question, "question:taaaa1:q1"),
            (CrewInboxKind::Approval, "approval:taaaa3:q1"),
        ]
    );
    assert_eq!(of.items[1].detail.as_deref(), Some("git push"));
    assert_eq!(of.items[0].options, ["a"]);
    assert_eq!(state.needs_you(goal), 2);
    assert_eq!(state.counts(goal).needs_you, 2);
    assert_eq!(state.counts(goal).for_lead, 1);
}

#[test]
fn a_command_the_lead_had_first_is_the_persons_once_passed_on() {
    let mut passed = asking("taaaa1", CrewQuestionTo::Lead, Some("git push"));
    if let Some(question) = &mut passed.question {
        question.summary = Some("Pushes the branch.".into());
        question.passed_on = Some(CrewPassedOn {
            advice: Some(CrewAdvice {
                approve: true,
                note: Some("Fine.".into()),
            }),
            at: at(700),
        });
    }
    let waiting = asking("taaaa2", CrewQuestionTo::Lead, Some("make deploy"));
    let state = state(&["oaaaaa"], vec![passed, waiting], false);
    let goal = &state.goals["oaaaaa"];
    let of = state.goal_inbox(goal);
    assert_eq!(
        kinds(&of),
        [(CrewInboxKind::Approval, "approval:taaaa1:q1")]
    );
    let item = &of.items[0];
    assert_eq!(item.summary.as_deref(), Some("Pushes the branch."));
    let advice = item
        .passed_on
        .as_ref()
        .and_then(|passed| passed.advice.as_ref());
    assert_eq!(advice.map(|advice| advice.approve), Some(true));
    assert_eq!(item.at, at(700), "the person's since it was passed on");
    assert_eq!(state.needs_you(goal), 1);
    assert_eq!(state.counts(goal).for_lead, 1);
}

/// The notice window tells of them, as nothing in the inbox does.
#[test]
fn a_hand_in_that_waits_for_the_person_stands_beside_the_inbox() {
    let tasks = vec![
        handed_in("taaaa1", CrewHandInState::Queued, None, true),
        handed_in("taaaa2", CrewHandInState::Merged, Some("not here"), false),
        handed_in("taaaa3", CrewHandInState::Queued, None, false),
        handed_in("taaaa4", CrewHandInState::Merged, None, false),
        asking("taaaa5", CrewQuestionTo::You, None),
    ];
    let state = state(&["oaaaaa", "obbbbb"], tasks, false);
    let goal = &state.goals["oaaaaa"];
    let of = state.goal_inbox(goal);
    assert_eq!(
        kinds(&of),
        [(CrewInboxKind::Question, "question:taaaa5:q1")]
    );
    let beside: Vec<&str> = state
        .beside(goal, &of)
        .map(|task| task.id.as_str())
        .collect();
    assert_eq!(beside, ["taaaa1", "taaaa2"]);
    assert_eq!(state.needs_you(goal), 3);
    let other = &state.goals["obbbbb"];
    assert_eq!(state.beside(other, &OfGoal::default()).count(), 0);
}

#[test]
fn a_signed_out_worker_is_one_thing_however_many_wait_for_it() {
    let tasks = vec![
        resting("taaaa1", "oaaaaa", 30),
        resting("taaaa2", "oaaaaa", 20),
        resting("taaaa3", "obbbbb", 10),
    ];
    let mut state = state(&["oaaaaa", "obbbbb"], tasks, false);
    trouble(&mut state, CrewProblem::SignedOut);
    let goal = &state.goals["oaaaaa"];
    let of = state.goal_inbox(goal);
    assert_eq!(kinds(&of), [(CrewInboxKind::SignIn, "sign_in:agent:a0001")]);
    assert_eq!(of.items[0].at, at(20));
    assert_eq!(of.covered.len(), 2);
    assert_eq!(state.needs_you(goal), 1);
    let all = state.project_inbox("gaaaaa");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].at, at(10));

    // Nothing in the inbox says it, so the tasks themselves are counted.
    trouble(&mut state, CrewProblem::VersionNotAllowed);
    let goal = &state.goals["oaaaaa"];
    assert!(state.goal_inbox(goal).items.is_empty());
    assert_eq!(state.needs_you(goal), 2);
}

#[test]
fn settings_that_do_not_load_are_one_card_while_tries_come_and_go() {
    let tasks = vec![
        resting("taaaa1", "oaaaaa", 30),
        resting("taaaa2", "oaaaaa", 20),
    ];
    let mut state = state(&["oaaaaa"], tasks, false);
    trouble(&mut state, CrewProblem::OrgSettings);
    let card = [(CrewInboxKind::OrgSettings, "org_settings:agent:a0001")];
    let goal = &state.goals["oaaaaa"];
    assert_eq!(kinds(&state.goal_inbox(goal)), card);
    assert_eq!(state.needs_you(goal), 1);
    // A try is under way: nothing says yet that they load now.
    let worker = state.workers.values_mut().next().unwrap();
    if let Kind::Unavailable { is_trying, .. } = &mut worker.kind {
        *is_trying = true;
    }
    assert_eq!(kinds(&state.goal_inbox(&state.goals["oaaaaa"])), card);

    // A goal whose lead cannot start for it says the same, by its program's own words.
    state.tasks.clear();
    state.workers.clear();
    let goal = state.goals.get_mut("oaaaaa").unwrap();
    goal.state = CrewGoalState::Waiting;
    goal.waiting = Some(CrewGoalWaiting {
        reason: CrewGoalWaitReason::Unavailable,
        worker: Some(TeamMemberName {
            worker: TeamMemberRef::Agent("a0001".into()),
            name: "Claude".into(),
        }),
        until: None,
        detail: Some("Remote managed\nsettings could not be loaded".into()),
        why: None,
        short: None,
        wider: None,
    });
    assert_eq!(kinds(&state.goal_inbox(&state.goals["oaaaaa"])), card);
    let waiting = state.goals.get_mut("oaaaaa").unwrap().waiting.as_mut();
    waiting.unwrap().detail = Some("it ended".into());
    assert!(state.goal_inbox(&state.goals["oaaaaa"]).items.is_empty());
}

#[test]
fn a_folder_the_person_gives_is_an_item_of_the_task_that_needs_it() {
    let mut waiting = task("taaaa1");
    let folder = CrewWiderFolder {
        folder: cm_model::FolderId::generate(),
        path: "/w".into(),
        account: cm_model::InstanceId::generate(),
        name: "Lucky".into(),
    };
    waiting.live.wait = Some(CrewWait {
        wider: Some(folder.clone()),
        ..CrewWait::of(CrewWaitReason::Folder)
    });
    let state = state(&["oaaaaa"], vec![waiting], false);
    let goal = &state.goals["oaaaaa"];
    let of = state.goal_inbox(goal);
    assert_eq!(kinds(&of), [(CrewInboxKind::Folder, "folder:taaaa1")]);
    assert_eq!(of.items[0].folder, Some(folder));
    assert_eq!(state.needs_you(goal), 1);
}

#[test]
fn a_branch_to_land_waits_for_a_yes_once_nothing_is_open() {
    let landing = |state, problem| CrewLanding {
        state,
        into: "main".into(),
        ahead: 2,
        commit: None,
        at: None,
        by: None,
        problem,
        files: Vec::new(),
        dismissed: None,
    };
    let mut state = state(&["oaaaaa"], Vec::new(), true);
    let set = |state: &mut State, landing| {
        state.goals.get_mut("oaaaaa").unwrap().landing = Some(landing);
    };
    set(&mut state, landing(CrewLandingState::Open, None));
    let merge = [(CrewInboxKind::Merge, "merge:oaaaaa")];
    assert_eq!(kinds(&state.goal_inbox(&state.goals["oaaaaa"])), merge);

    // What the person set aside is no question of theirs.
    let problem = CrewLandingProblem::BranchChanged;
    let dismissed = CrewLanding {
        dismissed: Some(cm_proto::CrewLandingDismissed {
            problem,
            commit: None,
            at: at(1),
        }),
        ..landing(CrewLandingState::Blocked, Some(problem))
    };
    set(&mut state, dismissed);
    assert!(state.goal_inbox(&state.goals["oaaaaa"]).items.is_empty());
    assert_eq!(state.needs_you(&state.goals["oaaaaa"]), 0);
    set(&mut state, landing(CrewLandingState::Open, None));

    let open = task("taaaa1");
    state.tasks.insert(open.id.clone(), open);
    assert!(state.goal_inbox(&state.goals["oaaaaa"]).items.is_empty());
    let blocked = landing(
        CrewLandingState::Blocked,
        Some(CrewLandingProblem::AskFirst),
    );
    set(&mut state, blocked);
    assert_eq!(kinds(&state.goal_inbox(&state.goals["oaaaaa"])), merge);

    state.projects[0].view.hand_in = Some(CrewHandInCommands {
        command: "queue add".into(),
        status: None,
    });
    assert!(state.goal_inbox(&state.goals["oaaaaa"]).items.is_empty());
    state.projects[0].view.hand_in = None;

    let mut unasked = state;
    unasked.projects[0].view.ask_before_landing = false;
    assert!(
        unasked
            .goal_inbox(&unasked.goals["oaaaaa"])
            .items
            .is_empty()
    );
}

#[test]
fn what_the_goal_itself_waits_for_is_listed_and_an_archived_one_has_nothing() {
    let mut state = state(&["oaaaaa"], Vec::new(), false);
    {
        let goal = state.goals.get_mut("oaaaaa").unwrap();
        goal.asks = vec![CrewAsk {
            id: "k00001".into(),
            goal: "oaaaaa".into(),
            task: None,
            kind: CrewAskKind::Question,
            text: "Ship it?".into(),
            options: vec!["yes".into(), "no".into()],
            recommended: Some("yes".into()),
            at: at(1),
            urgency: CrewUrgency::High,
            due: Some(at(3601)),
            reminded: None,
        }];
        goal.lineups = vec![PendingLineup {
            id: "l00001".into(),
            intro: "Two members.".into(),
            at: at(2),
        }];
        goal.menu_since = Some(at(3));
        goal.card_since = Some(at(4));
    }
    let of = state.goal_inbox(&state.goals["oaaaaa"]);
    assert_eq!(
        kinds(&of),
        [
            (CrewInboxKind::Ask, "ask:k00001"),
            (CrewInboxKind::Lineup, "lineup:l00001"),
            (CrewInboxKind::LeadMenu, "menu:oaaaaa"),
            (CrewInboxKind::ChatCard, "card:oaaaaa"),
        ]
    );
    assert_eq!(of.items[0].recommended.as_deref(), Some("yes"));
    assert_eq!(
        (of.items[0].urgency, of.items[0].due),
        (CrewUrgency::High, Some(at(3601)))
    );
    assert_eq!(state.needs_you(&state.goals["oaaaaa"]), 4);

    state.goals.get_mut("oaaaaa").unwrap().is_archived = true;
    assert_eq!(state.needs_you(&state.goals["oaaaaa"]), 0);
}
