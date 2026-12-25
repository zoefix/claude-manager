//! Full access starts `claude` again on the same conversation: in the session it writes, never
//! the one a fork came from, the old one's exit taken for the relaunch's and what waited sent
//! at the new `hello`; and the desktop's own controls wait for `hello`. The terminal pane
//! follows each new `claude` rather than ending, and a relaunch that fails goes back to the
//! mode before.

use cm_client::{HeldEvent, HeldSession};
use cm_daemon::testing::{ProbeEvent, ProbeLaunch};
use cm_proto::ChatHostDetachReason;
use cm_proto::chat::desktop::{DesktopAction, DesktopRefresh};
use cm_proto::chat::{
    ChatAction, ChatCommand, ChatCommandResult, ChatEventBody, ItemBody, PermissionModeId,
};
use serde_json::json;

use crate::support::{
    NEXT, Run, SESSION, commands_until, contains, event, file_until, hello, open, send,
};

fn full_access(chat: &cm_proto::chat::ChatRef) -> ChatCommand {
    set_mode(chat, "full", PermissionModeId::Bypass)
}

fn set_mode(chat: &cm_proto::chat::ChatRef, key: &str, mode: PermissionModeId) -> ChatCommand {
    ChatCommand {
        chat: chat.clone(),
        key: key.into(),
        action: ChatAction::SetMode {
            mode,
            confirm_dangerous: mode == PermissionModeId::Bypass,
        },
        viewer: None,
    }
}

/// What the terminal pane hears, through the first event `last` takes.
async fn pane_until(
    pane: &mut HeldSession,
    mut last: impl FnMut(&HeldEvent) -> bool,
) -> Vec<HeldEvent> {
    let mut heard = Vec::new();
    loop {
        let event = tokio::time::timeout(crate::support::WAIT, pane.next_event())
            .await
            .unwrap_or_else(|_| panic!("the pane heard no more: {heard:?}"))
            .expect("the pane's stream goes on");
        let is_last = last(&event);
        heard.push(event);
        if is_last {
            return heard;
        }
    }
}

fn is_final(event: &HeldEvent) -> bool {
    matches!(
        event,
        HeldEvent::Detached(_) | HeldEvent::Exit(_) | HeldEvent::Failed(_)
    )
}

/// Attaches the pane again and waits until the `claude` it shows drew its box.
async fn watch_again(run: &Run, host: &str) -> HeldSession {
    let mut pane = run.terminal(host).await;
    let mut drawn = Vec::new();
    pane_until(&mut pane, |event| {
        if let HeldEvent::Stdout(bytes) = event {
            drawn.extend_from_slice(bytes);
        }
        assert!(!is_final(event), "the new claude goes on: {event:?}");
        contains(&drawn, "? for shortcuts".as_bytes())
    })
    .await;
    pane
}

/// Takes the viewer's events until the mode is `mode` with no switch on its way, after `from`.
async fn settled_in(
    viewer: &mut crate::support::Viewer,
    probe: &mut cm_daemon::testing::ChatProbe,
    from: usize,
    mode: PermissionModeId,
) {
    viewer
        .until(probe, |viewer| {
            viewer.events[from.min(viewer.events.len())..]
                .iter()
                .any(|event| {
                    matches!(&event.body, ChatEventBody::ControlsChanged { controls }
                        if controls.mode == Some(mode) && controls.switching.is_none())
                })
        })
        .await;
}

fn has_args(args: &[String], wanted: &[&str]) -> bool {
    args.windows(wanted.len()).any(|window| window == wanted)
}

