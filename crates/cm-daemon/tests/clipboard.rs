//! Copies from Linux (OSC 52) through the whole path: the guest's terminal output, cm-guest
//! picking the sequence out, the daemon's rules, and the client. Clients that take copies
//! get the text right after their own input and nothing otherwise; everyone else, and
//! everyone once copying is turned off, sees the sequence unchanged. Queries never pass.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use bytes::Bytes;
use cm_client::{
    ConnectOptions, HeldEvent, HeldSession, Session, SessionEvent, attach, start_held,
};
use cm_proto::method;
use cm_proto::{
    AttachParams, ChatHostRole, ChatHostSlot, ChatRecord, ClientKind, NewChatHost,
    PreferencesPatch, Program, TerminalEnv, TtyRequest,
};
use common::login::running;
use common::real::RealDaemon;
use serde_json::json;

const TEXT: &str = "第一行\nsecond line";
/// `TEXT` as Claude Code writes it.
const SEQUENCE: &str = "\x1b]52;c;56ys5LiA6KGMCnNlY29uZCBsaW5l\x07";

async fn open(daemon: &RealDaemon, project: &Path, argv: &[&str], clipboard: bool) -> Session {
    let params = program(project, argv, clipboard);
    attach(&daemon.daemon.options(), params).await.unwrap()
}

fn program(project: &Path, argv: &[&str], clipboard: bool) -> AttachParams {
    AttachParams {
        instance: "Work".into(),
        program: Program::Shell {
            argv: Some(argv.iter().map(|arg| (*arg).to_owned()).collect()),
        },
        cwd: project.to_str().unwrap().into(),
        tty: Some(TtyRequest {
            cols: 80,
            rows: 24,
            term: String::new(),
        }),
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard,
        sub_session: false,
    }
}

/// Output and copies until the output contains `needle`, or the session ends.
async fn until(session: &mut Session, needle: &str) -> (String, Vec<String>) {
    let (mut output, mut copies) = (Vec::new(), Vec::new());
    tokio::time::timeout(common::WAIT, async {
        while let Some(event) = session.next_event().await {
            match event {
                SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => {
                    output.extend_from_slice(&bytes);
                    if String::from_utf8_lossy(&output).contains(needle) {
                        break;
                    }
                }
                SessionEvent::Clipboard(text) => copies.push(text),
                SessionEvent::ImagePasted { .. } => panic!("this client sent no image"),
                SessionEvent::Failed(error) => panic!("the session failed: {error:?}"),
                SessionEvent::Exit(_) => break,
                SessionEvent::Progress(_) | SessionEvent::Ready | SessionEvent::Notice(_) => {}
            }
        }
    })
    .await
    .unwrap();
    (String::from_utf8(output).unwrap(), copies)
}

