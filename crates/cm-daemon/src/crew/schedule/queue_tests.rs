use cm_proto::{
    CrewCapacity, CrewHandbook, CrewMember, CrewProject, TeamColor, TeamMemberRef, TeamRoleAvatar,
};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::directory::Project;
use crate::crew::schedule::plan::{Room, decide};

const TEN_MINUTES: SignedDuration = SignedDuration::from_mins(10);

fn member(seats: u32, is_held: bool) -> CrewMember {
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
        seats,
        note: None,
        engine: None,
        is_held,
        spec_template: Vec::new(),
        handbook_sections: Vec::new(),
        held_by: None,
        is_verifier: false,
    }
}

/// A project whose one card has `seats`; `working` tasks of it at work since `since`, then
/// `waiting` ones.
fn state(seats: u32, working: usize, waiting: usize, since: Timestamp) -> State {
    let mut state = State {
        projects: vec![Project {
            view: CrewProject {
                id: "gaaaaa".into(),
                name: None,
                from_account: None,
                folders: Vec::new(),
                members: vec![member(seats, false)],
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
    for index in 0..working + waiting {
        let mut task = task(&format!("taaaa{index}"));
        task.seq = i64::try_from(index).unwrap();
        task.rank = task.seq;
        if index < working {
            task.state = CrewTaskState::Working;
            task.started_at = Some(since);
        }
        state.tasks.insert(task.id.clone(), task);
    }
    state
}

fn described(state: &State, now: Timestamp, usual: Option<SignedDuration>) -> Vec<CrewWait> {
    let mut decisions = decide(state, &Room::default(), &HashMap::new(), true);
    let usual = usual
        .map(|each| HashMap::from([("maaaaa".to_owned(), each)]))
        .unwrap_or_default();
    describe(state, &mut decisions, &usual, now);
    decisions.into_iter().filter_map(|(_, wait)| wait).collect()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

#[test]
fn a_task_takes_the_median_of_three_or_more() {
    assert_eq!(typical(vec![10, 20]), None);
    assert_eq!(
        typical(vec![30, 10, 20]),
        Some(SignedDuration::from_secs(20))
    );
    assert_eq!(
        typical(vec![40, 10, 30, 20]),
        Some(SignedDuration::from_secs(25))
    );
}

#[test]
fn a_seat_queue_says_each_place_its_holder_and_a_rough_start() {
    let now = at(1_200_000);
    // Started five minutes ago, of ten that one usually takes.
    let state = state(1, 1, 3, at(1_200_000 - 300));
    let waits = described(&state, now, Some(TEN_MINUTES));
    let places: Vec<_> = waits
        .iter()
        .map(|wait| (wait.reason, wait.position, wait.queue))
        .collect();
    assert_eq!(
        places,
        [1, 2, 3].map(|place| (CrewWaitReason::Seat, Some(place), Some(3)))
    );
    assert!(waits.iter().all(|wait| wait.holders == ["taaaa0"]));
    let starts: Vec<_> = waits.iter().map(|wait| wait.eta).collect();
    assert_eq!(
        starts,
        [at(1_200_300), at(1_200_900), at(1_201_500)].map(Some)
    );
    let orders: Vec<_> = waits.iter().filter_map(|wait| wait.order).collect();
    assert!(
        orders.windows(2).all(|pair| pair[0] < pair[1]),
        "{orders:?}"
    );

    let unknown = described(&state, now, None);
    assert!(unknown.iter().all(|wait| wait.eta.is_none()));
    assert_eq!(unknown[1].position, Some(2));
}

#[test]
fn an_overdue_holder_and_a_free_seat_start_now() {
    let now = at(1_200_010);
    let state = state(2, 2, 3, at(0));
    let starts: Vec<_> = described(&state, now, Some(TEN_MINUTES))
        .iter()
        .map(|wait| wait.eta)
        .collect();
    // Both are overdue: two start in the next step, the third one task later.
    assert_eq!(
        starts,
        [at(1_200_300), at(1_200_300), at(1_200_900)].map(Some)
    );
}

#[test]
fn a_capacity_queue_has_places_but_no_start() {
    let mut state = state(5, 1, 2, at(0));
    for task in state.tasks.values_mut() {
        task.uses = vec!["Build".into()];
    }
    let waits = described(&state, at(100), Some(TEN_MINUTES));
    let said: Vec<_> = waits
        .iter()
        .map(|wait| (wait.reason, wait.position, wait.holders.clone(), wait.eta))
        .collect();
    assert_eq!(
        said,
        [1, 2].map(|place| (
            CrewWaitReason::Capacity,
            Some(place),
            vec!["taaaa0".to_owned()],
            None
        ))
    );
}

#[test]
fn a_held_card_has_no_queue_and_first_goes_first() {
    let mut state = state(1, 0, 2, at(0));
    state.projects[0].view.members[0].is_held = true;
    state.tasks.get_mut("taaaa1").unwrap().rank = -1;
    let decisions = {
        let mut decisions = decide(&state, &Room::default(), &HashMap::new(), true);
        describe(&state, &mut decisions, &HashMap::new(), at(0));
        decisions
    };
    assert_eq!(decisions[0].0, "taaaa1");
    let waits: Vec<_> = decisions
        .iter()
        .filter_map(|(_, wait)| wait.as_ref())
        .collect();
    assert!(waits.iter().all(|wait| wait.position.is_none()));
    assert!(waits[0].order < waits[1].order);
}