async fn args_of(run: &Run, claude: u32) -> Vec<String> {
    let args = file_until(&run.ctl_file(&format!("claude-{claude}.args")), |bytes| {
        !bytes.is_empty()
    })
    .await;
    serde_json::from_slice(&args).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_access_starts_claude_again_and_the_conversation_goes_on() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    let refresh = DesktopAction::Refresh {
        what: DesktopRefresh::Context,
    };
    assert!(
        probe.desktop_command("d1", refresh.clone()).await.is_err(),
        "nothing to ask before hello"
    );
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    assert_eq!(
        probe.desktop_command("d2", refresh).await,
        Ok(ChatCommandResult::Done)
    );
    commands_until(&bridge, |command| command["type"] == "context").await;

    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    assert_eq!(
        args_of(&run, 2).await,
        [
            "--plugin-dir",
            "/fake/plugin",
            "--settings",
            r#"{"skipDangerousModePermissionPrompt":true,"env":{"CM_RENDEZVOUS":"/fake/s.json"}}"#,
            "--effort",
            "high",
            "--dangerously-skip-permissions",
            "--resume",
            SESSION,
        ]
    );
    run.say(&host.id, &[hello(SESSION)]);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(probe.status().ended, None, "the conversation goes on");
    assert_eq!(probe.status().chat, chat);
    drop(viewer);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_claude_starts_on_the_model_chosen_in_the_terminal() {
    let run = Run::start().await;
    let host = run.host().await;
    let start = ProbeLaunch::Resume(SESSION.into());
    let mut probe = run
        .chat_with(&host.id, start, |setup| setup.model = Some("sonnet".into()))
        .await;
    let mut viewer = open(&mut probe).await;
    assert!(has_args(&args_of(&run, 1).await, &["--model", "sonnet"]));
    let chosen = "claude-opus-5-6";
    let typed = json!({"kind": "model", "requestId": null, "model": chosen, "text": ""});
    run.say(&host.id, &[hello(SESSION), event(typed)]);
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                    if controls.model.as_deref() == Some(chosen))
            })
        })
        .await;
    // What [繼續] and a restart of the daemon go by.
    file_until(&probe.folder().join("conversation.json"), |bytes| {
        let saved: serde_json::Value = serde_json::from_slice(bytes).unwrap_or_default();
        saved["last"]["model"] == chosen
    })
    .await;
    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    assert!(has_args(&args_of(&run, 2).await, &["--model", chosen]));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_starts_again_in_its_own_session_never_the_one_it_came_from() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run.chat(&host.id, ProbeLaunch::Fork(SESSION.into())).await;
    let mut viewer = open(&mut probe).await;
    let stand_in = probe.status().chat;
    assert_ne!(stand_in.session, SESSION, "never the session it came from");
    let bridge = run.bridge(&host.id);
    let args = args_of(&run, 1).await;
    assert_eq!(
        args[args.len() - 3..],
        ["--resume", SESSION, "--fork-session"]
    );

    // The fork's plugin names its own session: the conversation goes on under it in place,
    // and something is said in it.
    run.say(&host.id, &[hello(NEXT)]);
    viewer
        .until(&mut probe, |viewer| {
            viewer.others.iter().any(|event| {
                matches!(event, ProbeEvent::Named { stand_in: named, chat }
                    if *named == stand_in && chat.session == NEXT)
            })
        })
        .await;
    assert!(
        !viewer
            .others
            .iter()
            .any(|event| matches!(event, ProbeEvent::Succeeded { .. })),
        "nothing ended: no successor"
    );
    assert!(probe.status().chain.is_empty());
    let commands = commands_until(&bridge, |command| command["type"] == "read_title").await;
    let title = commands
        .iter()
        .find(|command| command["type"] == "read_title");
    assert_eq!(title.unwrap()["id"], NEXT, "the fork's own title");
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let mut own = open(&mut probe).await;
    assert_eq!(own.chat.session, NEXT);
    run.say(
        &host.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": NEXT})),
            event(json!({"kind": "user", "text": "on my own", "origin": "composer", "images": 0})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    own.until(&mut probe, |viewer| {
        viewer.has(|body| {
            matches!(body, ChatEventBody::ItemAdded { item }
                if matches!(item.body, ItemBody::TurnEnd { .. }))
        })
    })
    .await;
    file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, format!(r#""resume":"{NEXT}""#).as_bytes())
    })
    .await;

    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    let args = args_of(&run, 2).await;
    assert_eq!(args[args.len() - 2..], ["--resume", NEXT]);
    assert!(
        !args
            .iter()
            .any(|arg| arg == SESSION || arg == "--fork-session")
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relaunch_takes_the_old_exit_as_its_own_and_goes_on_at_the_new_hello() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    // What is sent meanwhile waits for the new `claude`.
    let sent = probe
        .command(send(&chat, "k1", "after the switch"), Vec::new())
        .await;
    assert!(
        matches!(sent, Ok(ChatCommandResult::Queued { .. })),
        "{sent:?}"
    );

    // The old `claude` was stopped and its exit taken for the relaunch's: a new one starts.
    let args = args_of(&run, 2).await;
    assert!(
        args.iter()
            .any(|arg| arg == "--dangerously-skip-permissions")
    );
    let now = probe.status();
    assert_eq!(now.ended, None);
    assert!(now.is_linked, "a crew's lead did not break off");
    run.say(&host.id, &[hello(SESSION)]);
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                    if controls.mode == Some(PermissionModeId::Bypass))
            })
        })
        .await;
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "after the switch ");
    assert!(
        !viewer.has(|body| matches!(
            body,
            ChatEventBody::Ended { .. } | ChatEventBody::Cleared { .. }
        )),
        "one log, never ended"
    );
    assert_eq!(probe.status().chat, chat);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_pane_follows_claude_into_full_access_and_back() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    settled_in(&mut viewer, &mut probe, 0, PermissionModeId::Default).await;
    let mut pane = watch_again(&run, &host.id).await;
    let chat = probe.status().chat;

    let from = viewer.events.len();
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    let quick = set_mode(&chat, "quick", PermissionModeId::Default);
    assert!(
        probe.command(quick, Vec::new()).await.is_err(),
        "one switch at a time"
    );
    // The old `claude` ends, yet the pane is never told `exit`: it is told to follow.
    let heard = pane_until(&mut pane, is_final).await;
    assert!(heard.contains(&HeldEvent::Relaunching), "{heard:?}");
    assert_eq!(
        heard.last(),
        Some(&HeldEvent::Detached(ChatHostDetachReason::Relaunched))
    );
    assert!(has_args(
        &args_of(&run, 2).await,
        &["--dangerously-skip-permissions"]
    ));
    let mut pane = watch_again(&run, &host.id).await;
    run.say(&host.id, &[hello(SESSION)]);
    settled_in(&mut viewer, &mut probe, from, PermissionModeId::Bypass).await;

    // And out of full access the same way.
    let from = viewer.events.len();
    let back = set_mode(&chat, "back", PermissionModeId::Default);
    assert!(probe.command(back, Vec::new()).await.is_ok());
    let heard = pane_until(&mut pane, is_final).await;
    assert_eq!(
        heard.last(),
        Some(&HeldEvent::Detached(ChatHostDetachReason::Relaunched))
    );
    let args = args_of(&run, 3).await;
    assert!(has_args(&args, &["--permission-mode", "default"]));
    assert!(!has_args(&args, &["--dangerously-skip-permissions"]));
    let _pane = watch_again(&run, &host.id).await;
    run.say(&host.id, &[hello(SESSION)]);
    settled_in(&mut viewer, &mut probe, from, PermissionModeId::Default).await;
    assert_eq!(probe.status().ended, None, "one conversation throughout");
    assert!(!viewer.has(|body| matches!(body, ChatEventBody::Ended { .. })));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relaunch_that_fails_goes_back_to_the_mode_it_had() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    settled_in(&mut viewer, &mut probe, 0, PermissionModeId::Default).await;
    let mut pane = watch_again(&run, &host.id).await;
    let chat = probe.status().chat;
    // The `claude` full access starts ends at once, before its plugin says anything.
    std::fs::write(run.ctl_file("claude-2.exit"), "1").unwrap();

    let from = viewer.events.len();
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    let heard = pane_until(&mut pane, is_final).await;
    assert_eq!(
        heard.last(),
        Some(&HeldEvent::Detached(ChatHostDetachReason::Relaunched))
    );
    // A third goes back to the mode before, and the conversation with it.
    let args = args_of(&run, 3).await;
    assert!(
        has_args(&args, &["--permission-mode", "default"]),
        "{args:?}"
    );
    assert!(has_args(&args, &["--resume", SESSION]));
    let _pane = watch_again(&run, &host.id).await;
    run.say(&host.id, &[hello(SESSION)]);
    settled_in(&mut viewer, &mut probe, from, PermissionModeId::Default).await;
    assert!(
        viewer.has(|body| matches!(body, ChatEventBody::ItemAdded { item }
        if matches!(&item.body, ItemBody::Notice { code, params }
            if code == "mode_switch_failed"
                && params.get("detail").map(String::as_str) == Some("bypass"))))
    );
    assert_eq!(probe.status().ended, None, "the conversation goes on");
    assert!(
        !run.ctl_file("claude-4.args").exists(),
        "nothing more is started"
    );
    run.stop().await;
}

/// Its folder went meanwhile, a disk unplugged say: neither `claude` can be opened, and there is
/// nothing to wait for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relaunch_with_no_folder_left_to_start_in_ends_at_once() {
    let run = Run::start().await;
    let host = run.host().await;
    // In a mode that was named: nothing it waits for wakes it by chance.
    let mut probe = run
        .chat_with(&host.id, ProbeLaunch::Resume(SESSION.into()), |setup| {
            setup.mode = Some(PermissionModeId::Default);
        })
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    std::fs::remove_dir_all(run.project.path()).unwrap();

    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| matches!(body, ChatEventBody::Ended { .. }))
        })
        .await;
    assert!(!run.ctl_file("claude-2.args").exists());
    run.stop().await;
}
