//! A conversation goes on only once its account's are in place: while its Linux still moves them to
//! this computer the record may hold only its beginning, and before this computer's are mounted
//! there Linux's own disk may hold an old copy. What is missing then would never come back.

use std::time::Duration;

use cm_daemon::testing::{ProbeLaunch, Records, ToolsStanding, records_in_linux, tools_stand};
use cm_proto::chat::{ChatAction, ChatCommand, ChatEventBody, PermissionModeId};
use cm_proto::{
    ChatHost, ChatHostEndedBy, ChatHostRoleState, ChatHostState, ChatHostTarget, ChatHostWait,
    ErrorCode, StopInstance, method,
};
use serde_json::json;

use crate::record_gone_served::{args_of, taking_up, terminal_until};
use crate::served::{Served, eventually};
use crate::support::{NEXT, Run, SESSION, commands_until, file_until, hello, open};

/// More than a start takes that waits for nothing.
const A_WHILE: Duration = Duration::from_secs(1);
/// More than a `claude` that is started again has to say `hello`.
const PAST_HELLO: Duration = Duration::from_secs(90);
/// One more conversation that this computer has no record of.
const LATER: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// From now on the account of `host` finds its conversations as `records` says.
fn finds(run: &Run, host: &ChatHost, records: Records) {
    records_in_linux(run.daemon.paths.data_dir(), host.instance, records).unwrap();
}

/// This computer holds a record of `session`, among those of `host`'s account.
fn hold(run: &Run, host: &ChatHost, session: &str) {
    let own = run.daemon.paths.instance_dir(host.instance);
    let folder = own.join("conversations").join("-w-app");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(format!("{session}.jsonl")), "{}\n").unwrap();
}

/// What a `claude` may have to wait for as it starts.
#[derive(Debug, Clone, Copy)]
enum Awaited {
    Records,
    Tools,
}

impl Awaited {
    fn is_there(self, run: &Run, host: &ChatHost, is_there: bool) {
        let data = run.daemon.paths.data_dir();
        match (self, is_there) {
            (Self::Records, true) => finds(run, host, Records::Joined),
            (Self::Records, false) => finds(run, host, Records::Moving),
            (Self::Tools, true) => tools_stand(data, host.instance, ToolsStanding::Ready).unwrap(),
            (Self::Tools, false) => {
                tools_stand(data, host.instance, ToolsStanding::Awaited).unwrap();
            }
        }
    }

    /// Whether the terminal of `host` waits for it now.
    async fn is_awaited(self, run: &Run, host: &ChatHost) -> bool {
        let hosts = run.hosts().await;
        let found = hosts.into_iter().find(|listed| listed.id == host.id);
        let wait = match self {
            Self::Records => Some(ChatHostWait::ConversationsMoving),
            Self::Tools => None,
        };
        found
            .and_then(|host| host.terminal)
            .is_some_and(|role| role.state == ChatHostRoleState::Starting && role.waits_for == wait)
    }
}

/// What the terminal of `host` says it waits for.
async fn waits_for(run: &Run, host: &ChatHost) -> Option<ChatHostWait> {
    let hosts = run.hosts().await;
    let found = hosts.into_iter().find(|listed| listed.id == host.id)?;
    found.terminal?.waits_for
}

fn is_taking_up(args: &[String], session: &str) -> bool {
    args.windows(2).any(|pair| pair == ["--resume", session])
}

