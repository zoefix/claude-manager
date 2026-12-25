//! An account stopped while the chat service takes a conversation in it up again by itself
//! (stage2.md, 執行者當掉後的重建) stays stopped: the conversation ends with it, as one whose
//! programs ended with the account does, and [繼續] takes it up with its queue. One the daemon's
//! own stop cuts off on its way back says so, as every other one does.

use std::time::Duration;

use cm_client::{ChatWatchItem, HeldEvent, HeldSession};
use cm_daemon::testing::RebuildTiming;
use cm_proto::chat::{ChatCommandResult, ChatOpened};
use cm_proto::{
    ChatHostEndedBy, ChatHostState, ChatRecoveryCause, ChatRecoveryState, InstanceState,
    InstanceTarget, NoticeCode, StopInstance, ViewerPlace, method,
};

use crate::record_gone_served::{args_of, taking_up};
use crate::recovery_support::{
    QUICK, Running, host_of, is_ended, is_listed, queue_after, rebuilt, running, send, start_turn,
    until_recovery,
};
use crate::served::{Served, events, eventually, has, next, until};
use crate::support::{NEXT, SESSION, WAIT};

/// Waits long enough for the account to be stopped meanwhile, on a busy computer too.
const SLOW: RebuildTiming = RebuildTiming {
    first_delay: Duration::from_secs(4),
    ..QUICK
};
/// Its wait is over while an account that takes its time is still stopping.
const SOON: RebuildTiming = RebuildTiming {
    first_delay: Duration::from_millis(500),
    ..QUICK
};

async fn stop_work(served: &Served) {
    let work = StopInstance {
        instance: "Work".into(),
        force: false,
    };
    let client = &served.run.client;
    client.call::<method::InstanceStop>(work).await.unwrap();
}

async fn is_left_stopped(served: &Served) {
    let work = InstanceTarget {
        instance: "Work".into(),
    };
    let client = &served.run.client;
    let view = client.call::<method::InstanceGet>(work).await.unwrap();
    let state = view.status.state;
    assert_eq!(state, InstanceState::Stopped, "the person stopped it");
}

/// Another conversation, whose `claude` the account waits for as it stops.
async fn stubborn(served: &Served) -> String {
    std::fs::write(served.run.ctl_file("claude-2.stubborn"), "").unwrap();
    let (host, _) = served.start_chat(taking_up(NEXT)).await;
    served.hello(&host, 2, NEXT).await;
    host
}

/// The bridge of `host` is killed, and the conversation waits to be taken up again.
async fn break_bridge(served: &Served, running: &mut Running) {
    let bridge = served.run.bridge(&running.host);
    std::fs::write(bridge.join("kill"), "").unwrap();
    rebuilt(&mut running.tab, &running.epoch).await;
    until_recovery(
        served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::BridgeEnded,
    )
    .await;
}

/// How often a bridge of `host` was started.
fn bridges(served: &Served, host: &str) -> usize {
    let programs = std::fs::read(served.run.bridge(host).join("program.json")).unwrap();
    let lines = programs.split(|byte| *byte == b'\n');
    lines.filter(|line| !line.is_empty()).count()
}

/// The account is left stopped and the conversation is over: nothing says any more that it
/// comes back.
async fn ended_with_the_account(served: &Served, running: &mut Running) {
    is_left_stopped(served).await;
    let items = until(&mut running.tab, |item| has(item, is_ended)).await;
    let ended = events(&items)
        .into_iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .find(is_ended)
        .unwrap();
    assert_eq!(ended["reason"], "exited");
    let over = ChatHostState::Ended {
        ended_by: ChatHostEndedBy::InstanceStopping,
    };
    let host = running.host.as_str();
    eventually(|| async { host_of(served, host).await.state == over }).await;
    assert_eq!(host_of(served, host).await.recovery, None);
}

