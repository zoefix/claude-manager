//! Getting a session's servers ready while its Linux is slow or says nothing: one of the crew's
//! opens with its tools or not at all, a person's does not wait long, and many opened at once
//! do not keep each other from theirs.
#![cfg(unix)]

use std::collections::BTreeMap;

use bytes::Bytes;
use cm_model::{Language, SessionId};
use cm_proto::{McpTransport, McpVmScope};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use super::pipe::testing;
use super::session::{NoTools, no_tools};
use super::tests::{Fixture, fixture, say};
use super::*;
use crate::runtime::SessionOutput;

/// Longer than anything here waits.
const NEVER: Duration = Duration::from_secs(1_000_000);
const TASK: &str = "builtin:task/t7k2a/k0123456789ab";

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// An account's Linux whose programs each take their time, as many at once as it can.
struct Linux {
    takes: Mutex<BTreeMap<&'static str, Duration>>,
    /// What it says it has of its own.
    own: Mutex<Vec<Value>>,
    is_gone: Mutex<bool>,
    at_once: Arc<Semaphore>,
    ran: Mutex<Vec<&'static str>>,
    files: Arc<Mutex<BTreeMap<String, Value>>>,
    /// What was last registered in it, which its `claude` reads too.
    registered: Arc<Mutex<Value>>,
}

impl Linux {
    fn new(at_once: usize, takes: &[(&'static str, Duration)]) -> Arc<Self> {
        Arc::new(Self {
            takes: Mutex::new(takes.iter().copied().collect()),
            own: Mutex::default(),
            is_gone: Mutex::default(),
            at_once: Arc::new(Semaphore::new(at_once)),
            ran: Mutex::default(),
            files: Arc::default(),
            registered: Arc::default(),
        })
    }

    fn now_takes(&self, program: &'static str, time: Duration) {
        self.takes.lock().unwrap().insert(program, time);
    }

    /// The servers of the configuration `session` was started with.
    fn servers(&self, session: &SessionMcp) -> serde_json::Map<String, Value> {
        let files = self.files.lock().unwrap();
        let servers = files[&session.path]["mcpServers"].as_object().unwrap();
        servers.clone()
    }

    fn has_registered(&self, server: &str) -> bool {
        let registered = self.registered.lock().unwrap();
        registered["mcpServers"].get(server).is_some()
    }
}

impl Launcher for Linux {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        if *self.is_gone.lock().unwrap() {
            return Box::pin(async { Err("no channel".to_owned()) });
        }
        let program = match argv[0].as_str() {
            cm_instance::MCP_ACCOUNT => "names",
            cm_instance::MCP_FILES => "files",
            cm_instance::MCP_REGISTRATION => "registration",
            _ => "write",
        };
        self.ran.lock().unwrap().push(program);
        let takes = self.takes.lock().unwrap().clone();
        let own = json!(*self.own.lock().unwrap());
        let (at_once, files) = (Arc::clone(&self.at_once), Arc::clone(&self.files));
        let registered = Arc::clone(&self.registered);
        let (pipe, mut inside) = testing::pipe();
        tokio::spawn(async move {
            let mut said = Vec::new();
            while let Some(ToGuest::Data(bytes)) = inside.reads.recv().await {
                said.extend_from_slice(&bytes);
            }
            let said: Value = serde_json::from_slice(&said).unwrap_or_default();
            // Every shared folder's, for the MCP list.
            let is_scan = said["operation"] == "scan";
            let takes = takes.get(if is_scan { "scan" } else { program });
            let _room = at_once.acquire().await;
            tokio::time::sleep(takes.copied().unwrap_or_default()).await;
            let answer = match program {
                "names" => {
                    json!({"version": 1, "ok": true, "servers": own, "complete": true}).to_string()
                }
                "files" => String::new(),
                "registration" => {
                    *registered.lock().unwrap() = said;
                    json!({"registered": 0, "conflicts": 0}).to_string()
                }
                _ => {
                    let path = format!("/home/zoe/.cache/cm-mcp/configs/{}.json", argv[2]);
                    files.lock().unwrap().insert(path.clone(), said);
                    format!("{path}\n")
                }
            };
            let _ = inside.writes.send(Bytes::from(answer)).await;
        });
        Box::pin(async move { Ok(pipe) })
    }
}

/// An account on such a Linux.
struct Account {
    fixture: Fixture,
    bridge: Arc<AccountBridge>,
    linux: Arc<Linux>,
}

impl Account {
    async fn on(linux: Arc<Linux>) -> Self {
        let fixture = fixture().await;
        let bridge = AccountBridge::new(fixture.sharing);
        Self {
            fixture,
            bridge,
            linux,
        }
    }

