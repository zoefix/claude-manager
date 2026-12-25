#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Duration;

use cm_model::Preferences;
use cm_model::Provider::{self, Claude, Codex};
use cm_proto::chat::ViewerKind;
use cm_proto::{ApiError, ChatRecord};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::watch;

use super::*;
use crate::chat::engines::testing::Memory;
use crate::chat::phone_hosts;
use crate::chat::recovery::{self, Breakage};
use crate::chat::runners::{LaunchChoice, LaunchStart, RunnerConfig, Starter};
use crate::chat::viewers::Watching;
use crate::chat::{DaemonArchive, Surroundings};
use crate::chat_host::{ChatHosts, fixture};
use crate::events::EventBus;
use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

const ACCOUNT: &str = "11111111-2222-4333-8444-555555555555";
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

fn a_tabs() -> ChatRecord {
    ChatRecord(json!({"v": 1, "tab": {"id": "t1"}}))
}

/// A conversation with `provider` that runs in a host with `record` and that nobody follows yet.
async fn begin(
    service: &Arc<ChatService>,
    provider: Provider,
    record: ChatRecord,
) -> (Arc<Live>, ScriptedConversation) {
    let hosts = &service.surroundings.hosts;
    let made = hosts
        .create(
            ACCOUNT.parse().unwrap(),
            provider,
            "/work/app".to_owned(),
            record,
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
    let live = Arc::new(Live::new(runner, host, false));
    service.add(Arc::clone(&live));
    (live, script)
}

/// Follows `live`, which is looked at once this returns.
async fn follow(service: &Arc<ChatService>, live: &Arc<Live>) {
    let (mut told, chat) = (service.subscribe(), live.chat());
    spawn(service, live);
    let is_it = |change: ChatChange| match change {
        ChatChange::Listed(entry) => entry.chat == chat,
        ChatChange::Gone(_) => false,
    };
    let looked = async { while !is_it(told.recv().await.unwrap()) {} };
    tokio::time::timeout(PATIENCE, looked).await.unwrap();
}

/// `live` ended, and is let go of as nobody watches it.
async fn goes(live: &Live, script: &ScriptedConversation) {
    let provider = live.host.provider;
    let let_go = tokio::time::timeout(PATIENCE, live.runner.finished()).await;
    assert!(let_go.is_ok(), "{provider:?} stays");
    assert_eq!(script.sent("gave_way").len(), 1, "{provider:?}");
}

/// What the account's new conversations with Claude are known to run on, once a conversation
/// with `provider` that named no model said it runs on `model`.
async fn known_after(provider: Provider, model: &str) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let (live, script) = begin(&service, provider, a_tabs()).await;
    let [ready, mut hello] = ready_and_hello();
    hello["model"] = json!(model);
    script.lines([ready, hello]);

    let mut told = service.subscribe();
    spawn(&service, &live);
    // What it says is read before it is listed.
    let first = tokio::time::timeout(PATIENCE, told.recv()).await;
    assert!(matches!(first, Ok(Ok(ChatChange::Listed(_)))));
    service.known.of(live.chat().instance).default_model
}

#[tokio::test]
async fn a_model_of_codexs_is_never_taken_for_what_new_ones_with_claude_run_on() {
    let model = "claude-opus-6";
    assert_eq!(known_after(Claude, model).await.as_deref(), Some(model));
    assert_eq!(known_after(Codex, "gpt-6").await, None);
}

/// Nobody said that what it may have left running is to be stopped.
#[tokio::test]
async fn what_ended_goes_unwatched_as_it_is_but_waits_in_its_tab_while_that_may_have_to_be() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    service.set_timing(Duration::from_millis(50), Duration::from_millis(10));
    let broke = || Some(recovery::stopped(Breakage::BridgeEnded, 3));

    let (waits, waiting) = begin(&service, Codex, a_tabs()).await;
    waits.host.set_recovery(broke());
    follow(&service, &waits).await;
    waiting.ended();
    for (provider, record, recovery) in [
        (Codex, phone_hosts::record(), broke()),
        (Codex, a_tabs(), None),
        (Claude, a_tabs(), broke()),
    ] {
        let (live, script) = begin(&service, provider, record).await;
        live.host.set_recovery(recovery);
        follow(&service, &live).await;
        script.ended();
        goes(&live, &script).await;
    }
    assert!(!waiting.is_closed(), "only its runner can stop what it ran");
}

#[tokio::test]
async fn one_with_codex_that_was_refused_before_anybody_looked_goes_too() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    service.set_timing(Duration::from_millis(50), Duration::from_millis(10));
    let (live, script) = begin(&service, Codex, a_tabs()).await;
    script.ended();
    spawn(&service, &live);
    goes(&live, &script).await;
}

#[tokio::test]
async fn one_with_claude_that_was_refused_before_anybody_looked_goes_once_its_tab_does() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    service.set_timing(Duration::from_millis(50), Duration::from_millis(10));
    let (live, script) = begin(&service, Claude, a_tabs()).await;
    let tab = Watching::new(&service.watchers, live.chat(), None, ViewerKind::Desktop);
    script.ended();
    follow(&service, &live).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!script.is_closed(), "a tab still shows it");
    drop(tab);
    goes(&live, &script).await;
}

#[tokio::test]
async fn its_window_hears_that_there_is_no_record_of_it_however_soon_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let (live, script) = begin(&service, Claude, a_tabs()).await;
    let session = live.chat().session;
    fixture::bridge(&live.host);
    let claude = fixture::terminal(&live.host, 80, 24);
    live.host.claude_left(claude);
    script.claude_refused(&format!("No conversation found with session ID: {session}"));
    follow(&service, &live).await;
    let gone = ApiError::not_found("conversation", &session);
    assert_eq!(live.host.terminal_failure(), Some(gone));
}