/// The window on its terminal, which waited for the next `claude`, is told why none comes.
async fn hears_of_the_stop(mut window: HeldSession) {
    let mut told = Vec::new();
    while let Some(event) = tokio::time::timeout(WAIT, window.next_event())
        .await
        .unwrap_or_else(|_| panic!("the window heard no more: {told:?}"))
    {
        if !matches!(
            event,
            HeldEvent::Replay(_)
                | HeldEvent::Resize(_)
                | HeldEvent::Live { .. }
                | HeldEvent::Stdout(_)
        ) {
            told.push(event);
        }
    }
    assert!(
        matches!(
            &told[..],
            [HeldEvent::Relaunching, HeldEvent::Notice(notice), HeldEvent::Exit(_)]
                if notice.code == NoticeCode::InstanceStopping
        ),
        "{told:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_stopped_while_a_conversation_waits_to_come_back_is_not_started_for_it() {
    let served = Served::start().await;
    served.rebuild_within(SLOW);
    let mut running = running(&served, 1).await;
    let (host, chat) = (running.host.clone(), running.chat.clone());
    let window = served.run.terminal(&host).await;
    start_turn(&served, &mut running).await;
    let queued = send(&served, &chat, "k0", "for later", &[]).await;
    assert_eq!(queued, ChatCommandResult::Queued { position: 1 });

    break_bridge(&served, &mut running).await;
    stop_work(&served).await;
    // Its turn comes while the account is stopped.
    tokio::time::sleep(SLOW.first_delay + Duration::from_millis(500)).await;
    ended_with_the_account(&served, &mut running).await;
    hears_of_the_stop(window).await;
    assert_eq!(bridges(&served, &host), 1, "nothing was opened");

    // Closed, it is let go; [繼續] starts the account and takes it up as it was left.
    drop(running.tab);
    eventually(|| async { !is_listed(&served, &chat).await }).await;
    is_left_stopped(&served).await;
    let (_, again) = served.start_chat(taking_up(SESSION)).await;
    let args = args_of(&served, 2).await;
    assert!(
        args.ends_with(&["--resume".into(), SESSION.into()]),
        "{args:?}"
    );
    let mut tab = served.watch(&again.chat, "again", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a new viewer gets a snapshot");
    };
    queue_after(&mut tab, &snapshot, &["k0"]).await;
    served.stop().await;
}

/// An account that is asked to start while it stops does so as soon as it has stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_whose_turn_comes_while_the_account_is_stopping_does_not_start_it_again() {
    let served = Served::start().await;
    served.rebuild_within(SOON);
    let mut waiting = running(&served, 1).await;
    stubborn(&served).await;
    break_bridge(&served, &mut waiting).await;
    stop_work(&served).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    ended_with_the_account(&served, &mut waiting).await;
    served.stop().await;
}

/// Its bridge runs again by then, though no `claude` does yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_on_its_way_back_as_the_account_stops_ends_with_it() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let host = running.host.clone();
    let window = served.run.terminal(&host).await;
    // The next bridge never says that it is ready, for which a `claude` waits.
    std::fs::write(served.run.bridge(&host).join("ready.json"), "{}").unwrap();
    break_bridge(&served, &mut running).await;
    eventually(|| async { bridges(&served, &host) == 2 }).await;

    stop_work(&served).await;
    ended_with_the_account(&served, &mut running).await;
    hears_of_the_stop(window).await;
    assert!(!served.run.ctl_file("claude-2.args").exists());
    served.stop().await;
}

/// After an update the app goes on by itself with those the daemon's stop ended, and only those.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_the_daemon_stops_under_while_it_waits_says_so_after_the_restart() {
    let served = Served::start().await;
    served.rebuild_within(SOON);
    let mut waiting = running(&served, 1).await;
    let other = stubborn(&served).await;
    break_bridge(&served, &mut waiting).await;

    let served = served.restart().await;
    let over = ChatHostState::Ended {
        ended_by: ChatHostEndedBy::DaemonRestarted,
    };
    for host in [&waiting.host, &other] {
        assert_eq!(host_of(&served, host).await.state, over, "{host}");
    }
    served.stop().await;
}
