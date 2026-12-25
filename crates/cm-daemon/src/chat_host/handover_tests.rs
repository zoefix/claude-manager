use std::sync::Arc;

use cm_model::{InstanceId, Preferences};
use cm_proto::{
    ChatHostDetachReason, ChatHostEndedBy, ChatHostRole, ChatRecord, ExitStatus, Notice,
    NoticeCode, StreamEvent,
};
use serde_json::json;
use tokio::sync::{mpsc, watch};

use super::super::host::{Host, Surroundings};
use super::super::lifecycle::{NewLog, Outcome, Reservation, Reserved};
use super::super::outbox::Item;
use super::super::store::Saved;
use super::super::terminal_log::TerminalLog;
use super::super::test_sessions::size;
use crate::events::EventBus;

struct Fixture {
    host: Arc<Host>,
    _preferences: watch::Sender<Preferences>,
    _dir: tempfile::TempDir,
}

fn fixture(engine: cm_model::ChatEngine) -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let (preferences, receiver) = watch::channel(Preferences::default());
    let saved = Saved::new(
        crate::chat_host::limits::new_id(),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.56".into(),
        ChatRecord(json!({"v": 2})),
    );
    let host = Host::new(
        saved,
        None,
        Vec::new(),
        Surroundings {
            folder: dir.path().join("chats"),
            run_folder: dir.path().join("run"),
            events: EventBus::new(),
            preferences: receiver,
            signals: crate::chat_host::signals::Signals::new(),
        },
    );
    host.lock().engine = engine;
    Fixture {
        host: Arc::new(host),
        _preferences: preferences,
        _dir: dir,
    }
}

fn daemons() -> Fixture {
    fixture(cm_model::ChatEngine::Daemon)
}

fn reserve(host: &Host, role: ChatHostRole, viewer_id: Option<u64>) -> Reserved {
    let log = match role {
        ChatHostRole::Terminal => NewLog::Terminal(Box::new(TerminalLog::new(size(80, 24)))),
        ChatHostRole::Bridge => NewLog::Bridge,
    };
    let reserved = host
        .reserve(Reservation {
            role,
            log,
            clipboard: false,
            accepts_images: true,
            viewer_id,
        })
        .unwrap();
    assert!(host.running(role, reserved.generation));
    reserved
}

fn ended(host: &Host, role: ChatHostRole, reserved: &Reserved, code: i32) {
    let outcome = Outcome::Exited(ExitStatus::Code(code));
    host.session_ended(role, reserved.generation, outcome, None);
}

fn drained(items: &mut mpsc::UnboundedReceiver<Item>) -> Vec<String> {
    let mut seen = Vec::new();
    while let Ok(item) = items.try_recv() {
        seen.push(match item {
            Item::Event(StreamEvent::Ready {}) => "ready".to_owned(),
            Item::Event(StreamEvent::Relaunching {}) => "relaunching".to_owned(),
            Item::Detached(ChatHostDetachReason::Relaunched) => "relaunched".to_owned(),
            Item::Detached(ChatHostDetachReason::TakenOver) => "taken over".to_owned(),
            Item::Exit(ExitStatus::Code(code)) => format!("exit {code}"),
            Item::Event(StreamEvent::Notice(notice)) => format!("notice {:?}", notice.code),
            other => format!("{other:?}"),
        });
    }
    seen
}

#[tokio::test]
async fn the_window_on_a_daemon_terminal_follows_it_into_the_next_claude() {
    let fixture = daemons();
    let host = &fixture.host;
    let _bridge = reserve(host, ChatHostRole::Bridge, None);
    let first = reserve(host, ChatHostRole::Terminal, None);
    let mut window = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    host.relaunching();
    ended(host, ChatHostRole::Terminal, &first, 255);
    assert_eq!(drained(&mut window.items), ["relaunching"], "no exit");
    assert!(host.lock().has_viewer(), "it still watches");
    let second = reserve(host, ChatHostRole::Terminal, None);
    assert_eq!(drained(&mut window.items), ["relaunched"]);
    assert!(!host.lock().is_relaunching);
    // Attaching again watches the new one, live.
    let mut again = host.watch(ChatHostRole::Terminal, None, 8).unwrap();
    assert!(drained(&mut again.items).is_empty());
    assert_eq!(
        host.lock().terminal.as_ref().map(|role| role.generation),
        Some(second.generation)
    );
}

