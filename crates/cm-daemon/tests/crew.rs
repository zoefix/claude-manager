//! `crew.*` through the protocol (`docs/crew.md`): projects, cards and their pictures, the
//! handbook, goals, lists, the pause, events, and what a restart and an account's deletion
//! leave. What runs needs the engines and the lead step: their own tests play them.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::Client;
use cm_proto::{
    AddCrewMember, ApproveCrewCommands, CrewApprovalTarget, CrewCommandScriptQuery, CrewGoalState,
    CrewMemberTarget, CrewProject, CrewProjectTarget, CrewRuleDecision, CrewRuleHitsQuery,
    CrewTasksQuery, DecideCrewRule, DeleteInstance, ErrorCode, Event, GiveCrewFolder,
    NewCrewMember, NewCrewProject, SetCrewHandbook, SetCrewMemberImage, SetFolderReadOnly,
    StartCrewGoal, TeamActor, TeamMemberRef, TeamRoleAvatar, method,
};
use common::{TestDaemon, canonical, create_instance, eventually, next_event, project_dir, share};

fn card(name: &str, worker: TeamMemberRef) -> NewCrewMember {
    NewCrewMember {
        engine: None,
        name: name.into(),
        worker,
        avatar: None,
        is_lead: false,
        model: None,
        effort: None,
        tier: None,
        seats: Some(2),
        note: None,
        spec_template: None,
        handbook_sections: None,
        is_verifier: None,
    }
}

async fn project(client: &Client, folder: &str, lead: cm_model::InstanceId) -> CrewProject {
    client
        .call::<method::CrewCreateProject>(NewCrewProject {
            name: Some("Editor".into()),
            folders: vec![folder.into()],
            lead: Some(lead),
            lead_provider: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn the_person_gives_a_member_a_folder_that_holds_the_projects() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let boss = create_instance(&client, "Boss", None).await.instance.id;
    let lucky = create_instance(&client, "Lucky", None).await.instance.id;
    let outside = create_instance(&client, "Outside", None).await.instance.id;
    let (wide, other) = (project_dir(), project_dir());
    share(&client, wide.path(), boss).await;
    share(&client, other.path(), boss).await;
    let wide = canonical(wide.path());
    let inner = wide.join("app");
    std::fs::create_dir(&inner).unwrap();
    let made = project(&client, inner.to_str().unwrap(), boss).await;
    client
        .call::<method::CrewAddMember>(AddCrewMember {
            project: made.id.clone(),
            member: card("前端", TeamMemberRef::Account(lucky)),
        })
        .await
        .unwrap();
    let folders = client.call::<method::FolderList>(()).await.unwrap();
    let id = |path: &std::path::Path| {
        let path = path.to_str().unwrap();
        folders
            .iter()
            .find(|folder| folder.path == path)
            .map(|folder| folder.id)
            .unwrap()
    };
    let give = async |folder, account| {
        client
            .call::<method::CrewGiveFolder>(GiveCrewFolder {
                project: made.id.clone(),
                folder,
                account,
            })
            .await
    };
    assert!(give(id(&wide), outside).await.is_err(), "not a member");
    let elsewhere = id(&canonical(other.path()));
    assert!(give(elsewhere, lucky).await.is_err(), "not around it");
    let given = give(id(&wide), lucky).await.unwrap();
    assert!(given.instances.contains(&lucky) && given.read_only.is_empty());

    // One that only reads it may change it from then on.
    client
        .call::<method::FolderSetReadOnly>(SetFolderReadOnly {
            id: id(&wide),
            instance: lucky,
            read_only: true,
        })
        .await
        .unwrap();
    let given = give(id(&wide), lucky).await.unwrap();
    assert!(given.read_only.is_empty());
}

#[tokio::test]
async fn a_project_its_cards_and_goals_are_kept() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let boss = create_instance(&client, "Boss", None).await.instance.id;
    let lucky = create_instance(&client, "Lucky", None).await.instance;
    let (lucky, confirm) = (lucky.id, "claude2".to_owned());
    let folder = project_dir();
    share(&client, folder.path(), boss).await;
    let path = canonical(folder.path()).display().to_string();
    let made = project(&client, &path, boss).await;
    assert!(made.members[0].is_lead);
    assert_eq!(made.members[0].worker_name, "Boss");
    let told = next_event(&mut events, |event| matches!(event, Event::CrewProject(_))).await;
    assert_eq!(told, Event::CrewProject(Box::new(made.clone())));

    let changed = client
        .call::<method::CrewAddMember>(AddCrewMember {
            project: made.id.clone(),
            member: card("前端", TeamMemberRef::Account(lucky)),
        })
        .await
        .unwrap();
    let front = changed.members[1].id.clone();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(32, 32)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let pictured = client
        .call::<method::CrewSetMemberImage>(SetCrewMemberImage {
            project: made.id.clone(),
            member: front.clone(),
            data: Some(STANDARD.encode(png.into_inner())),
            crop: None,
        })
        .await
        .unwrap();
    let TeamRoleAvatar::Image { version } = &pictured.members[1].avatar else {
        panic!("{:?}", pictured.members[1].avatar);
    };
    let target = CrewMemberTarget {
        project: made.id.clone(),
        member: front.clone(),
    };
    let picture = client
        .call::<method::CrewMemberImage>(target)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&picture.version, version);

    let handbook = client
        .call::<method::CrewSetHandbook>(SetCrewHandbook {
            project: made.id.clone(),
            text: "Run just check.".into(),
        })
        .await
        .unwrap();
    assert_eq!(handbook.by, Some(TeamActor::User));
    let goal = client
        .call::<method::CrewStartGoal>(StartCrewGoal {
            project: made.id.clone(),
            text: "Ship it\nsoon".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
            base: None,
        })
        .await
        .unwrap();
    assert_eq!(goal.title, "Ship it");
    next_event(&mut events, |event| matches!(event, Event::CrewGoal(_))).await;
    let query = CrewTasksQuery {
        goal: Some(goal.id.clone()),
        ..CrewTasksQuery::default()
    };
    let page = client
        .call::<method::CrewTasks>(query.clone())
        .await
        .unwrap();
    assert_eq!((page.tasks.len(), page.total), (0, 0));
    assert!(
        client
            .call::<method::CrewTasks>(CrewTasksQuery::default())
            .await
            .is_err(),
        "a project or a goal is named"
    );
    let workers = client.call::<method::CrewWorkers>(()).await.unwrap();
    assert_eq!(workers.len(), 2);
    assert!(
        client
            .call::<method::CrewPauseAll>(())
            .await
            .unwrap()
            .paused
    );
    next_event(
        &mut events,
        |event| matches!(event, Event::CrewPauseState(state) if state.paused),
    )
    .await;

    // All of it outlives the daemon, the pause too.
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, common::fast_timing()).await;
    let client = daemon.client().await;
    let projects = client.call::<method::CrewProjects>(()).await.unwrap();
    assert_eq!(projects, std::slice::from_ref(&pictured));
    let goals = client
        .call::<method::CrewGoals>(CrewProjectTarget {
            project: made.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(goals.len(), 1);
    assert_ne!(goals[0].state, CrewGoalState::Running);
    assert!(
        client
            .call::<method::CrewPauseStateGet>(())
            .await
            .unwrap()
            .paused
    );
    assert!(
        !client
            .call::<method::CrewResumeAll>(())
            .await
            .unwrap()
            .paused
    );

    // A deleted account's cards go with it.
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: lucky,
            confirm,
            delete_proxy: false,
        })
        .await
        .unwrap();
    eventually(async || {
        let projects = client.call::<method::CrewProjects>(()).await.unwrap();
        projects[0].members.len() == 1
    })
    .await;
    client
        .call::<method::CrewDeleteProject>(CrewProjectTarget { project: made.id })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::CrewProjects>(())
            .await
            .unwrap()
            .is_empty()
    );
}

