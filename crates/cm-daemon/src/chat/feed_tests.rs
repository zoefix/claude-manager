#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Duration;

use cm_model::Preferences;
use cm_model::Provider::{Claude, Codex};
use cm_proto::ChatRecord;
use cm_proto::chat::{ChatEvent, ChatEventBody};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::watch;

use super::*;
use crate::chat::engines::testing::Memory;
use crate::chat::runners::{LaunchChoice, LaunchStart, RunnerConfig, Starter};
use crate::chat::{DaemonArchive, Surroundings, Watch};
use crate::chat_host::ChatHosts;
use crate::events::EventBus;
use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

/// A feed looks at either first of two things that are there together: one viewer who was told
/// everything proves nothing.
const VIEWERS: usize = 100;
const PATIENCE: Duration = Duration::from_secs(10);

fn service(data: &Path) -> Arc<ChatService> {
    let (_, preferences) = watch::channel(Preferences::default());
    ChatService::new(Surroundings {
        hosts: ChatHosts::new(
            &data.join("data"),
            &data.join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        ),
        accounts: Arc::new(|_| true),
        archive: Arc::new(DaemonArchive::default()),
        engines: Arc::new(Memory::default()),
    })
}

/// A conversation with `provider` that runs.
async fn begin(
    service: &Arc<ChatService>,
    provider: Provider,
) -> (Arc<Live>, ScriptedConversation) {
    let hosts = &service.surroundings.hosts;
    let made = hosts
        .create(
            cm_model::InstanceId::generate(),
            provider,
            "/work/app".to_owned(),
            ChatRecord(json!({})),
            "0.1.0".to_owned(),
        )
        .await
        .unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();

    let start = LaunchStart::New {
        session: uuid::Uuid::new_v4().to_string(),
    };
    let launch = LaunchChoice {
        provider,
        ..LaunchChoice::default()
    };
    let runners = ScriptedRunners::default();
    let config = RunnerConfig::new(start, launch);
    let runner = runners.start(Arc::clone(&host), config).unwrap();
    let script = runners.conversation(&host.id).unwrap();
    script.lines(ready_and_hello());
    let live = Arc::new(Live::new(runner, host, false));
    service.add(Arc::clone(&live));
    (live, script)
}

/// Every event `viewer` is given until its feed ends.
async fn until_it_ends(viewer: &mut Watch) -> Vec<ChatEvent> {
    let mut given = Vec::new();
    while let Some(push) = viewer.next().await {
        if let ChatPush::Events(batch) = push {
            given.extend(batch.events);
        }
    }
    given
}

#[tokio::test]
async fn everybody_who_watches_hears_of_the_end_though_the_runner_goes_with_it() {
    for provider in [Claude, Codex] {
        let dir = tempfile::tempdir().unwrap();
        let service = service(dir.path());
        let (live, script) = begin(&service, provider).await;
        let request = OpenChat {
            chat: live.chat(),
            epoch: None,
            after: None,
        };
        let mut viewers = Vec::new();
        for number in 0..VIEWERS {
            let viewer = Viewer::phone(&number.to_string(), None, Capability::V1.to_vec());
            viewers.push(service.open(viewer, request.clone()).await.unwrap());
        }

        // Nothing here waits: every feed finds a turn, the end and the runner gone at once.
        script.line(json!({"type": "event", "event": {"kind": "turn_start", "turn": "t1"}}));
        script.ended();
        live.runner.close().await;

        for mut viewer in viewers {
            let (_, first, _) = position(&viewer.opened, &request);
            let given = tokio::time::timeout(PATIENCE, until_it_ends(&mut viewer)).await;
            let given = given.unwrap();
            let who = format!("{provider:?}, {}", viewer.viewer);
            let last = given.last().map(|event| &event.body);
            assert!(
                matches!(last, Some(ChatEventBody::Ended { .. })),
                "{who}: {last:?}"
            );
            let numbers: Vec<u64> = given.iter().map(|event| event.seq).collect();
            let each_once: Vec<u64> = (first..).take(given.len()).collect();
            assert_eq!(numbers, each_once, "{who}");
        }
    }
}
