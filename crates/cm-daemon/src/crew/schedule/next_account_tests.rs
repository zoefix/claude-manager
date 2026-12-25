use cm_proto::{
    CrewBoardMode, CrewHandbook, CrewProject, CrewReview, CrewVariant, TeamColor, TeamRoleAvatar,
};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::directory::Project;

fn card(name: &str, worker: TeamMemberRef) -> CrewMember {
    CrewMember {
        id: name.into(),
        name: name.into(),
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

/// The card of another account's Codex.
fn codex(name: &str) -> CrewMember {
    card(name, TeamMemberRef::Codex(InstanceId::generate()))
}

/// A project of `cards` where a used-up Codex goes on to the next account's.
fn state(cards: Vec<CrewMember>) -> State {
    State {
        projects: vec![Project {
            view: CrewProject {
                id: "gaaaaa".into(),
                name: None,
                from_account: None,
                folders: Vec::new(),
                members: cards,
                capacities: Vec::new(),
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
                board: CrewBoardMode::On,
                board_ignored: Vec::new(),
                default_verifier: None,
                news_minutes: 5,
                max_watches: 32,
                switch_codex_accounts: true,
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
    }
}

/// A task that waits for the member called `name`.
fn given(state: &State, id: &str, name: &str) -> Task {
    let cards = &state.projects[0].view.members;
    let card = cards.iter().find(|card| card.name == name).unwrap();
    Task {
        member: Some(card.id.clone()),
        member_name: card.name.clone(),
        worker: card.worker.clone(),
        ..task(id)
    }
}

fn next<'a>(state: &'a State, task: &Task) -> Vec<&'a str> {
    let cards = next_cards(state, task).into_iter();
    cards.map(|card| card.name.as_str()).collect()
}

#[test]
fn the_cards_after_its_own_come_first() {
    let state = state(["First", "Second", "Third", "Fourth"].map(codex).into());
    for (own, expected) in [
        ("First", ["Second", "Third", "Fourth"]),
        ("Third", ["Fourth", "First", "Second"]),
        ("Fourth", ["First", "Second", "Third"]),
    ] {
        assert_eq!(next(&state, &given(&state, "taaaaa", own)), expected);
    }
}

#[test]
fn only_a_member_of_the_same_agent_in_another_account_is_next() {
    let (own, other) = (InstanceId::generate(), InstanceId::generate());
    let mut cards = vec![
        card("Own", TeamMemberRef::Codex(own)),
        card("Own too", TeamMemberRef::Codex(own)),
        card("Own Claude", TeamMemberRef::Account(own)),
        card("Claude", TeamMemberRef::Account(other)),
        card("Computer", TeamMemberRef::Agent("a0001".into())),
        card("Newer", TeamMemberRef::Unknown),
        codex("Lead"),
        codex("Held"),
        codex("Next"),
    ];
    cards[6].is_lead = true;
    cards[7].is_held = true;
    let mut state = state(cards);
    let mut task = given(&state, "taaaaa", "Own");
    assert_eq!(next(&state, &task), ["Next"]);

    // Whoever holds its own card decides what becomes of its work.
    state.projects[0].view.members[0].is_held = true;
    assert_eq!(next(&state, &task), Vec::<&str>::new());
    state.projects[0].view.members[0].is_held = false;
    for gone in [None, Some("mgone".to_owned())] {
        task.member = gone;
        assert_eq!(next(&state, &task), Vec::<&str>::new());
    }
}

#[test]
fn a_verifiers_work_goes_to_verifiers_alone() {
    let mut cards: Vec<CrewMember> = ["Writer", "Verifier", "Other writer", "Other verifier"]
        .map(codex)
        .into();
    for at in [1, 3] {
        cards[at].is_verifier = true;
    }
    let state = state(cards);
    for (own, expected) in [("Writer", "Other writer"), ("Verifier", "Other verifier")] {
        assert_eq!(next(&state, &given(&state, "taaaaa", own)), [expected]);
    }
}

#[test]
fn a_review_never_goes_to_who_did_the_work() {
    let mut state = state(["Reviewer", "Author", "Third"].map(codex).into());
    let author = given(&state, "taaaaa", "Author");
    let review = Task {
        review: Some(CrewReview {
            of: author.id.clone(),
            round: 1,
            verdict: None,
            is_sent_back: false,
        }),
        ..given(&state, "tbbbbb", "Reviewer")
    };
    state.tasks.insert(author.id.clone(), author);
    assert_eq!(next(&state, &review), ["Third"]);
}

#[test]
fn two_variants_of_one_work_stay_with_two_members() {
    let mut state = state(["First", "Second", "Third"].map(codex).into());
    let variant = |group: &str, index| {
        Some(CrewVariant {
            group: group.into(),
            index,
            of: 2,
        })
    };
    let own = Task {
        variant: variant("vaaaaa", 1),
        ..given(&state, "taaaaa", "First")
    };
    let other = Task {
        variant: variant("vaaaaa", 2),
        ..given(&state, "tbbbbb", "Second")
    };
    let unrelated = Task {
        variant: variant("vbbbbb", 1),
        ..given(&state, "tccccc", "Third")
    };
    for task in [&own, &other, &unrelated] {
        state.tasks.insert(task.id.clone(), task.clone());
    }
    assert_eq!(next(&state, &own), ["Third"]);
    assert_eq!(next(&state, &unrelated), ["First", "Second"]);
}

#[test]
fn a_seat_is_free_once_the_members_own_work_has_one() {
    let mut state = state(vec![CrewMember {
        seats: 2,
        ..codex("Card")
    }]);
    let has_room = |state: &State| has_seat(state, &state.projects[0].view.members[0]);
    let mut first = given(&state, "taaaaa", "Card");
    first.state = CrewTaskState::Working;
    state.tasks.insert(first.id.clone(), first);
    assert!(has_room(&state));

    let waiting = given(&state, "tbbbbb", "Card");
    let blocked = Task {
        depends_on: vec!["taaaaa".into()],
        ..waiting.clone()
    };
    state.tasks.insert(blocked.id.clone(), blocked);
    assert!(has_room(&state), "what waits for another takes none yet");
    state.tasks.insert(waiting.id.clone(), waiting);
    assert!(!has_room(&state));

    let mut done = given(&state, "tbbbbb", "Card");
    done.state = CrewTaskState::Done;
    state.tasks.insert(done.id.clone(), done);
    assert!(has_room(&state));
}

#[test]
fn only_what_did_not_start_and_waits_for_its_codex_alone_goes() {
    let cards = vec![
        codex("Codex"),
        card("Claude", TeamMemberRef::Account(InstanceId::generate())),
        card("Computer", TeamMemberRef::Agent("a0001".into())),
    ];
    let mut state = state(cards);
    let ready = given(&state, "taaaaa", "Codex");
    assert!(may_go(&state, &ready));

    let changed = |change: fn(&mut Task)| {
        let mut task = ready.clone();
        change(&mut task);
        task
    };
    for (task, why) in [
        (
            changed(|task| task.started_at = Some(Timestamp::UNIX_EPOCH)),
            "it started",
        ),
        (
            changed(|task| task.state = CrewTaskState::Working),
            "it works",
        ),
        (
            changed(|task| task.state = CrewTaskState::Stopped),
            "it is stopped",
        ),
        (changed(|task| task.is_read_only = true), "it is over"),
        (
            changed(|task| task.live.is_closing = true),
            "it is being closed",
        ),
        (
            changed(|task| task.live.is_chat_busy = true),
            "a conversation keeps it",
        ),
        (
            changed(|task| task.depends_on = vec!["tbbbbb".into()]),
            "it waits for another",
        ),
        (given(&state, "taaaaa", "Claude"), "it is a Claude's"),
        (given(&state, "taaaaa", "Computer"), "it is no account's"),
    ] {
        assert!(!may_go(&state, &task), "{why}");
    }

    state.projects[0].view.switch_codex_accounts = false;
    assert!(!may_go(&state, &ready), "the person did not turn it on");
}
