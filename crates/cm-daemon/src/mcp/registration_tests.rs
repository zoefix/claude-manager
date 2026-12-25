//! Linux keeps the registration it was given: a pass whose snapshot is unchanged, while Linux
//! says the registration's files are as the last write left them, runs nothing more there and
//! tells the hub nothing it already listens for. Linux says so through the files check alone
//! while nobody reads the MCP list, and through the scan while someone does.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::super::pipe::testing;
use super::super::{AccountBridge, Ended, GuestPipe, Launcher, ToGuest, serve};
use super::{Fixture, fixture, say};

/// How the registration's files are, as `cm-mcp-files` prints them (without the last newline).
const FIRST: &str = "1 2 3 4 5 6 7 8\n-\n-\n-\n-";
const SECOND: &str = "1 2 3 4 5 6 7 9\n-\n-\n-\n-";

/// What the registration and the scan report for those files.
fn token(files: &str) -> String {
    Sha256::digest(files.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Plays the account's Linux: a scan and the files check report the registration's files as
/// the test sets them, and a registration leaves them so. Each program it starts is named to
/// the test.
struct TokenLinux {
    files: Arc<Mutex<&'static str>>,
    started: mpsc::UnboundedSender<&'static str>,
}

impl Launcher for TokenLinux {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        let files = *self.files.lock().unwrap();
        let (program, reply) = if argv == [cm_instance::MCP_ACCOUNT] {
            (
                "scan",
                json!({"version": 1, "ok": true, "servers": [], "complete": true, "files": token(files)}),
            )
        } else if argv == [cm_instance::MCP_FILES] {
            ("files", json!(files))
        } else {
            assert_eq!(argv, [cm_instance::MCP_REGISTRATION]);
            (
                "registration",
                json!({"registered": 1, "conflicts": 0, "files": token(files)}),
            )
        };
        let _ = self.started.send(program);
        let (pipe, mut linux) = testing::pipe();
        tokio::spawn(async move {
            while let Some(ToGuest::Data(_)) = linux.reads.recv().await {}
            let line = match reply {
                Value::String(lines) => format!("{lines}\n"),
                reply => format!("{reply}\n"),
            };
            let _ = linux.writes.send(Bytes::from(line)).await;
        });
        Box::pin(async move { Ok(pipe) })
    }
}

struct Hub {
    input: mpsc::Sender<Bytes>,
    closing: CancellationToken,
    serving: tokio::task::JoinHandle<Ended>,
    answering: tokio::task::JoinHandle<()>,
    listens: Arc<AtomicUsize>,
}

impl Hub {
    fn start(fixture: &Fixture, bridge: &Arc<AccountBridge>, linux: TokenLinux) -> Self {
        let (pipe, mut hub) = testing::pipe();
        let input = hub.writes.clone();
        let closing = CancellationToken::new();
        let serving = tokio::spawn(serve(
            pipe,
            Arc::clone(bridge),
            Arc::clone(&fixture.host),
            Arc::new(linux),
            closing.clone(),
        ));
        let listens = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&listens);
        let answering = tokio::spawn(async move {
            while let Some(ToGuest::Data(bytes)) = hub.reads.recv().await {
                let message: Value = serde_json::from_slice(&bytes).unwrap();
                counted.fetch_add(1, Ordering::SeqCst);
                let ports: serde_json::Map<String, Value> = message["listen"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|server| (server["server"].as_str().unwrap().to_owned(), json!(41000)))
                    .collect();
                say(&hub, json!({"listening": ports})).await;
            }
        });
        Self {
            input,
            closing,
            serving,
            answering,
            listens,
        }
    }

    async fn ready(&self) {
        self.input
            .send(Bytes::from_static(b"{\"ready\":1}\n"))
            .await
            .unwrap();
    }

    async fn stop(self) {
        self.closing.cancel();
        self.serving.await.unwrap();
        self.answering.abort();
    }
}

