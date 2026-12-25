//! The supervisor against a scripted daemon: once the app stops the daemon the link stays
//! down, and `resume` connects again.

use std::time::Duration;

use cm_model::{Language, Profile};
use cm_platform::ipc::Listener;
use cm_proto::{
    ClientHello, ClientKind, Frame, FrameCodec, PROTOCOL_VERSION, Request, Response, ServerHello,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_util::codec::Framed;

use super::*;

/// Accepts one connection, greets it and answers every request with `null` until
/// `system.shutdown`, after which it hangs up like a stopping daemon.
async fn serve_once(listener: &Listener) {
    let stream = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    let ClientHello::Hello(_) = hello.decode_control::<ClientHello>().unwrap().unwrap();
    let welcome = ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: cm_proto::VERSION.into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    });
    connection
        .send(Frame::control(&welcome).unwrap())
        .await
        .unwrap();
    while let Some(Ok(frame)) = connection.next().await {
        let Some(Ok(request)) = frame.decode_control::<Request>() else {
            continue;
        };
        let answer = Response::new(request.id, Ok(Value::Null));
        connection
            .send(Frame::control(&answer).unwrap())
            .await
            .unwrap();
        if request.method == "system.shutdown" {
            return;
        }
    }
}

async fn wait_for(link: &DaemonLink, wanted: &ConnectionState) {
    let mut state = link.watch_state();
    tokio::time::timeout(
        Duration::from_secs(10),
        state.wait_for(|state| state == wanted),
    )
    .await
    .expect("the link reaches the state")
    .unwrap();
}

