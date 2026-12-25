//! 協作 of the second phone version over a real session: what only a phone that asked for
//! `crew2` is told, a command it could not be shown whole that it does not approve, and settings
//! that run on this computer, which no phone sets.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_proto::{Event, GiveCrewFolder, HostUsage, TeamMemberRef};
use cm_remote::api::{ApiError, CrewChoices, CrewRefusal};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::api::{Api, connected_to};
use crate::crew::Crew;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::accounts::NoAccounts;
use crate::remote::crew::{Crews, SharedFolder};

/// The fixture's crew and shared folder, its events said by the test.
pub(super) struct Told {
    crew: Arc<Crew>,
    folder: PathBuf,
    pub(super) events: broadcast::Sender<Event>,
}

#[async_trait]
impl Crews for Told {
    fn crew(&self) -> Result<Arc<Crew>, cm_proto::ApiError> {
        Ok(Arc::clone(&self.crew))
    }

    fn home(&self) -> PathBuf {
        PathBuf::from("/Users/nobody")
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, cm_proto::ApiError> {
        Ok(vec![SharedFolder {
            id: cm_model::FolderId::generate(),
            path: self.folder.display().to_string(),
        }])
    }

    async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), cm_proto::ApiError> {
        Ok(())
    }

    async fn host_usage(&self) -> Result<HostUsage, cm_proto::ApiError> {
        Err(cm_proto::ApiError::internal("no computer"))
    }

    async fn choices(&self, _worker: &TeamMemberRef) -> Result<CrewChoices, cm_proto::ApiError> {
        Ok(CrewChoices::default())
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        broadcast::channel(1).1
    }
}

/// A phone with every switch, that asked for `crew2` or did not.
async fn session(crew2: bool) -> (Fixture, Arc<Told>, Api) {
    let fixture = fixture().await;
    let features: &[&str] = if crew2 { &["crew2"] } else { &[] };
    let (told, api) = phone(&fixture, features).await;
    (fixture, told, api)
}

/// A phone with every switch, that asked for `features` and was given each.
pub(super) async fn phone(fixture: &Fixture, features: &[&str]) -> (Arc<Told>, Api) {
    let told = Arc::new(Told {
        crew: Arc::clone(&fixture.crew),
        folder: fixture.root.join("repo"),
        events: broadcast::channel(64).0,
    });
    let crews = Arc::clone(&told) as Arc<dyn Crews>;
    let mut api = connected_to(Arc::new(NoAccounts::default()), crews).await;
    api.switches(true, true).await;
    let asked = json!({ "chat": { "protocol": 1 }, "features": features });
    let described = api.call("computer.get", asked).await.unwrap();
    let given = (!features.is_empty()).then(|| json!(features));
    assert_eq!(described.get("features"), given.as_ref(), "{described}");
    (told, api)
}

/// The changes of 協作 the phone hears until the stream is quiet.
pub(super) async fn heard(api: &mut Api) -> Vec<Value> {
    let mut heard = Vec::new();
    while let Ok((_, body)) = tokio::time::timeout(Duration::from_secs(5), api.next_event()).await {
        heard.push(body);
    }
    heard
}

#[tokio::test(start_paused = true)]
async fn only_a_phone_with_crew2_hears_that_an_inbox_a_watch_or_a_job_changed() {
    for crew2 in [false, true] {
        let (fixture, told, mut api) = session(crew2).await;
        api.call("crew.watch", json!({})).await.unwrap();
        let project = fixture.project.clone();
        let inbox = cm_proto::CrewInbox {
            project: project.clone(),
            items: Vec::new(),
        };
        told.events.send(Event::CrewInbox(Box::new(inbox))).ok();
        let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
        told.events.send(Event::CrewGoal(Box::new(goal))).ok();
        let kinds: Vec<Value> = heard(&mut api)
            .await
            .into_iter()
            .flat_map(|body| match body["changes"].as_array() {
                Some(changes) => changes.iter().map(|one| one["kind"].clone()).collect(),
                None => vec![body["kind"].clone()],
            })
            .collect();
        assert!(kinds.contains(&json!("goal")), "{kinds:?}");
        assert_eq!(kinds.contains(&json!("inbox")), crew2, "{kinds:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_is_shown_whole_and_only_its_own_question_is_decided_on() {
    let (fixture, _told, mut api) = session(true).await;
    let task = fixture.start("Front").await;
    // As long as the crew takes one (it refuses characters a reader would not see): all of it.
    let long = format!("echo {}", "x".repeat(995));
    let ask = json!({ "question": "May I?", "command": long, "to": "you" });
    fixture.member(&task, "ask", ask).await.unwrap();
    let detail = api
        .call("crew.taskDetail", json!({ "task": task }))
        .await
        .unwrap();
    let command = &detail["task"]["question"]["command"];
    assert!(command.get("isCut").is_none(), "{detail}");
    assert_eq!(command["text"], long);
    let other = json!({ "task": task, "question": "q0", "approve": true });
    assert_eq!(
        api.call("crew.approve", other).await,
        Err(ApiError::Crew {
            reason: CrewRefusal::Answered,
            field: Some("question".into()),
            line: None
        })
    );
    assert!(fixture.view(&task).await.question.is_some(), "still asked");
}

#[tokio::test(start_paused = true)]
async fn what_runs_on_this_computer_is_set_only_there() {
    let (fixture, _told, mut api) = session(true).await;
    let project = fixture.project.clone();
    for field in ["handIn", "memberCommands", "machineCommand"] {
        let mut update = json!({ "project": project, "spareWorktrees": 1 });
        update[field] = json!("./run.sh");
        assert_eq!(
            api.call("crew.updateProject", update).await,
            Err(ApiError::Invalid {
                field: "body".into()
            }),
            "{field}"
        );
    }
    let update = json!({ "project": project, "spareWorktrees": 2, "keepMergedWorktrees": true });
    let changed = api.call("crew.updateProject", update).await.unwrap();
    assert_eq!(changed["workflow"]["spareWorktrees"], 2, "{changed}");
    assert_eq!(
        changed["workflow"]["keepMergedWorktrees"], true,
        "{changed}"
    );
}