async fn next(started: &mut mpsc::UnboundedReceiver<&'static str>) -> &'static str {
    tokio::time::timeout(Duration::from_secs(5), started.recv())
        .await
        .expect("Linux was asked nothing")
        .unwrap()
}

/// Whether Linux is asked nothing more for a while.
async fn stays_quiet(started: &mut mpsc::UnboundedReceiver<&'static str>) -> bool {
    tokio::time::timeout(Duration::from_millis(700), started.recv())
        .await
        .is_err()
}

/// Settings were saved, changing nothing the account is given: the loop looks again at once.
async fn nudge(fixture: &Fixture) {
    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, true)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_registration_linux_still_holds_is_not_written_again() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let files = Arc::new(Mutex::new(FIRST));
    let (started, mut programs) = mpsc::unbounded_channel();
    let hub = Hub::start(
        &fixture,
        &bridge,
        TokenLinux {
            files: Arc::clone(&files),
            started,
        },
    );
    hub.ready().await;
    // Nothing is known of a new hub's Linux: the first pass writes.
    assert_eq!(next(&mut programs).await, "files");
    assert_eq!(next(&mut programs).await, "registration");
    assert!(stays_quiet(&mut programs).await);
    let listens = hub.listens.load(Ordering::SeqCst);
    assert!(listens >= 1);

    nudge(&fixture).await;
    assert_eq!(next(&mut programs).await, "files");
    assert!(
        stays_quiet(&mut programs).await,
        "the same snapshot, the files as it left them: nothing to write"
    );
    assert_eq!(
        hub.listens.load(Ordering::SeqCst),
        listens,
        "the hub already listens for these"
    );

    // Someone changed the files in Linux: the registration is written again.
    *files.lock().unwrap() = SECOND;
    nudge(&fixture).await;
    assert_eq!(next(&mut programs).await, "files");
    assert_eq!(next(&mut programs).await, "registration");

    // So is a snapshot that changed, whatever the files, and before they are looked at.
    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, false)
        .await
        .unwrap();
    assert_eq!(next(&mut programs).await, "registration");
    assert_eq!(next(&mut programs).await, "files");
    assert!(stays_quiet(&mut programs).await);
    hub.stop().await;
}

#[tokio::test]
async fn a_new_hub_and_a_session_write_the_registration_whatever_linux_says() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let files = Arc::new(Mutex::new(FIRST));
    let (started, mut programs) = mpsc::unbounded_channel();
    let linux = || TokenLinux {
        files: Arc::clone(&files),
        started: started.clone(),
    };
    for _ in 0..2 {
        let hub = Hub::start(&fixture, &bridge, linux());
        hub.ready().await;
        assert_eq!(next(&mut programs).await, "files");
        assert_eq!(next(&mut programs).await, "registration");
        assert!(stays_quiet(&mut programs).await);
        // As before a Claude session: written whatever Linux holds.
        fixture
            .host
            .sync_registration(&bridge, &linux(), None)
            .await
            .unwrap();
        assert_eq!(next(&mut programs).await, "registration");
        hub.stop().await;
    }
}

/// The settings are Claude's: without it Linux is neither asked about them nor given any, looked
/// at or not, and they are written at once when it is back.
#[tokio::test]
async fn an_account_without_claude_has_no_settings_to_write() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    bridge.set_has_claude(false);
    let (started, mut programs) = mpsc::unbounded_channel();
    let hub = Hub::start(
        &fixture,
        &bridge,
        TokenLinux {
            files: Arc::new(Mutex::new(FIRST)),
            started: started.clone(),
        },
    );
    hub.ready().await;
    nudge(&fixture).await;
    fixture.host.list().await.unwrap();
    assert!(stays_quiet(&mut programs).await);

    bridge.set_has_claude(true);
    assert_eq!(next(&mut programs).await, "scan");
    assert_eq!(next(&mut programs).await, "registration");
    assert!(stays_quiet(&mut programs).await);

    // Nor does a conversation that starts just then write them.
    bridge.set_has_claude(false);
    let linux = TokenLinux {
        files: Arc::new(Mutex::new(FIRST)),
        started,
    };
    let synced = fixture.host.sync_registration(&bridge, &linux, None).await;
    synced.unwrap();
    assert!(stays_quiet(&mut programs).await);
    hub.stop().await;
}

#[tokio::test]
async fn the_vm_settings_are_scanned_while_someone_reads_the_list() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let files = Arc::new(Mutex::new(FIRST));
    let (started, mut programs) = mpsc::unbounded_channel();
    let hub = Hub::start(
        &fixture,
        &bridge,
        TokenLinux {
            files: Arc::clone(&files),
            started,
        },
    );
    hub.ready().await;
    assert_eq!(next(&mut programs).await, "files");
    assert_eq!(next(&mut programs).await, "registration");
    assert!(stays_quiet(&mut programs).await);

    // The list starts being read: a scan at once, and the registration Linux holds stays.
    fixture.host.list().await.unwrap();
    assert_eq!(next(&mut programs).await, "scan");
    assert!(stays_quiet(&mut programs).await);
    // A page polling the list is the same look: no pass of its own.
    fixture.host.list().await.unwrap();
    assert!(stays_quiet(&mut programs).await);
    nudge(&fixture).await;
    assert_eq!(next(&mut programs).await, "scan");
    assert!(stays_quiet(&mut programs).await);
    hub.stop().await;
}
