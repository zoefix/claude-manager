use cm_model::InstanceId;
use cm_proto::{CrewCapacity, CrewHandbook, CrewMember, CrewProject, TeamColor, TeamRoleAvatar};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::directory::Project;
use crate::team::scheduler::host::HostMemory;

const GIB: u64 = 1 << 30;

fn member(id: &str, worker: TeamMemberRef, seats: u32) -> CrewMember {
    CrewMember {
        id: id.into(),
        name: id.into(),
        avatar: TeamRoleAvatar::Text {
            text: "A".into(),
            color: TeamColor::Slate,
        },
        worker,
        worker_name: String::new(),
        is_lead: false,
        model: None,
        effort: None,
        tier: None,
        seats,
        note: None,
        engine: None,
        is_held: false,
        spec_template: Vec::new(),
        handbook_sections: Vec::new(),
        held_by: None,
        is_verifier: false,
    }
}

fn agent() -> TeamMemberRef {
    TeamMemberRef::Agent("a0001".into())
}

/// A project with one card of `seats`, and `count` tasks waiting for it.
fn state(seats: u32, count: usize) -> State {
    let mut state = State {
        projects: vec![Project {
            view: CrewProject {
                id: "gaaaaa".into(),
                name: None,
                from_account: None,
                folders: Vec::new(),
                members: vec![member("maaaaa", agent(), seats)],
                capacities: vec![CrewCapacity {
                    name: "Build".into(),
                    limit: 1,
                }],
                ask_before_landing: false,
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
    for index in 0..count {
        let mut task = task(&format!("taaaa{index}"));
        task.rank = i64::try_from(index).unwrap();
        state.tasks.insert(task.id.clone(), task);
    }
    state
}

fn reasons(state: &State, room: &Room) -> Vec<Option<CrewWaitReason>> {
    decide(state, room, &HashMap::new(), true)
        .into_iter()
        .map(|(_, wait)| wait.map(|wait| wait.reason))
        .collect()
}

/// What each waiting task is short of.
fn shorts(state: &State, room: &Room) -> Vec<Option<CrewShortage>> {
    decide(state, room, &HashMap::new(), true)
        .into_iter()
        .map(|(_, wait)| wait.and_then(|wait| wait.short))
        .collect()
}

use CrewWaitReason::{Capacity, Dependency, Memory, Paused, Resting, Seat};

#[test]
fn tasks_start_in_order_while_seats_last() {
    let mut state = state(2, 4);
    state.tasks.get_mut("taaaa3").unwrap().rank = -1;
    let decisions = decide(&state, &Room::default(), &HashMap::new(), true);
    let order: Vec<(&str, bool)> = decisions
        .iter()
        .map(|(id, wait)| (id.as_str(), wait.is_none()))
        .collect();
    assert_eq!(
        order,
        [
            ("taaaa3", true),
            ("taaaa0", true),
            ("taaaa1", false),
            ("taaaa2", false)
        ]
    );
    state.tasks.get_mut("taaaa3").unwrap().state = CrewTaskState::Working;
    assert_eq!(
        reasons(&state, &Room::default()),
        [None, Some(Seat), Some(Seat)],
        "what works has a seat"
    );
}

/// What a task waits for, when several things hold it: what its work needs first, then its
/// worker, its seat, what it uses, memory, and the pause last of all.
#[test]
fn one_reason_is_said_the_one_that_holds_longest() {
    let mut state = state(0, 1);
    state.projects[0].view.members[0].seats = 1;
    state.projects[0].view.members[0].is_held = true;
    state.paused = Some(Timestamp::UNIX_EPOCH);
    let full = Room {
        host: HostRoom::new(
            Some(HostMemory {
                available: 0,
                total: 16 * GIB,
            }),
            0,
            1,
        ),
        ..Room::default()
    };
    let rest = HashMap::from([(SignIn::from(agent()), None)]);
    {
        let task = state.tasks.get_mut("taaaa0").unwrap();
        task.depends_on = vec!["tzzzzz".into()];
        task.uses = vec!["build".into()];
    }
    let mut busy = task("tbbbbb");
    busy.state = CrewTaskState::Working;
    busy.member = Some("mother".into());
    busy.uses = vec!["Build".into()];
    state.tasks.insert(busy.id.clone(), busy);
    let reason = |state: &State, room: &Room, rests: &HashMap<_, _>| {
        decide(state, room, rests, true)[0]
            .1
            .as_ref()
            .map(|wait| wait.reason)
    };
    assert_eq!(reason(&state, &full, &rest), Some(Dependency));
    state.closed.insert("tzzzzz".into(), CrewClosedHow::Merged);
    assert_eq!(reason(&state, &full, &rest), Some(Resting));
    let none = HashMap::new();
    assert_eq!(reason(&state, &full, &none), Some(Seat));
    state.projects[0].view.members[0].is_held = false;
    assert_eq!(reason(&state, &full, &none), Some(Capacity));
    state.tasks.remove("tbbbbb");
    assert_eq!(reason(&state, &full, &none), Some(Memory));
    assert_eq!(reason(&state, &Room::default(), &none), Some(Paused));
    state.paused = None;
    assert_eq!(reason(&state, &Room::default(), &none), None);
    // Nothing can run it yet.
    assert_eq!(
        decide(&state, &Room::default(), &none, false)[0]
            .1
            .as_ref()
            .map(|wait| wait.reason),
        Some(Seat)
    );
}

#[test]
fn a_restarts_many_tasks_start_as_memory_allows() {
    let mut state = state(20, 10);
    let room = |warming| Room {
        // 5 GiB above the reserve.
        host: HostRoom::new(
            Some(HostMemory {
                available: 8 * GIB,
                total: 30 * GIB,
            }),
            warming,
            0,
        ),
        ..Room::default()
    };
    let started = reasons(&state, &room(0))
        .iter()
        .filter(|reason| reason.is_none())
        .count();
    assert_eq!(started, 5);
    for index in 0..5 {
        state.tasks.get_mut(&format!("taaaa{index}")).unwrap().state = CrewTaskState::Working;
    }
    let warming = Room {
        host: HostRoom::new(
            Some(HostMemory {
                available: 8 * GIB,
                total: 30 * GIB,
            }),
            5 * GIB,
            5,
        ),
        ..Room::default()
    };
    assert!(
        reasons(&state, &warming)
            .iter()
            .all(|reason| *reason == Some(Memory)),
        "what just started counts before a reading shows it"
    );
}

#[test]
fn agents_held_for_open_files_start_nothing_while_accounts_go_on() {
    let account = TeamMemberRef::Account(InstanceId::generate());
    let mut state = state(5, 3);
    state.projects[0]
        .view
        .members
        .push(member("maaaab", account.clone(), 5));
    let other = state.tasks.get_mut("taaaa2").unwrap();
    other.member = Some("maaaab".into());
    other.worker = account;
    let mut held = Room {
        is_holding_agents: true,
        ..Room::default()
    };
    assert_eq!(reasons(&state, &held), [Some(Memory), Some(Memory), None]);
    let files = Some(CrewShortage::Files);
    assert_eq!(shorts(&state, &held), [files, files, None]);
    state.projects[0].view.members[0].is_held = true;
    assert_eq!(
        reasons(&state, &held),
        [Some(Seat), Some(Seat), None],
        "its own card is named first"
    );
    state.projects[0].view.members[0].is_held = false;
    held.is_holding_agents = false;
    assert_eq!(reasons(&state, &held), [None, None, None]);
}

#[test]
fn an_accounts_linux_takes_only_as_many_as_fit() {
    let account = InstanceId::generate();
    let worker = TeamMemberRef::Account(account);
    let mut state = state(5, 4);
    state.projects[0].view.members[0].worker = worker.clone();
    for task in state.tasks.values_mut() {
        task.worker = worker.clone();
    }
    let room = |available: u64| Room {
        accounts: HashMap::from([(
            account,
            AccountRoom {
                capacity: Some(crate::team::linux::LinuxCapacity {
                    memory_available: available,
                    memory_total: 4 * GIB,
                    cpus: 4,
                    sessions: 1,
                    load: 0,
                }),
                ..AccountRoom::default()
            },
        )]),
        ..Room::default()
    };
    // 600 MiB a session.
    assert_eq!(
        reasons(&state, &room(1300 << 20)),
        [None, None, Some(Memory), Some(Memory)]
    );
    assert_eq!(reasons(&state, &room(100 << 20)), [Some(Memory); 4]);
    assert_eq!(
        shorts(&state, &room(1300 << 20)),
        [
            None,
            None,
            Some(CrewShortage::Linux),
            Some(CrewShortage::Linux)
        ]
    );
    let full = Room {
        accounts: HashMap::from([(
            account,
            AccountRoom {
                connections: Connections {
                    open: usize::MAX / 2,
                    connecting: 0,
                },
                ..AccountRoom::default()
            },
        )]),
        ..Room::default()
    };
    assert_eq!(reasons(&state, &full), [Some(Memory); 4]);
    assert_eq!(shorts(&state, &full), [Some(CrewShortage::Connections); 4]);
    // What an account's Codex starts takes of the same Linux.
    for (index, task) in state.tasks.values_mut().enumerate() {
        if index % 2 == 0 {
            task.worker = TeamMemberRef::Codex(account);
        }
    }
    assert_eq!(
        reasons(&state, &room(1300 << 20)),
        [None, None, Some(Memory), Some(Memory)]
    );
    assert_eq!(shorts(&state, &full), [Some(CrewShortage::Connections); 4]);
    for task in state.tasks.values_mut() {
        task.worker = worker.clone();
    }
    // This computer is short where the account is not.
    let off = Room {
        host: HostRoom::new(
            Some(HostMemory {
                available: 0,
                total: 16 * GIB,
            }),
            0,
            0,
        ),
        accounts: HashMap::from([(
            account,
            AccountRoom {
                boot: 2 * GIB,
                ..AccountRoom::default()
            },
        )]),
        ..Room::default()
    };
    assert_eq!(shorts(&state, &off), [Some(CrewShortage::Computer); 4]);
}

#[test]
fn dependencies_by_how_they_were_closed() {
    let mut state = state(5, 1);
    for (how, is_met) in [
        (CrewClosedHow::Merged, true),
        (CrewClosedHow::Accepted, true),
        (CrewClosedHow::Kept, true),
        (CrewClosedHow::Discarded, false),
    ] {
        state.closed.insert("tzzzzz".into(), how);
        state.tasks.get_mut("taaaa0").unwrap().depends_on = vec!["tzzzzz".into(), "tzzzzz".into()];
        let decided = decide(&state, &Room::default(), &HashMap::new(), true);
        assert_eq!(decided[0].1.is_none(), is_met, "{how:?}");
        if let Some(wait) = &decided[0].1 {
            assert_eq!(wait.tasks, ["tzzzzz"], "named once");
        }
    }
    // One that stopped, is done or works is named too.
    for other in [
        CrewTaskState::Stopped,
        CrewTaskState::Done,
        CrewTaskState::Working,
    ] {
        let mut dependency = task("tyyyyy");
        dependency.state = other;
        state.tasks.insert("tyyyyy".into(), dependency);
        state.tasks.get_mut("taaaa0").unwrap().depends_on = vec!["tyyyyy".into()];
        let decided = decide(&state, &Room::default(), &HashMap::new(), true);
        let wait = decided
            .iter()
            .find(|(id, _)| id == "taaaa0")
            .and_then(|(_, wait)| wait.clone())
            .unwrap();
        assert_eq!(
            (wait.reason, wait.tasks),
            (Dependency, vec!["tyyyyy".to_owned()])
        );
    }
}

/// Making an agent's place may boot the Linux of the account that runs git: both have to fit.
#[test]
fn the_linux_that_makes_an_agents_place_counts_too() {
    let account = InstanceId::generate();
    let state = state(5, 4);
    let goal = state.tasks["taaaa0"].goal.clone();
    let room = |available: u64, boot: u64| Room {
        host: HostRoom::new(
            Some(HostMemory {
                available,
                total: 30 * GIB,
            }),
            0,
            0,
        ),
        accounts: HashMap::from([(
            account,
            AccountRoom {
                boot,
                ..AccountRoom::default()
            },
        )]),
        git: HashMap::from([(goal.clone(), account)]),
        ..Room::default()
    };
    // 1 GiB above the reserve: the first agent always fits, its place does not.
    assert_eq!(reasons(&state, &room(4 * GIB, 2 * GIB)), [Some(Memory); 4]);
    assert_eq!(reasons(&state, &room(4 * GIB, 0))[0], None, "it is up");
    // Booted once for all of them.
    let started = reasons(&state, &room(8 * GIB, 2 * GIB))
        .iter()
        .filter(|reason| reason.is_none())
        .count();
    assert_eq!(started, 3);
}

/// Nothing was read for what came to wait while the room was read: not its rest, not its memory.
#[test]
fn what_came_to_wait_meanwhile_has_the_next_pass() {
    let mut state = state(5, 2);
    let seen = |id: &str, worker| (id.to_owned(), worker);
    let room = Room {
        tasks: Some(HashMap::from([
            seen("taaaa0", agent()),
            seen("tbbbbb", agent()),
        ])),
        ..Room::default()
    };
    let decided = |state: &State| -> Vec<String> {
        decide(state, &room, &HashMap::new(), true)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    assert_eq!(decided(&state), ["taaaa0"]);
    // Moved to another meanwhile.
    state.tasks.get_mut("taaaa0").unwrap().worker = TeamMemberRef::Agent("a0002".into());
    assert!(decided(&state).is_empty());
}
