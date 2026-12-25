//! Projects and cards as the person changes them, and lineups.

use cm_proto::{
    AddCrewMember, CrewMemberTarget, CrewProjectTarget, MoveCrewMember, NewCrewMember,
    NewCrewProject, TeamLineupState, TeamMemberRef, UpdateCrewMember, UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{card, fixture};

fn names(project: &cm_proto::CrewProject) -> Vec<&str> {
    project
        .members
        .iter()
        .map(|member| member.name.as_str())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn cards_are_added_changed_and_put_in_order() {
    let fixture = fixture().await;
    let codex = || TeamMemberRef::Agent("a0001".into());
    let add = |member: NewCrewMember| AddCrewMember {
        project: fixture.project.clone(),
        member,
    };
    for (member, why) in [
        (card("FRONT", codex(), 1), "is called"),
        (
            card("Ghost", TeamMemberRef::Agent("zzzzz".into()), 1),
            "not found",
        ),
        (card("Many", codex(), 0), "1 to 256"),
    ] {
        let error = fixture.crew.add_member(add(member)).await.unwrap_err();
        assert!(error.message.contains(why), "{}", error.message);
    }
    let second = fixture
        .crew
        .add_member(add(NewCrewMember {
            is_lead: true,
            ..card("Second lead", TeamMemberRef::Account(fixture.other), 1)
        }))
        .await
        .unwrap();
    assert_eq!(
        names(&second),
        ["Pilot", "Second lead", "Front", "Codex"],
        "leads first"
    );
    let id = |name: &str| {
        second
            .members
            .iter()
            .find(|member| member.name == name)
            .unwrap()
            .id
            .clone()
    };
    let moved = fixture
        .crew
        .move_member(MoveCrewMember {
            project: fixture.project.clone(),
            member: id("Codex"),
            before: Some(id("Pilot")),
        })
        .await
        .unwrap();
    assert_eq!(
        names(&moved),
        ["Pilot", "Second lead", "Codex", "Front"],
        "leads stay ahead"
    );
    // The last card that leads stays one, and an account's.
    let only_lead = |member: NewCrewMember| UpdateCrewMember {
        project: fixture.project.clone(),
        id: id("Pilot"),
        member,
    };
    fixture
        .crew
        .update_member(UpdateCrewMember {
            project: fixture.project.clone(),
            id: id("Second lead"),
            member: card("Second", TeamMemberRef::Account(fixture.other), 1),
        })
        .await
        .unwrap();
    let boss = TeamMemberRef::Account(fixture.account);
    let removing = fixture
        .crew
        .remove_member(CrewMemberTarget {
            project: fixture.project.clone(),
            member: id("Pilot"),
        })
        .await
        .map(|_| ());
    let unleading = fixture
        .crew
        .update_member(only_lead(card("Pilot", boss.clone(), 1)))
        .await
        .map(|_| ());
    let to_agent = fixture
        .crew
        .update_member(only_lead(NewCrewMember {
            is_lead: true,
            ..card("Pilot", codex(), 1)
        }))
        .await
        .map(|_| ());
    for refused in [removing, unleading, to_agent] {
        assert_eq!(refused.unwrap_err().param("reason"), Some("last_lead"));
    }
    // A card keeps how it looks unless told otherwise.
    let looks = fixture
        .crew
        .update_member(only_lead(NewCrewMember {
            is_lead: true,
            avatar: Some(cm_proto::TeamRoleAvatar::Text {
                text: "B".into(),
                color: cm_proto::TeamColor::Pink,
            }),
            ..card("Pilot", boss.clone(), 1)
        }))
        .await
        .unwrap();
    let renamed = fixture
        .crew
        .update_member(only_lead(NewCrewMember {
            is_lead: true,
            ..card("Testing lead", boss, 2)
        }))
        .await
        .unwrap();
    assert_eq!(renamed.members[0].avatar, looks.members[0].avatar);
    let changed = fixture
        .crew
        .update_member(UpdateCrewMember {
            project: fixture.project.clone(),
            id: id("Codex"),
            member: NewCrewMember {
                note: Some("backend only".into()),
                tier: Some("fast".into()),
                ..card("Backend", codex(), 3)
            },
        })
        .await
        .unwrap();
    let backend = changed
        .members
        .iter()
        .find(|member| member.name == "Backend")
        .unwrap();
    assert_eq!((backend.seats, backend.tier.as_deref()), (3, Some("fast")));
    let removed = fixture
        .crew
        .remove_member(CrewMemberTarget {
            project: fixture.project.clone(),
            member: id("Second lead"),
        })
        .await
        .unwrap();
    assert_eq!(names(&removed), ["Testing lead", "Backend", "Front"]);
}

#[tokio::test(start_paused = true)]
async fn a_project_is_renamed_and_goes_with_everything_of_it() {
    let fixture = fixture().await;
    let renamed = fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            name: Some("  ".into()),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    assert_eq!(renamed.name, None, "called after its folder");
    let outside = fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            folders: Some(vec!["/etc".into()]),
            ..UpdateCrewProject::default()
        })
        .await;
    assert!(outside.is_err(), "only shared folders");
    let (_task, run) = fixture.playing("Front").await;
    let target = CrewProjectTarget {
        project: fixture.project.clone(),
    };
    let working = fixture
        .crew
        .delete_project(&target.project)
        .await
        .unwrap_err();
    assert!(working.message.contains("stop it first"));
    run.end(crate::crew::engine::End::Exited { detail: "x".into() });
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    fixture.crew.delete_project(&target.project).await.unwrap();
    assert!(fixture.crew.projects().is_empty());
    assert!(
        fixture
            .leads
            .asked
            .lock()
            .unwrap()
            .contains(&format!("end {}", fixture.goal))
    );
    assert!(fixture.crew.goals(&target.project).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_name_or_a_folder_is_needed() {
    let fixture = fixture().await;
    let nothing = fixture
        .crew
        .create_project(NewCrewProject {
            name: None,
            folders: Vec::new(),
            lead: None,
            lead_provider: None,
        })
        .await;
    assert!(nothing.is_err());
}

fn proposal(name: &str, worker: &str) -> serde_json::Value {
    json!({
        "intro": "需要一位後端",
        "cards": [{"name": name, "worker": worker, "reason": "API 要改", "seats": 2}],
    })
}

#[tokio::test(start_paused = true)]
async fn a_lineup_that_cannot_be_read_keeps_no_other_from_being_seen() {
    let fixture = fixture().await;
    let (project, goal) = (fixture.project.clone(), fixture.goal.clone());
    fixture
        .lead("propose_lineup", proposal("後端", "agent:a0001"))
        .await
        .unwrap();
    let other = fixture
        .crew
        .start_goal(serde_json::from_value(json!({"project": project, "text": "More"})).unwrap())
        .await
        .unwrap();
    let unreadable = cm_store::CrewLineupRecord {
        id: "lzzzzz".into(),
        project,
        goal: other.id,
        conversation: String::new(),
        body: "not a lineup".into(),
        applied: None,
        state: "pending".into(),
        decided_by: None,
        created_at: jiff::Timestamp::now(),
        decided_at: None,
    };
    fixture
        .store
        .call(move |store| store.add_crew_lineup(&unreadable))
        .await
        .unwrap();
    let waiting = fixture.crew.pending_lineups().await.unwrap();
    let goals: Vec<&str> = waiting.iter().map(|one| one.goal.as_str()).collect();
    assert_eq!(goals, [goal.as_str()]);
}

#[tokio::test(start_paused = true)]
async fn a_lineup_waits_for_the_person_and_the_lead_hears() {
    let fixture = fixture().await;
    let lineups = || fixture.crew.lineups(&fixture.project);
    for (arguments, why) in [
        (proposal("後端", "agent:zzzzz"), "not found"),
        (proposal("後端", "somebody"), "account:<id> or agent:<id>"),
        (json!({"intro": "x", "cards": []}), "1 to 24"),
        (
            json!({"intro": "x".repeat(301), "cards": [{"name": "a", "worker": "agent:a0001", "reason": "b"}]}),
            "longer than 300",
        ),
    ] {
        let error = fixture.lead("propose_lineup", arguments).await.unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    fixture
        .lead("propose_lineup", proposal("後端", "agent:a0001"))
        .await
        .unwrap();
    fixture
        .lead(
            "propose_lineup",
            proposal("Front", &format!("account:{}", fixture.account)),
        )
        .await
        .unwrap();
    let found = lineups().await.unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].state, TeamLineupState::Superseded, "one at a time");
    assert!(found[0].cards[0].exists, "a card of that name is there");
    assert!(!found[0].workers.is_empty());

    let applied = fixture
        .crew
        .apply_lineup(
            &found[0].id,
            Some(vec![
                card("Front", TeamMemberRef::Account(fixture.account), 3),
                card("後端", TeamMemberRef::Agent("a0001".into()), 2),
            ]),
            cm_proto::TeamActor::User,
            None,
        )
        .await
        .unwrap();
    assert_eq!(applied.state, TeamLineupState::Applied);
    assert_eq!(applied.applied.unwrap().len(), 2, "as edited");
    let project = fixture.crew.project(&fixture.project).unwrap().view;
    assert_eq!(
        names(&project),
        ["Pilot", "Front", "Codex", "後端"],
        "none removed"
    );
    let front = project
        .members
        .iter()
        .find(|member| member.name == "Front")
        .unwrap();
    assert_eq!(
        (front.seats, &front.worker),
        (3, &TeamMemberRef::Account(fixture.account))
    );
    assert!(fixture.read_news().await.contains("applied your lineup"));
    let again = fixture.crew.dismiss_lineup(&found[0].id).await.unwrap_err();
    assert!(again.message.contains("decided already"));

    // Its own applying is no news.
    let proposed = fixture
        .lead("propose_lineup", proposal("QA", "agent:a0001"))
        .await
        .unwrap();
    let applied = fixture
        .lead("apply_lineup", json!({"lineup": proposed["lineup"]}))
        .await
        .unwrap();
    assert_eq!(applied["applied"][0], "QA");
    assert_eq!(fixture.news(), "");
}
