//! What an agent's tasks run with follows the agent and its list.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewTask, Event};
use cm_remote::api::{CrewChange, CrewRunsWith};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::broadcast;

use super::{Fixture, fixture};
use crate::remote::crew::view::{AccountModels, View};

impl Fixture {
    fn viewing(&self) -> View {
        View {
            crew: Arc::clone(&self.crew),
            home: PathBuf::from("/Users/me"),
            claude: AccountModels::default(),
            crew2: false,
            crew3: false,
            crew4: false,
            codex: false,
        }
    }
}

/// What a phone is told of the task, from the first event it runs with `model` in.
async fn told(
    fixture: &Fixture,
    events: &mut broadcast::Receiver<Event>,
    id: &str,
    model: &str,
) -> CrewRunsWith {
    let view = fixture.viewing();
    let hearing = async {
        loop {
            if let Event::CrewTask(task) = events.recv().await.unwrap()
                && task.id == id
            {
                let runs = view.task(&task).runs;
                if runs.model_name.as_deref() == Some(model) {
                    return runs;
                }
            }
        }
    };
    let wait = Duration::from_secs(5);
    tokio::time::timeout(wait, hearing).await.expect("told")
}

/// Every task told of until now.
async fn heard(events: &mut broadcast::Receiver<Event>) -> Vec<String> {
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut tasks = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::CrewTask(task) = event {
            tasks.push(task.id);
        }
    }
    tasks
}

#[tokio::test(start_paused = true)]
async fn its_tasks_are_told_again_when_an_agent_or_its_list_changes() {
    let fixture = fixture().await;
    let id = fixture.start("Codex").await;
    fixture.engines.next().await;
    fixture.start("Front").await;
    fixture.engines.next().await;
    let shown = |task: &CrewTask| fixture.viewing().task(task).runs;
    assert_eq!(shown(&fixture.view(&id).await), CrewRunsWith::default());
    fixture.crew.follow_agents(fixture.stop.child_token());
    let mut events = fixture.events.subscribe();
    heard(&mut events).await;

    fixture.team.list_codex_models(&json!({"data": [{
        "id": "gpt-6", "displayName": "GPT-6", "isDefault": true,
        "supportedReasoningEfforts": [{"reasoningEffort": "high"}],
        "defaultReasoningEffort": "high",
    }]}));
    let runs = told(&fixture, &mut events, &id, "GPT-6").await;
    assert_eq!(runs.model.as_deref(), Some("gpt-6"));
    assert_eq!(runs.effort.as_deref(), Some("high"));
    let change = CrewChange::Task {
        task: Box::new(fixture.viewing().task(&fixture.view(&id).await)),
    };
    let sent = serde_json::to_value(&change).unwrap();
    assert_eq!(sent["task"]["modelName"], "GPT-6");
    assert!(sent["task"].get("takesEffort").is_none(), "{sent}");

    // Its own settings, as a person changed them; its list does not have that one.
    fixture
        .store
        .call(|store| {
            let mut agent = store.host_agent("a0001")?.expect("registered");
            agent.model = Some("gpt-6-mini".into());
            store.update_host_agent(&agent)
        })
        .await
        .unwrap();
    fixture.events.publish(Event::TeamAgents(Vec::new()));
    let runs = told(&fixture, &mut events, &id, "gpt-6-mini").await;
    assert_eq!(runs.effort, None);

    // The same again is not told.
    heard(&mut events).await;
    fixture.events.publish(Event::TeamAgents(Vec::new()));
    assert_eq!(heard(&mut events).await, Vec::<String>::new());
    // Nor is an account's task when an agent goes.
    fixture
        .store
        .call(|store| store.remove_host_agent("a0001"))
        .await
        .unwrap();
    fixture.events.publish(Event::TeamAgents(Vec::new()));
    assert_eq!(heard(&mut events).await, vec![id]);
}