    /// Its hub runs, which keeps the persistent registration too, and listens for all it is
    /// asked to.
    async fn start_hub(&self) {
        let (pipe, mut hub) = testing::pipe();
        tokio::spawn(serve(
            pipe,
            Arc::clone(&self.bridge),
            Arc::clone(&self.fixture.host),
            Arc::clone(&self.linux) as Arc<dyn Launcher>,
            CancellationToken::new(),
        ));
        say(&hub, json!({"ready": 1})).await;
        tokio::spawn(async move {
            while let Some(ToGuest::Data(bytes)) = hub.reads.recv().await {
                let message: Value = serde_json::from_slice(&bytes).unwrap();
                if let Some(listen) = message["listen"].as_array() {
                    let ports = listen
                        .iter()
                        .map(|item| (item["server"].as_str().unwrap().to_owned(), json!(41000)))
                        .collect::<serde_json::Map<_, _>>();
                    say(&hub, json!({"listening": ports})).await;
                }
            }
        });
        let _ = self.bridge.hub_runs().wait_for(|runs| *runs).await;
    }

    async fn turn_off(&self, server: &str) {
        let (host, account) = (&self.fixture.host, self.fixture.sharing);
        host.set_enabled(server, account, false).await.unwrap();
    }

    /// Opens a session, a task's where `is_crews`, and says which servers it has and how long
    /// that took.
    async fn open(&self, is_crews: bool) -> (Result<Vec<String>, NoTools>, u64) {
        let (servers, took) = self.prepare(is_crews).await;
        (servers.map(|servers| names(&servers)), took)
    }