/// Copies until the output of a terminal the daemon holds contains `needle`.
async fn held_until(session: &mut HeldSession, needle: &str) -> Vec<String> {
    let mut output: Vec<u8> = Vec::new();
    let mut copies = Vec::new();
    tokio::time::timeout(common::WAIT, async {
        while !String::from_utf8_lossy(&output).contains(needle) {
            match session.next_event().await {
                Some(HeldEvent::Stdout(bytes)) => output.extend_from_slice(&bytes),
                Some(HeldEvent::Clipboard(text)) => copies.push(text),
                Some(HeldEvent::Progress(_) | HeldEvent::Ready | HeldEvent::Resize(_)) => {}
                other => panic!("the terminal ended: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    copies
}

#[tokio::test]
async fn copies_reach_the_client_only_right_after_its_input() {
    let daemon = RealDaemon::start().await;
    let (_client, _, project) = running(&daemon).await;

    let mut session = open(&daemon, project.path(), &["copy", TEXT], true).await;
    let (output, copies) = until(&mut session, "ready").await;
    assert!(output.contains("ready") && copies.is_empty());
    // A mouse release, as Claude Code's copy-on-select sees it.
    let release = Bytes::from_static(b"\x1b[<0;10;5m");
    session.control().send_input(release).await.unwrap();
    let (output, copies) = until(&mut session, "copied").await;
    assert_eq!(copies, [TEXT]);
    assert!(!output.contains("\x1b]52"), "{output:?}");
    session.control().close().await.unwrap();

    // Written before the person did anything: neither copied nor shown.
    let echo = format!("{SEQUENCE}done");
    let mut session = open(&daemon, project.path(), &["echo", &echo], true).await;
    let (output, copies) = until(&mut session, "done").await;
    assert_eq!(output, "done");
    assert!(copies.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn answers_of_the_clients_terminal_let_no_copy_through() {
    let daemon = RealDaemon::start().await;
    let (_client, _, project) = running(&daemon).await;

    let mut session = open(&daemon, project.path(), &["copy", TEXT], true).await;
    until(&mut session, "ready").await;
    // Which terminal it is, and where its cursor is: nobody typed that.
    let answers = Bytes::from_static(b"\x1b[?1;2c\x1b[24;80R");
    session.control().send_input(answers).await.unwrap();
    let (output, copies) = until(&mut session, "copied").await;
    assert!(output.contains("copied") && copies.is_empty());
    assert!(!output.contains("\x1b]52"), "{output:?}");

    let key = Bytes::from_static(b"y");
    session.control().send_input(key).await.unwrap();
    let (_, copies) = until(&mut session, "copied").await;
    assert_eq!(copies, [TEXT]);
    session.control().close().await.unwrap();
    daemon.stop().await;
}

/// The terminal of a chat, which the daemon holds for the app.
#[tokio::test]
async fn answers_let_no_copy_through_in_a_held_terminal_either() {
    let daemon = RealDaemon::start().await;
    let (client, _, project) = running(&daemon).await;
    let host = client
        .call::<method::ChatHostCreate>(NewChatHost {
            instance: "Work".into(),
            cwd: project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 1})),
            provider: None,
        })
        .await
        .unwrap();
    let slot = ChatHostSlot {
        id: host.id,
        role: ChatHostRole::Terminal,
    };
    let app = ConnectOptions::existing(ClientKind::Gui, daemon.daemon.paths.socket());
    let params = program(project.path(), &["copy", TEXT], true);
    let mut session = start_held(&app, params, slot).await.unwrap();
    held_until(&mut session, "ready").await;

    let answers = Bytes::from_static(b"\x1b[?1;2c\x1b[24;80R");
    session.control().send_input(answers).await.unwrap();
    assert!(held_until(&mut session, "copied").await.is_empty());
    let key = Bytes::from_static(b"y");
    session.control().send_input(key).await.unwrap();
    assert_eq!(held_until(&mut session, "copied").await, [TEXT]);
    session.control().close().await.unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn others_see_the_sequence_unchanged_but_never_a_query() {
    let daemon = RealDaemon::start().await;
    let (client, _, project) = running(&daemon).await;

    let echo = format!("{SEQUENCE}\x1b]52;c;?\x07done");
    let mut session = open(&daemon, project.path(), &["echo", &echo], false).await;
    let (output, copies) = until(&mut session, "done").await;
    assert_eq!(output, format!("{SEQUENCE}done"));
    assert!(copies.is_empty());

    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            copy_from_linux: Some(false),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let mut session = open(&daemon, project.path(), &["copy", TEXT], true).await;
    until(&mut session, "ready").await;
    session
        .control()
        .send_input(Bytes::from_static(b"y"))
        .await
        .unwrap();
    let (output, copies) = until(&mut session, "copied").await;
    assert!(
        output.starts_with(&format!("{SEQUENCE}copied")),
        "{output:?}"
    );
    assert!(copies.is_empty());
    session.control().close().await.unwrap();
    daemon.stop().await;
}