/// Fewer approvals' methods answer through the protocol; what they decide is played
/// in the crew's own tests.
#[tokio::test]
async fn the_methods_of_fewer_approvals_answer_through_the_protocol() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let boss = create_instance(&client, "Boss", None).await.instance.id;
    let folder = project_dir();
    share(&client, folder.path(), boss).await;
    let path = canonical(folder.path()).display().to_string();
    let made = project(&client, &path, boss).await;
    let goal = client
        .call::<method::CrewStartGoal>(StartCrewGoal {
            project: made.id.clone(),
            text: "Ship it".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
            base: None,
        })
        .await
        .unwrap();
    let hits = client
        .call::<method::CrewRuleHitsGet>(CrewRuleHitsQuery {
            goal: goal.id.clone(),
            rule: None,
            limit: None,
        })
        .await
        .unwrap();
    assert!(hits.is_empty());
    let deciding = client
        .call::<method::CrewDecideRule>(DecideCrewRule {
            goal: goal.id.clone(),
            rule: "r0a1b2c3d4e5f".into(),
            decision: CrewRuleDecision::Confirm,
        })
        .await
        .unwrap_err();
    assert_eq!(deciding.code, ErrorCode::NotFound);
    let script = client
        .call::<method::CrewCommandScriptGet>(CrewCommandScriptQuery {
            task: "t00001".into(),
            question: "q1".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(script.code, ErrorCode::NotFound);
    let too_many = client
        .call::<method::CrewApproveCommands>(ApproveCrewCommands {
            items: (0..51)
                .map(|at| CrewApprovalTarget {
                    task: format!("t{at:05}"),
                    question: "q1".into(),
                })
                .collect(),
            approve: true,
            note: None,
            always: false,
        })
        .await
        .unwrap_err();
    assert_eq!(too_many.code, ErrorCode::InvalidRequest);
    let gone = client
        .call::<method::CrewApproveCommands>(ApproveCrewCommands {
            items: vec![CrewApprovalTarget {
                task: "t00001".into(),
                question: "q1".into(),
            }],
            approve: false,
            note: None,
            always: false,
        })
        .await
        .unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].id, "t00001");
    assert!(gone[0].task.is_none() && gone[0].error.is_some());
}
