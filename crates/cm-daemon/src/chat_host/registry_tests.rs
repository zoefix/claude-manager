//! The registry of held hosts: kept ones coming back and going, and what the hosts say about
//! the conversations they ran.

use cm_proto::ChatHostRole;
use serde_json::json;

use super::*;
use crate::chat_host::lifecycle::{NewLog, Outcome, Reservation};
use crate::chat_host::screen::TerminalSize;
use crate::chat_host::terminal_log::TerminalLog;

fn days_ago(days: i64) -> Timestamp {
    Timestamp::now()
        .checked_sub(SignedDuration::from_hours(24 * days))
        .unwrap()
}

fn saved(touched_days_ago: i64) -> Saved {
    let mut saved = Saved::new(
        super::super::limits::new_id(),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.41".into(),
        ChatRecord(json!({"v": 1})),
    );
    saved.touched_at = days_ago(touched_days_ago);
    saved.ended_at = Some(saved.touched_at);
    saved
}

#[tokio::test]
async fn kept_hosts_come_back_ended_and_go_two_weeks_after_their_last_use() {
    let dir = tempfile::TempDir::new().unwrap();
    let (data, run) = (dir.path().join("data"), dir.path().join("run"));
    let (old, recent) = (saved(15), saved(13));
    // Its daemon stopped without saying when: it counts from now.
    let unsaid = Saved {
        ended_at: None,
        ..saved(20)
    };
    for kept in [&old, &recent, &unsaid] {
        store::save(&data.join("chats"), kept).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &data,
        &run,
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    hosts.sweep(Timestamp::now()).await;

    let listed = hosts.list(None, |_| true).await;
    let mut ids: Vec<_> = listed.iter().map(|host| host.id.clone()).collect();
    ids.sort();
    let mut expected = vec![recent.id.clone(), unsaid.id.clone()];
    expected.sort();
    assert_eq!(ids, expected);
    let reloaded = store::load_all(&data.join("chats"));
    assert!(reloaded.iter().all(|host| host.saved.ended_at.is_some()));
    assert_eq!(
        listed[0].state,
        cm_proto::ChatHostState::Ended {
            ended_by: ChatHostEndedBy::DaemonRestarted
        }
    );
    assert!(!store::folder(&data.join("chats"), &old.id).exists());

    assert!(
        hosts.list(None, |_| false).await.is_empty(),
        "hosts of deleted accounts go"
    );
    assert!(!store::folder(&data.join("chats"), &recent.id).exists());
}

#[tokio::test]
async fn a_kept_host_still_says_why_it_ended() {
    let dir = tempfile::TempDir::new().unwrap();
    let chats = dir.path().join("data").join("chats");
    let ends = [
        (Some(ChatHostEndedBy::Idle), ChatHostEndedBy::Idle),
        (
            Some(ChatHostEndedBy::InstanceStopping),
            ChatHostEndedBy::InstanceStopping,
        ),
        // It ran as its daemon stopped, or that daemon did not keep why.
        (None, ChatHostEndedBy::DaemonRestarted),
    ];
    let mut expected = Vec::new();
    for (kept, told) in ends {
        let host = Saved {
            ended_by: kept,
            ..saved(1)
        };
        store::save(&chats, &host).unwrap();
        expected.push((host.id, cm_proto::ChatHostState::Ended { ended_by: told }));
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let mut listed: Vec<_> = hosts.list(None, |_| true).await;
    listed.sort_by(|a, b| a.id.cmp(&b.id));
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    let listed: Vec<_> = listed
        .into_iter()
        .map(|host| (host.id, host.state))
        .collect();
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn a_removed_host_is_leaving_until_its_claude_ended() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let made = new_host(&hosts).await.unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();
    host.lock().launched = Some(session.to_owned());
    let size = TerminalSize::new(80, 24).unwrap();
    let terminal = host
        .reserve(Reservation {
            role: ChatHostRole::Terminal,
            log: NewLog::Terminal(Box::new(TerminalLog::new(size))),
            clipboard: false,
            accepts_images: false,
            viewer_id: Some(1),
        })
        .unwrap();
    let is_leaving = |session: &str| !hosts.leaving(host.instance, session).is_empty();
    assert!(!is_leaving(session), "it stays");

    hosts.remove(&host).await;
    assert!(is_leaving(session), "its claude was only told to end");
    assert!(!is_leaving("1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"));
    assert!(hosts.leaving(InstanceId::generate(), session).is_empty());
    let early = tokio::time::timeout(Duration::from_millis(50), host.until_claude_ended());
    assert!(early.await.is_err());

    let status = cm_proto::ExitStatus::Code(0);
    host.session_ended(
        ChatHostRole::Terminal,
        terminal.generation,
        Outcome::Exited(status),
        None,
    );
    host.until_claude_ended().await;
    assert!(!is_leaving(session));
}

#[tokio::test]
async fn knows_the_session_a_tab_on_the_apps_engine_runs() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let instance = InstanceId::generate();
    let made = hosts
        .create(
            instance,
            cm_model::Provider::Claude,
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
        .unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    assert_eq!(hosts.app_runs(session), None);
    assert_eq!(
        hosts.unnamed_app_tabs(),
        [instance],
        "starting, it may run any"
    );
    assert_eq!(hosts.last_ran(session).await, None);
    host.lock()
        .turns
        .apply(super::super::turns::Effect::Session(session.to_owned()));
    assert_eq!(
        hosts.app_runs(session),
        Some(instance),
        "whichever account asks for it"
    );
    assert!(hosts.unnamed_app_tabs().is_empty());
    assert_eq!(hosts.last_ran(session).await, Some(instance));
    host.lock().engine = cm_model::ChatEngine::Daemon;
    assert_eq!(
        hosts.app_runs(session),
        None,
        "the daemon runs that one itself"
    );
    host.lock().engine = cm_model::ChatEngine::App;
    hosts.remove(&host).await;
    assert_eq!(hosts.app_runs(session), None, "no longer live");
    assert_eq!(hosts.last_ran(session).await, None);
}

#[tokio::test]
async fn the_newest_host_that_ran_a_conversation_names_its_account() {
    let dir = tempfile::TempDir::new().unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let (older, newer) = (InstanceId::generate(), InstanceId::generate());
    for (instance, days) in [(older, 3), (newer, 1)] {
        let mut kept = saved(days);
        kept.instance = instance;
        kept.engine = cm_model::ChatEngine::Daemon;
        kept.chat = Some(cm_proto::chat::ChatRef {
            instance: instance.to_string().parse().unwrap(),
            session: session.into(),
        });
        store::save(&dir.path().join("data").join("chats"), &kept).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    assert_eq!(hosts.last_ran(session).await, Some(newer));
    assert!(
        hosts.unnamed_app_tabs().is_empty(),
        "ended hosts run nothing"
    );
}

#[tokio::test]
async fn knows_the_session_an_apps_claude_was_started_to_take_up() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let instance = InstanceId::generate();
    let made = hosts
        .create(
            instance,
            cm_model::Provider::Claude,
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
        .unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    host.lock().launched = Some(session.to_owned());
    assert_eq!(
        hosts.app_runs(session),
        Some(instance),
        "before its plugin says"
    );
    assert!(
        hosts.unnamed_app_tabs().is_empty(),
        "its account's Linux need not be asked which it takes up"
    );
    assert_eq!(hosts.last_ran(session).await, Some(instance));
    assert!(
        !hosts.app_runs_claude(session),
        "no `claude` starts or runs in it"
    );
    let next = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    host.lock()
        .turns
        .apply(super::super::turns::Effect::Session(next.to_owned()));
    assert!(
        hosts.app_runs(session).is_none() && hosts.app_runs(next) == Some(instance),
        "the plugin's word goes first"
    );
}

#[tokio::test]
async fn finds_the_live_hosts_of_a_conversation_on_either_engine() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let on_app = new_host(&hosts).await.unwrap();
    let on_app = hosts.get(&on_app.id, |_| true).await.unwrap();
    let on_daemon = new_host(&hosts).await.unwrap();
    let on_daemon = hosts.get(&on_daemon.id, |_| true).await.unwrap();
    new_host(&hosts).await.unwrap();
    assert!(hosts.running(session).is_empty());

    on_app.lock().launched = Some(session.to_owned());
    on_daemon
        .adopt(cm_proto::chat::ChatRef {
            instance: on_daemon.instance.to_string().parse().unwrap(),
            session: session.into(),
        })
        .unwrap();
    let running = |hosts: &ChatHosts| {
        let mut ids: Vec<String> = hosts
            .running(session)
            .into_iter()
            .map(|host| host.id.clone())
            .collect();
        ids.sort();
        ids
    };
    let mut both = [on_app.id.clone(), on_daemon.id.clone()];
    both.sort();
    assert_eq!(running(&hosts), both);
    on_daemon.end_for_desktop();
    let left = std::slice::from_ref(&on_app.id);
    assert_eq!(running(&hosts), left, "an ended one is not");
    assert!(on_daemon.lock().is_of(session), "it still says what it ran");
}

async fn new_host(hosts: &ChatHosts) -> Result<ChatHost, ApiError> {
    hosts
        .create(
            InstanceId::generate(),
            cm_model::Provider::Claude,
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
}

#[tokio::test]
async fn only_live_hosts_hold_a_place_and_ended_ones_stay_for_their_tabs() {
    let dir = tempfile::TempDir::new().unwrap();
    let data = dir.path().join("data");
    // As many ended ones as there is room for, kept by an earlier daemon.
    let kept: Vec<Saved> = (0..MAX_CHAT_HOSTS).map(|_| saved(1)).collect();
    for host in &kept {
        store::save(&data.join("chats"), host).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &data,
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let mut live = Vec::new();
    for _ in 0..MAX_CHAT_HOSTS {
        live.push(new_host(&hosts).await.expect("ended hosts hold no place"));
    }
    let refused = new_host(&hosts).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    assert_eq!(
        refused.param("limit"),
        Some(MAX_CHAT_HOSTS.to_string().as_str())
    );
    assert_eq!(
        refused.message,
        format!("at most {MAX_CHAT_HOSTS} chats can run at once")
    );
    // Every ended one is still there with its record, for its tab to open and go on from.
    let listed = hosts.list(None, |_| true).await;
    assert_eq!(listed.len(), 2 * MAX_CHAT_HOSTS);
    for ended in &kept {
        let host = listed.iter().find(|host| host.id == ended.id).unwrap();
        assert!(matches!(host.state, cm_proto::ChatHostState::Ended { .. }));
        assert_eq!(host.record, ended.record);
    }
    assert!(store::folder(&data.join("chats"), &kept[0].id).exists());

    // One that ends makes room, and stays too.
    let ending = hosts.get(&live[0].id, |_| true).await.unwrap();
    ending.end_idle(Duration::ZERO);
    assert!(!ending.lock().is_live());
    new_host(&hosts).await.unwrap();
    assert_eq!(
        new_host(&hosts).await.unwrap_err().code,
        ErrorCode::ChatLimitReached
    );
    assert_eq!(
        hosts.list(None, |_| true).await.len(),
        2 * MAX_CHAT_HOSTS + 1
    );
    // What closing a live one's tab does.
    let closed = hosts.get(&live[1].id, |_| true).await.unwrap();
    hosts.remove(&closed).await;
    new_host(&hosts).await.unwrap();
}

/// An answer to a client gives as many as fit in it (`batches.rs`); the daemon's own questions
/// get them all.
#[tokio::test]
async fn the_daemon_itself_is_given_every_host_oldest_first_however_much_they_are() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let draft = "x".repeat(cm_proto::MAX_CHAT_RECORD_BYTES - 1024);
    let mut oldest_first = Vec::new();
    for days in (1..=34).rev() {
        let mut kept = saved(1);
        kept.created_at = days_ago(days);
        kept.record = ChatRecord(json!({"v": 1, "draft": draft}));
        let host = Arc::new(hosts.host(kept, Some(ChatHostEndedBy::Exited), Vec::new()));
        oldest_first.push(host.id.clone());
        hosts.map().insert(host.id.clone(), host);
    }
    let listed = hosts.list(None, |_| true).await;
    let bytes = serde_json::to_vec(&listed).unwrap().len();
    assert!(bytes > super::super::batches::MAX_ANSWER_BYTES, "{bytes}");
    assert!(listed.iter().all(|host| host.next.is_none()));
    let ids: Vec<_> = listed.into_iter().map(|host| host.id).collect();
    assert_eq!(ids, oldest_first);
}

#[tokio::test]
async fn the_crews_and_plugins_hosts_take_none_of_the_persons_places() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    for record in [
        team_owned::member_record("gab123", "oab123", "tab123"),
        ChatRecord(json!({"madeFor": "plugin"})),
    ] {
        hosts
            .create(
                InstanceId::generate(),
                cm_model::Provider::Claude,
                "/Users/someone/app".into(),
                record,
                "0.1.41".into(),
            )
            .await
            .unwrap();
    }
    for _ in 0..MAX_CHAT_HOSTS {
        new_host(&hosts).await.unwrap();
    }
    assert_eq!(
        new_host(&hosts).await.unwrap_err().code,
        ErrorCode::ChatLimitReached
    );
}