    async fn prepare(
        &self,
        is_crews: bool,
    ) -> (Result<serde_json::Map<String, Value>, NoTools>, u64) {
        let began = Instant::now();
        let tools = SessionTools {
            task: is_crews.then_some(TASK),
            ..SessionTools::default()
        };
        let app = self.fixture.repo.join("app");
        let prepared = self
            .fixture
            .host
            .prepare_session(
                &self.bridge,
                self.linux.as_ref(),
                SessionId::generate(),
                &app,
                tools,
            )
            .await;
        let took = began.elapsed().as_secs();
        let servers = |config: SessionMcp| self.linux.servers(&config);
        (
            prepared.map(|config| config.map(servers).unwrap_or_default()),
            took,
        )
    }
}

fn names(servers: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut names: Vec<_> = servers.keys().cloned().collect();
    names.sort();
    names
}

/// One of Linux's own.
fn own(name: &str, scope: McpVmScope, path: Option<&str>) -> Value {
    json!(vm_protocol::Entry {
        key: vm_protocol::key(scope, path, name),
        name: name.to_owned(),
        scope,
        path: path.map(str::to_owned),
        transport: McpTransport::Stdio {
            command: "cat".to_owned(),
            args: Vec::new(),
            env_names: Vec::new(),
        },
        enabled: true,
        fingerprint: "a".repeat(64),
        problem: None,
    })
}

fn all(is_crews: bool) -> Vec<String> {
    let own = is_crews.then_some("task");
    ["echo", "local-only", "remote"]
        .into_iter()
        .chain(own)
        .chain(["web"])
        .map(str::to_owned)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_slow_registration_keeps_no_session_from_its_tools() {
    let slow = seconds(20);
    let linux = Linux::new(100, &[("registration", slow), ("names", slow)]);
    let account = Account::on(linux).await;
    account.start_hub().await;
    for is_crews in [true, false] {
        let (servers, took) = account.open(is_crews).await;
        assert_eq!(servers, Ok(all(is_crews)));
        assert!(took <= 6, "it waited {took} s for what it does not need");
    }
    let ran = account.linux.ran.lock().unwrap();
    let registrations = ran.iter().filter(|ran| **ran == "registration").count();
    assert_eq!(registrations, 1, "opening one registers nothing: {ran:?}");
}

/// What it cannot do without may take just as long.
#[tokio::test(start_paused = true)]
async fn a_session_waits_for_a_linux_that_takes_twenty_seconds() {
    let account = Account::on(Linux::new(100, &[("write", seconds(20))])).await;
    account.start_hub().await;
    for is_crews in [true, false] {
        let (servers, took) = account.open(is_crews).await;
        assert_eq!(servers, Ok(all(is_crews)));
        assert!((20..=21).contains(&took), "after {took} s");
    }
}

#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_without_its_tools_and_a_person_waits_no_longer() {
    let account = Account::on(Linux::new(100, &[("write", NEVER)])).await;
    account.start_hub().await;
    let (servers, took) = account.open(true).await;
    assert_eq!(servers, Err(NoTools));
    assert!((85..=90).contains(&took), "after {took} s");
    let (servers, took) = account.open(false).await;
    assert_eq!(servers, Err(NoTools));
    assert_eq!(took, 30);

    // What fails at once is tried again, for the crew's as long as it may take.
    *account.linux.is_gone.lock().unwrap() = true;
    let (servers, took) = account.open(false).await;
    assert_eq!((servers, took), (Err(NoTools), 4));
    let (servers, took) = account.open(true).await;
    assert_eq!(servers, Err(NoTools));
    assert!((85..=90).contains(&took), "after {took} s");
}

#[tokio::test(start_paused = true)]
async fn one_of_the_crews_opens_as_soon_as_its_linux_gets_better() {
    let account = Account::on(Linux::new(100, &[("write", NEVER)])).await;
    account.start_hub().await;
    let better = async {
        tokio::time::sleep(seconds(40)).await;
        account.linux.now_takes("write", seconds(1));
    };
    let ((servers, took), ()) = tokio::join!(account.open(true), better);
    assert_eq!(servers, Ok(all(true)));
    assert!((60..=70).contains(&took), "after {took} s");
}

/// In a Linux that gets to one thing at a time, and is still at the registration.
#[tokio::test(start_paused = true)]
async fn ten_sessions_opened_at_once_all_have_their_tools() {
    let each = seconds(1);
    let takes = ["files", "registration", "names", "write"].map(|program| (program, each));
    let account = Account::on(Linux::new(1, &takes)).await;
    account.start_hub().await;
    let opening = (0..10).map(|number| account.open(number % 2 == 0));
    let opened = futures::future::join_all(opening).await;
    for (number, (servers, took)) in opened.into_iter().enumerate() {
        assert_eq!(servers, Ok(all(number % 2 == 0)), "{number}");
        assert!(took <= 30, "{number} waited {took} s");
    }
}

/// Its hub is only starting and nothing is registered in it, so that Linux takes the servers of
/// a shared folder's `.mcp.json` for its own.
#[tokio::test(start_paused = true)]
async fn a_session_opened_as_its_account_starts_has_every_server() {
    let account = Account::on(Linux::new(100, &[])).await;
    // This computer takes them from there too, as no sandbox can change it.
    let sharing = account.fixture.sharing;
    account
        .fixture
        .store
        .call(move |store| {
            let folder = store.list_folders()?.remove(0).folder.id;
            store.set_folder_read_only(folder, sharing, true)
        })
        .await
        .unwrap();
    let repo = &account.fixture.repo;
    std::fs::write(
        repo.join(".mcp.json"),
        json!({"mcpServers": {"shared-tools": {"command": "/bin/cat"}}}).to_string(),
    )
    .unwrap();
    let path = cm_instance::guest_path(repo).unwrap();
    *account.linux.own.lock().unwrap() = vec![
        own("shared-tools", McpVmScope::Project, Some(&path)),
        // Set up in Linux by the person: it keeps its name.
        own("remote", McpVmScope::User, None),
    ];
    for is_crews in [true, false] {
        let hub = async {
            tokio::time::sleep(seconds(3)).await;
            if is_crews {
                account.start_hub().await;
            }
        };
        let ((servers, _), ()) = tokio::join!(account.open(is_crews), hub);
        let mut expected = all(is_crews);
        expected.retain(|name| name != "remote");
        expected.push("shared-tools".to_owned());
        expected.sort();
        assert_eq!(servers, Ok(expected));
    }
}

/// Linux's own registration is read by `claude` too.
#[tokio::test(start_paused = true)]
async fn one_turned_off_just_before_a_session_opens_is_gone_from_linux_when_it_does() {
    let takes = [("registration", seconds(1)), ("scan", seconds(10))];
    let account = Account::on(Linux::new(100, &takes)).await;
    account.start_hub().await;
    tokio::time::sleep(seconds(2)).await;
    // Someone looks at the MCP list, so every round scans; the first is over by now.
    account.fixture.host.list().await.unwrap();
    tokio::time::sleep(seconds(13)).await;
    assert!(account.linux.has_registered("remote"));
    account.turn_off("user:remote").await;
    let (servers, took) = account.open(false).await;
    let mut expected = all(false);
    expected.retain(|name| name != "remote");
    assert_eq!(servers, Ok(expected.clone()));
    assert!(!account.linux.has_registered("remote"));
    assert_eq!(took, 1, "it waits for the registration, and for no scan");
    assert_eq!(
        account.open(false).await,
        (Ok(expected), 0),
        "no change since"
    );
}

#[tokio::test(start_paused = true)]
async fn one_still_registered_after_it_was_turned_off_is_refused_by_its_name() {
    let account = Account::on(Linux::new(100, &[])).await;
    account.start_hub().await;
    tokio::time::sleep(seconds(1)).await;
    account.linux.now_takes("registration", NEVER);
    account.turn_off("user:remote").await;
    let (servers, took) = account.prepare(false).await;
    let servers = servers.unwrap();
    assert!(account.linux.has_registered("remote"));
    assert_eq!((names(&servers), took), (all(false), 5));
    let bridge = cm_instance::MCP_BRIDGE;
    assert_eq!(
        servers["remote"],
        json!({"type": "stdio", "command": bridge, "args": ["connect", "user:remote"]})
    );
    let (host, sharing) = (&account.fixture.host, account.fixture.sharing);
    let app = account.fixture.repo.join("app");
    let target = host.target(sharing, "user:remote", app.to_str()).await;
    assert!(target.is_err_and(|refusal| refusal.contains("turned off")));

    // One of Linux's own keeps its name.
    *account.linux.own.lock().unwrap() = vec![own("remote", McpVmScope::User, None)];
    let (servers, _) = account.prepare(false).await;
    assert!(!servers.unwrap().contains_key("remote"));
}

#[tokio::test(start_paused = true)]
async fn without_a_hub_no_session_takes_its_tools_for_ready() {
    let account = Account::on(Linux::new(100, &[])).await;
    assert_eq!(account.open(false).await, (Err(NoTools), 30));
    let hub = async {
        tokio::time::sleep(seconds(50)).await;
        account.start_hub().await;
    };
    let ((servers, took), ()) = tokio::join!(account.open(true), hub);
    assert_eq!(servers, Ok(all(true)));
    assert!((50..=51).contains(&took), "after {took} s");
}

#[test]
fn a_terminal_says_in_every_language_that_its_session_has_none() {
    for language in Language::ALL {
        let SessionOutput::Stdout(shown) = no_tools(*language, true) else {
            panic!("on the terminal");
        };
        let shown = std::str::from_utf8(&shown).unwrap();
        assert!(shown.contains("Claude Manager") && shown.ends_with("\r\n"));
        // A program that reads what `claude -p` prints is told apart from it.
        assert!(matches!(
            no_tools(*language, false),
            SessionOutput::Stderr(_)
        ));
    }
}