#[tokio::test]
async fn stays_down_after_stopping_the_daemon_until_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    let link = DaemonLink::new(
        ConnectOptions::existing(ClientKind::Gui, socket),
        None,
        false,
    );
    link.start();
    let first = async {
        serve_once(&listener).await;
    };
    let stop = async {
        wait_for(&link, &ConnectionState::Connected).await;
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(first, stop);

    let reconnected = tokio::time::timeout(Duration::from_millis(1500), listener.accept()).await;
    assert!(
        reconnected.is_err(),
        "the link must not reconnect after stopping the daemon"
    );

    link.resume();
    link.resume();
    let second = async {
        serve_once(&listener).await;
    };
    let connected = async {
        wait_for(&link, &ConnectionState::Connected).await;
        assert!(link.shared.supervising.load(Ordering::SeqCst));
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(second, connected);
    let third = tokio::time::timeout(Duration::from_millis(1500), listener.accept()).await;
    assert!(
        third.is_err(),
        "one supervisor only, and it stays down again"
    );
}

#[tokio::test]
async fn says_when_a_daemon_that_does_not_answer_waits_on_the_keychain() {
    let dir = tempfile::tempdir().unwrap();
    let paths = cm_client::Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    // A daemon that holds the folder and has been inside a keychain call for a while.
    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    let _lock = cm_platform::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    let note = paths.keychain_wait_file();
    std::fs::write(&note, "4242\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(5))
        .unwrap();

    let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
    let link = DaemonLink::new(options, Some(paths.clone()), false);
    link.start();
    wait_for(&link, &ConnectionState::WaitingForKeychain).await;

    // The person answered: the call ended, and the daemon starts answering.
    std::fs::remove_file(&note).unwrap();
    let listener = Listener::bind(&paths.socket()).unwrap();
    let serve = async {
        serve_once(&listener).await;
    };
    let connected = async {
        wait_for(&link, &ConnectionState::Connected).await;
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(serve, connected);
}

#[tokio::test]
async fn a_short_keychain_call_is_no_wait() {
    let dir = tempfile::tempdir().unwrap();
    let paths = cm_client::Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    let _lock = cm_platform::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    std::fs::write(paths.keychain_wait_file(), "4242\n").unwrap();

    let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
    let link = DaemonLink::new(options, Some(paths), false);
    link.start();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(link.state(), ConnectionState::Connecting);
    link.shared.stays_down.store(true, Ordering::SeqCst);
}

/// Answers every request on every connection with `null`, never hanging up, and keeps the name
/// of each method it was asked for in `asked`.
async fn serve_and_note(listener: Listener, asked: Arc<Mutex<Vec<String>>>) {
    while let Ok(stream) = listener.accept().await {
        let asked = asked.clone();
        tokio::spawn(async move {
            let mut connection = Framed::new(stream, FrameCodec::new());
            let Some(Ok(hello)) = connection.next().await else {
                return;
            };
            let ClientHello::Hello(_) = hello.decode_control::<ClientHello>().unwrap().unwrap();
            let welcome = ServerHello::Welcome(Welcome {
                protocol: PROTOCOL_VERSION,
                daemon_version: cm_proto::VERSION.into(),
                pid: 4242,
                profile: Profile::Prod,
                language: Language::En,
                outdated: false,
                busy: true,
                login: None,
            });
            connection
                .send(Frame::control(&welcome).unwrap())
                .await
                .unwrap();
            while let Some(Ok(frame)) = connection.next().await {
                let Some(Ok(request)) = frame.decode_control::<Request>() else {
                    continue;
                };
                asked.lock().unwrap().push(request.method.clone());
                let answer = Response::new(request.id, Ok(Value::Null));
                if connection
                    .send(Frame::control(&answer).unwrap())
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
    }
}

/// A link to a daemon that answers everything, what that daemon was asked, and the folder of its
/// socket.
async fn link_to_a_daemon(
    is_remote: bool,
) -> (DaemonLink, Arc<Mutex<Vec<String>>>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(serve_and_note(listener, asked.clone()));
    let link = DaemonLink::new(
        ConnectOptions::existing(ClientKind::Gui, socket),
        None,
        is_remote,
    );
    link.start();
    wait_for(&link, &ConnectionState::Connected).await;
    (link, asked, dir)
}

/// What a page may ask that a daemon on another computer must never get from this app, with
/// parameters each accepts.
fn requests_kept_from_another_computer() -> Vec<(&'static str, Value)> {
    let account = "0194e3a0-0000-7000-8000-000000000001";
    let password = "correct horse battery staple";
    let backup = json!({"path": "/Users/someone/a.cmbackup", "password": password});
    let copy = json!({"path": "/Users/someone/a.cmaccount", "password": password});
    vec![
        ("system.shutdown", json!({"force": true})),
        ("system.reset", json!({"confirm": "remove all data"})),
        (
            "instance.delete",
            json!({"id": account, "confirm": "claude1"}),
        ),
        (
            "instance.removeProvider",
            json!({"instance": account, "provider": "codex"}),
        ),
        ("auth.logout", Value::Null),
        ("backup.create", backup.clone()),
        ("backup.inspect", backup.clone()),
        ("backup.restore", backup),
        (
            "account.archive.create",
            json!({"instanceId": account, "path": "/Users/someone/a.cmaccount", "password": password}),
        ),
        ("account.archive.inspect", copy.clone()),
        ("account.archive.import", copy),
        (
            "folder.add",
            json!({"path": "/Users/someone/Projects", "instances": [account]}),
        ),
        ("diskLocation.check", json!({"path": "/Volumes/Disk"})),
        (
            "diskLocation.relocate",
            json!({"location": account, "path": "/Volumes/Disk"}),
        ),
        (
            "diskLocation.setDefault",
            json!({"to": {"kind": "folder", "path": "/Volumes/Disk"}}),
        ),
        (
            "instance.moveDisk",
            json!({"instance": account, "to": {"kind": "folder", "path": "/Volumes/Disk"}}),
        ),
        (
            "browser.openFile",
            json!({"instance": account, "path": "/Users/someone/Projects/index.html"}),
        ),
    ]
}

#[tokio::test]
async fn a_daemon_on_another_computer_is_never_stopped_erased_or_sent_this_computers_paths() {
    let (link, asked, _dir) = link_to_a_daemon(true).await;
    for (method, params) in requests_kept_from_another_computer() {
        let refused = link.call(method, params).await.unwrap_err();
        assert_eq!(
            refused.code,
            ErrorCode::InvalidRequest,
            "{method}: {refused:?}"
        );
        assert_eq!(
            refused.params.get("reason").map(String::as_str),
            Some(REMOTE_REASON),
            "{method}: {refused:?}"
        );
    }
    // Quitting with every account stopped leaves them running there; nor does a restart.
    link.stop_daemon().await.unwrap();
    let restart = link.restart_daemon().await.unwrap_err();
    assert_eq!(
        restart.params.get("reason").map(String::as_str),
        Some(REMOTE_REASON)
    );
    // The rest goes through, on the same connection as ever.
    let _ = link.call("instance.list", Value::Null).await;
    let _ = link.call("instance.stopAll", json!({})).await;
    assert_eq!(link.state(), ConnectionState::Connected);

    let asked = asked.lock().unwrap().clone();
    assert!(
        asked.iter().any(|method| method == "instance.list"),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|method| method == "instance.stopAll"),
        "{asked:?}"
    );
    for (method, _) in requests_kept_from_another_computer() {
        assert!(
            !asked.iter().any(|asked| asked == method),
            "{method} in {asked:?}"
        );
    }
    link.shared.stays_down.store(true, Ordering::SeqCst);
}

#[tokio::test]
async fn a_daemon_here_gets_every_request_a_page_makes() {
    let (link, asked, _dir) = link_to_a_daemon(false).await;
    for (method, params) in requests_kept_from_another_computer() {
        let _ = link.call(method, params).await;
    }
    let asked = asked.lock().unwrap().clone();
    for (method, _) in requests_kept_from_another_computer() {
        assert!(
            asked.iter().any(|asked| asked == method),
            "{method} not in {asked:?}"
        );
    }
    link.shared.stays_down.store(true, Ordering::SeqCst);
}