#[tokio::test]
async fn a_window_that_attaches_between_two_claudes_waits_for_the_next() {
    let fixture = daemons();
    let host = &fixture.host;
    let _bridge = reserve(host, ChatHostRole::Bridge, None);
    let first = reserve(host, ChatHostRole::Terminal, None);
    host.relaunching();
    ended(host, ChatHostRole::Terminal, &first, 255);
    let mut early = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    assert_eq!(drained(&mut early.items), ["relaunching"]);
    // Another window takes over the wait.
    let mut late = host.watch(ChatHostRole::Terminal, None, 8).unwrap();
    assert_eq!(drained(&mut early.items), ["taken over"]);
    reserve(host, ChatHostRole::Terminal, None);
    assert_eq!(drained(&mut late.items), ["relaunching", "relaunched"]);
}

#[tokio::test]
async fn with_no_claude_after_it_the_window_hears_how_the_last_one_ended() {
    let fixture = daemons();
    let host = &fixture.host;
    let bridge = reserve(host, ChatHostRole::Bridge, None);
    let terminal = reserve(host, ChatHostRole::Terminal, None);
    let mut window = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    ended(host, ChatHostRole::Terminal, &terminal, 0);
    assert!(drained(&mut window.items).is_empty(), "nobody said yet");
    // The conversation is over: its bridge goes, and the host with it.
    ended(host, ChatHostRole::Bridge, &bridge, 0);
    assert_eq!(drained(&mut window.items), ["exit 0"]);
    assert!(host.lock().parked.is_none());
}

#[tokio::test]
async fn a_window_that_waits_for_the_next_claude_hears_that_the_account_stops() {
    let told = ["relaunching", "notice InstanceStopping", "exit 255"];
    let stopping = NoticeCode::InstanceStopping;
    let fixture = daemons();
    let host = &fixture.host;
    let bridge = reserve(host, ChatHostRole::Bridge, None);
    let terminal = reserve(host, ChatHostRole::Terminal, None);
    let mut window = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    host.relaunching();
    ended(host, ChatHostRole::Terminal, &terminal, 255);
    let notice = Notice::new(stopping, Some(host.instance));
    host.notice(ChatHostRole::Bridge, bridge.generation, notice);
    let exited = Outcome::Exited(ExitStatus::Code(0));
    host.session_ended(
        ChatHostRole::Bridge,
        bridge.generation,
        exited,
        Some(stopping),
    );
    assert_eq!(drained(&mut window.items), told);

    // Nothing of the conversation runs while it waits to be taken up again.
    let fixture = daemons();
    let host = &fixture.host;
    let hold = host.hold().unwrap();
    let terminal = reserve(host, ChatHostRole::Terminal, None);
    let mut window = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    host.relaunching();
    ended(host, ChatHostRole::Terminal, &terminal, 255);
    host.account_ended(stopping);
    assert!(host.tap.subscribe().borrow().is_account_stopping);
    drop(hold);
    assert_eq!(drained(&mut window.items), told);
    assert_eq!(host.lock().ended, Some(ChatHostEndedBy::InstanceStopping));
}

#[tokio::test]
async fn a_window_that_leaves_while_it_waits_is_forgotten() {
    let fixture = daemons();
    let host = &fixture.host;
    let _bridge = reserve(host, ChatHostRole::Bridge, None);
    let terminal = reserve(host, ChatHostRole::Terminal, None);
    let window = host.watch(ChatHostRole::Terminal, None, 7).unwrap();
    ended(host, ChatHostRole::Terminal, &terminal, 255);
    host.viewer_left(ChatHostRole::Terminal, window.viewer_id);
    assert!(host.lock().parked.is_none());
    assert!(!host.lock().has_viewer());
}

#[tokio::test]
async fn a_terminal_the_app_runs_still_ends_its_window_with_its_program() {
    let fixture = fixture(cm_model::ChatEngine::App);
    let host = &fixture.host;
    let _bridge = reserve(host, ChatHostRole::Bridge, Some(1));
    let mut terminal = reserve(host, ChatHostRole::Terminal, Some(2));
    host.relaunching();
    ended(host, ChatHostRole::Terminal, &terminal, 255);
    let window = terminal.watching.as_mut().unwrap();
    assert_eq!(drained(&mut window.items), ["ready", "exit 255"]);
}