/// The host of `session`, which is to go on while its account's are not in place, as `records`
/// says.
async fn waiting(served: &Served, session: &str, records: Records) -> ChatHost {
    let host = served.run.host().await;
    finds(&served.run, &host, records);
    let resume = taking_up(session);
    served.start_in(&host.id, resume).await.unwrap();
    let is_opening = |state: &ChatHostRoleState| *state == ChatHostRoleState::Starting;
    terminal_until(served, &host.id, is_opening).await;
    host
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_only_once_all_of_it_is_there() {
    let served = Served::start().await;
    let host = waiting(&served, SESSION, Records::Moving).await;
    // A new one reads no record: it starts at once, the first of the two.
    let (_, started) = served.start_chat(json!({})).await;
    let args = args_of(&served, 1).await;
    assert!(args.contains(&started.chat.session), "{args:?}");
    tokio::time::sleep(A_WHILE).await;
    assert!(!served.run.ctl_file("claude-2.args").exists());

    finds(&served.run, &host, Records::Joined);
    let args = args_of(&served, 2).await;
    assert!(is_taking_up(&args, SESSION), "{args:?}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_only_once_they_are_mounted() {
    let served = Served::start().await;
    let host = waiting(&served, SESSION, Records::Apart).await;
    for (records, wait) in [
        (Records::Apart, ChatHostWait::ConversationsNotMounted),
        (Records::Moving, ChatHostWait::ConversationsMoving),
    ] {
        finds(&served.run, &host, records);
        tokio::time::sleep(A_WHILE).await;
        assert_eq!(waits_for(&served.run, &host).await, Some(wait));
        assert!(
            !served.run.ctl_file("claude-1.args").exists(),
            "{records:?}"
        );
    }
    finds(&served.run, &host, Records::Joined);
    let args = args_of(&served, 1).await;
    assert!(is_taking_up(&args, SESSION), "{args:?}");
    assert_eq!(waits_for(&served.run, &host).await, None);
    served.stop().await;
}

/// What its Linux has of one this computer holds may be an old copy, which nobody goes on from;
/// whether it has any other is for its Claude Code to say.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_they_are_never_mounted_only_one_this_computer_holds_is_refused() {
    let served = Served::start().await;
    let other = waiting(&served, NEXT, Records::Apart).await;
    hold(&served.run, &other, SESSION);
    let held = waiting(&served, SESSION, Records::Apart).await;
    let args = args_of(&served, 1).await;
    assert!(is_taking_up(&args, NEXT), "{args:?}");
    let is_over = |state: &ChatHostRoleState| matches!(state, ChatHostRoleState::Failed { .. });
    let refused = terminal_until(&served, &held.id, is_over).await;
    let ChatHostRoleState::Failed { error } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(error.code, ErrorCode::ConversationsNotMounted);
    assert_eq!(waits_for(&served.run, &held).await, None);
    assert!(!served.run.ctl_file("claude-2.args").exists());

    // Its Linux runs for longer than that now: the next one is not kept waiting all over again.
    let later = served.run.host().await;
    served.start_in(&later.id, taking_up(LATER)).await.unwrap();
    let args = tokio::time::timeout(Duration::from_secs(5), args_of(&served, 2))
        .await
        .expect("it waits for nothing");
    assert!(is_taking_up(&args, LATER), "{args:?}");

    // Tried again, the one that was refused goes on once they are mounted.
    let again = waiting(&served, SESSION, Records::Apart).await;
    finds(&served.run, &again, Records::Joined);
    let args = args_of(&served, 3).await;
    assert!(is_taking_up(&args, SESSION), "{args:?}");
    served.stop().await;
}

/// A move that ended without all of them keeps nobody waiting either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_at_once_where_nothing_is_being_moved() {
    let served = Served::start().await;
    let ended = [(Records::Joined, SESSION), (Records::Joining, NEXT)];
    for (run, (records, session)) in (1..).zip(ended) {
        let host = served.run.host().await;
        finds(&served.run, &host, records);
        let resume = taking_up(session);
        served.start_in(&host.id, resume).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), args_of(&served, run))
            .await
            .expect("it waits for nothing");
    }
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_closed_or_stopped_meanwhile_never_starts() {
    let served = Served::start().await;
    let closed = waiting(&served, SESSION, Records::Apart).await;
    let target = ChatHostTarget {
        host: closed.id.clone(),
    };
    let client = &served.run.client;
    client.call::<method::ChatHostEnd>(target).await.unwrap();
    finds(&served.run, &closed, Records::Joined);
    tokio::time::sleep(A_WHILE).await;

    let stopped = waiting(&served, NEXT, Records::Moving).await;
    let work = StopInstance {
        instance: "Work".into(),
        force: false,
    };
    client.call::<method::InstanceStop>(work).await.unwrap();
    let ended = ChatHostState::Ended {
        ended_by: ChatHostEndedBy::InstanceStopping,
    };
    eventually(|| async {
        let hosts = served.run.hosts().await;
        hosts
            .iter()
            .any(|host| host.id == stopped.id && host.state == ended)
    })
    .await;
    assert!(!served.run.ctl_file("claude-1.args").exists());
    served.stop().await;
}

/// The bound of a lead's start is its Claude Code's, not that of what it waits for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_is_not_stuck_while_it_waits() {
    for awaited in [Awaited::Records, Awaited::Tools] {
        lead_waits_for(awaited).await;
    }
}

async fn lead_waits_for(awaited: Awaited) {
    let run = Run::start().await;
    let host = run.host().await;
    awaited.is_there(&run, &host, false);
    let bound = Duration::from_secs(1);
    let launch = ProbeLaunch::Resume(SESSION.into());
    let probe = run
        .chat_with(&host.id, launch, |setup| setup.lead = Some(bound))
        .await;
    tokio::time::sleep(3 * bound).await;
    assert!(!probe.status().is_stuck, "{awaited:?}");
    assert!(!run.ctl_file("claude-1.args").exists());

    awaited.is_there(&run, &host, true);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    eventually(|| async { probe.status().is_stuck }).await;
    run.stop().await;
}

/// Nor does the wait use up the time a `claude` that is started again has to say `hello`. On one
/// thread, whose clock can be moved.
#[tokio::test]
async fn a_switch_to_full_access_is_not_given_up_while_it_waits() {
    for awaited in [Awaited::Records, Awaited::Tools] {
        switch_waits_for(awaited).await;
    }
}

async fn switch_waits_for(awaited: Awaited) {
    let run = Run::start().await;
    let host = run.host().await;
    let launch = ProbeLaunch::Resume(SESSION.into());
    let mut probe = run.chat(&host.id, launch).await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    let bridge = run.bridge(&host.id);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;

    awaited.is_there(&run, &host, false);
    let switch = ChatCommand {
        chat: probe.status().chat,
        key: "full".into(),
        action: ChatAction::SetMode {
            mode: PermissionModeId::Bypass,
            confirm_dangerous: true,
        },
        viewer: None,
    };
    let switched = probe.command(switch, Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    eventually(|| awaited.is_awaited(&run, &host)).await;
    tokio::time::sleep(A_WHILE).await;
    tokio::time::pause();
    tokio::time::advance(PAST_HELLO).await;
    tokio::time::resume();
    tokio::time::sleep(A_WHILE).await;
    assert!(awaited.is_awaited(&run, &host).await, "{awaited:?}");

    awaited.is_there(&run, &host, true);
    let args = file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    let is_full = args.contains(&"--dangerously-skip-permissions".into());
    assert!(is_full && is_taking_up(&args, SESSION), "{args:?}");
    run.say(&host.id, &[hello(SESSION)]);
    let is_switched = |body: &ChatEventBody| {
        matches!(body, ChatEventBody::ControlsChanged { controls }
            if controls.mode == Some(PermissionModeId::Bypass) && controls.switching.is_none())
    };
    viewer
        .until(&mut probe, |viewer| viewer.has(is_switched))
        .await;
    run.stop().await;
}
