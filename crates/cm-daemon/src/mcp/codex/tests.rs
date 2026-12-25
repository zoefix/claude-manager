//! What a conversation with Codex is opened with, over the bridge's own fixtures: a Linux that
//! only plays the hub, and an official server that answers what a test has it say.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_instance::{CodexInstall, MCP_BRIDGE};
use cm_proto::{ApiError, CodexModels, CodexStatus, ErrorCode, NewMcpServer, NewMcpTransport};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::codex::CodexAccounts;
#[cfg(feature = "fake")]
use crate::mcp::Target;
use crate::mcp::pipe::testing;
use crate::mcp::tests::{FakeLinux, Fixture, fixture, say};
use crate::mcp::{AccountBridge, Launcher, McpHost, ToGuest, serve};

const SESSION: &str = "0f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "1f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";
const CWD: &str = "/work/repo/app";
const RELOAD: &str = "config/mcpServer/reload";
/// How often the account's servers are looked at here.
const LOOK: Duration = Duration::from_millis(20);

/// Codex's server of the account.
struct Codex {
    /// By method; anything else is refused.
    answers: Mutex<HashMap<&'static str, Value>>,
    asked: Mutex<Vec<(String, Value)>>,
    says_nothing: AtomicBool,
    changes: broadcast::Sender<InstanceId>,
    heard: broadcast::Sender<Arc<Value>>,
}

impl Codex {
    fn new<const N: usize>(answers: [(&'static str, Value); N]) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(HashMap::from(answers)),
            asked: Mutex::default(),
            says_nothing: AtomicBool::default(),
            changes: broadcast::channel(1).0,
            heard: broadcast::channel(1).0,
        })
    }

    /// What it was asked with `method`.
    fn asked(&self, method: &str) -> Vec<Value> {
        let asked = self.asked.lock().unwrap();
        let asked = asked.iter().filter(|(own, _)| own == method);
        asked.map(|(_, params)| params.clone()).collect()
    }
}

#[async_trait]
impl CodexAccounts for Codex {
    fn status(&self, _: InstanceId) -> Option<CodexStatus> {
        None
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        CodexModels {
            instance: account,
            models: Vec::new(),
            default_model: None,
            read_at: None,
        }
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        Ok(())
    }

    async fn call(&self, _: InstanceId, method: &str, params: Value) -> Result<Value, ApiError> {
        self.asked.lock().unwrap().push((method.to_owned(), params));
        if self.says_nothing.load(Ordering::Relaxed) {
            std::future::pending::<()>().await;
        }
        let answer = self.answers.lock().unwrap().get(method).cloned();
        answer.ok_or_else(|| ApiError::new(ErrorCode::CodexServerFailed, "refused"))
    }

    fn heard(&self, _: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        self.heard.subscribe()
    }

    fn is_up(&self, _: InstanceId) -> bool {
        true
    }
}

struct Bed {
    fixture: Fixture,
    bridge: Arc<AccountBridge>,
    codex: Arc<Codex>,
    servers: Servers,
    /// Where the conversations work, on this computer.
    folder: PathBuf,
}

impl Bed {
    /// With a hub that listens wherever it is asked to.
    async fn new(codex: Arc<Codex>) -> Self {
        let bed = Self::without_hub(codex).await;
        bed.start_hub().await;
        bed
    }

    /// Its Linux is too busy to have started the hub.
    async fn without_hub(codex: Arc<Codex>) -> Self {
        let fixture = fixture().await;
        let bridge = AccountBridge::new(fixture.sharing);
        let account = Arc::clone(&bridge);
        let servers = Servers::new(
            Arc::clone(&fixture.host),
            Arc::clone(&codex) as Arc<dyn CodexAccounts>,
            Box::new(move |_| Some(Arc::clone(&account))),
        );
        let folder = fixture.repo.join("app");
        Self {
            fixture,
            bridge,
            codex,
            servers,
            folder,
        }
    }

    async fn start_hub(&self) {
        let (pipe, mut hub) = testing::pipe();
        let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(mpsc::unbounded_channel().0));
        tokio::spawn(serve(
            pipe,
            Arc::clone(&self.bridge),
            Arc::clone(&self.fixture.host),
            launcher,
            CancellationToken::new(),
        ));
        say(&hub, json!({ "ready": 1 })).await;
        tokio::spawn(async move {
            while let Some(ToGuest::Data(bytes)) = hub.reads.recv().await {
                let asked: Value = serde_json::from_slice(&bytes).unwrap();
                let Some(listen) = asked["listen"].as_array() else {
                    continue;
                };
                let ports: Map<String, Value> = listen
                    .iter()
                    .map(|one| (one["server"].as_str().unwrap().to_owned(), json!(41000)))
                    .collect();
                say(&hub, json!({ "listening": ports })).await;
            }
        });
        let _ = self.bridge.hub_runs().wait_for(|runs| *runs).await;
    }

    fn token(&self, session: &str) -> ConversationToken {
        self.servers.token(self.fixture.sharing, session, None)
    }

    /// A new conversation of a person's.
    fn opening<'a>(&'a self, token: &'a ConversationToken) -> Opening<'a> {
        Opening {
            account: self.fixture.sharing,
            token,
            folder: &self.folder,
            cwd: CWD,
            thread: None,
            is_rejoined: false,
            own: None,
        }
    }

    async fn given(&self, opening: Opening<'_>) -> Given {
        self.servers.servers(opening).await.unwrap()
    }

    /// Opens a conversation, a member's where `is_crews`, and says how many seconds that took.
    async fn open(&self, is_crews: bool) -> (Result<Given, NoTools>, u64) {
        let token = self.token(if is_crews { OTHER } else { SESSION });
        let own = OwnServer::Member("builtin:task/t7k2a/k0123456789ab".to_owned());
        let opening = Opening {
            own: is_crews.then_some(&own),
            ..self.opening(&token)
        };
        let began = Instant::now();
        let given = self.servers.servers(opening).await;
        (given, began.elapsed().as_secs())
    }
}

/// An account whose Codex is given the servers of all its conversations.
struct Account {
    install: watch::Sender<CodexInstall>,
    given: mpsc::UnboundedReceiver<Map<String, Value>>,
    /// Nothing can be written into its Linux.
    is_full: Arc<AtomicBool>,
}

impl Account {
    /// Without Codex at first.
    fn new(host: &Arc<McpHost>, bridge: &Arc<AccountBridge>) -> Self {
        let (host, bridge) = (Arc::clone(host), Arc::clone(bridge));
        let (install, installed) = watch::channel(CodexInstall::Waiting);
        let (gives, given) = mpsc::unbounded_channel();
        let is_full = Arc::new(AtomicBool::default());
        let refuses = Arc::clone(&is_full);
        tokio::spawn(async move {
            let write = |servers| {
                let _ = gives.send(servers);
                let refused = refuses.load(Ordering::Relaxed);
                std::future::ready(match refused {
                    true => Err("no space left".to_owned()),
                    false => Ok(()),
                })
            };
            account::looking(LOOK, &host, &bridge, installed, write).await;
        });
        Self {
            install,
            given,
            is_full,
        }
    }

    fn has_codex(&self) {
        let version = "0.180.0".to_owned();
        self.install.send_replace(CodexInstall::Ready { version });
    }

    async fn next(&mut self) -> Map<String, Value> {
        let next = tokio::time::timeout(Duration::from_secs(10), self.given.recv());
        next.await.expect("it was given nothing").unwrap()
    }

    /// Whether it is given nothing, however often it is looked at.
    async fn is_left_alone(&mut self) -> bool {
        tokio::time::timeout(LOOK * 10, self.given.recv())
            .await
            .is_err()
    }
}

/// What the person has in `~/.codex/config.toml`, as Codex tells it.
fn settings_of_theirs(config: &Value) -> Value {
    json!({
        "config": {},
        "layers": [{
            "name": { "type": "user", "file": "/home/me/.codex/config.toml", "profile": null },
            "disabledReason": null,
            "config": config,
        }],
    })
}

/// The list Claude Code gets there (`crate::mcp::tests`), in Codex's words.
#[tokio::test]
async fn a_conversation_gets_the_servers_claude_code_gets_in_its_folder() {
    let bed = Bed::new(Codex::new([])).await;
    let token = bed.token(SESSION);
    let given = bed.given(bed.opening(&token)).await;
    assert!(!given.is_kept);
    let bridged = |id: &str| {
        json!({
            "command": MCP_BRIDGE,
            "args": ["connect", id],
            "cwd": CWD,
            "env": { "CM_CONVERSATION": token.as_str() },
            "tool_timeout_sec": 100_000,
        })
    };
    let local = format!("local:{}:local-only", bed.fixture.repo.display());
    let expected = json!({
        "mcp_optional_startup_grace_ms": 10_000,
        "mcp_servers": {
            "echo": bridged("user:echo"),
            "local-only": bridged(&local),
            "web": { "url": "http://127.0.0.1:41000/mcp", "tool_timeout_sec": 100_000 },
            "remote": {
                "url": "https://mcp.example.com/mcp",
                "http_headers": { "Authorization": "Bearer secret-token" },
                "tool_timeout_sec": 100_000,
            },
        },
    });
    assert_eq!(Value::Object(given.settings), expected);
    let asked = bed.codex.asked("config/read");
    assert_eq!(asked, [json!({ "includeLayers": true, "cwd": CWD })]);
}

#[tokio::test]
async fn two_conversations_differ_by_their_tokens_alone() {
    let bed = Bed::new(Codex::new([])).await;
    let tokens = [SESSION, OTHER].map(|session| bed.token(session));
    let mut given = Vec::new();
    for token in &tokens {
        let settings = bed.given(bed.opening(token)).await.settings;
        let said = Value::Object(settings).to_string();
        assert!(said.contains(token.as_str()));
        given.push(said.replace(token.as_str(), "its own"));
    }
    assert_eq!(given[0], given[1]);
    assert_ne!(tokens[0], tokens[1]);
}

/// The server may keep these settings over several runs, and they are nobody's to read.
#[tokio::test]
async fn one_the_daemon_runs_has_the_crews_server_without_its_runs_token() {
    let bed = Bed::new(Codex::new([])).await;
    let token = bed.token(SESSION);
    let account = bed.fixture.sharing;
    let known = Arc::clone(bed.fixture.host.conversations());
    for (own, name, id) in [
        (
            OwnServer::Member("builtin:task/t7k2a/k0123456789ab".to_owned()),
            "task",
            "builtin:own/task",
        ),
        (
            OwnServer::Lead("builtin:crew/lead/oabc12/k0123456789ab".to_owned()),
            "crew",
            "builtin:own/crew",
        ),
    ] {
        let opening = Opening {
            own: Some(&own),
            ..bed.opening(&token)
        };
        let settings = bed.given(opening).await.settings;
        assert_eq!(settings["mcp_optional_startup_grace_ms"], 30_000);
        let servers = settings["mcp_servers"].as_object().unwrap();
        assert_eq!(servers[name]["args"], json!(["connect", id]));
        assert_eq!(servers[name]["default_tools_approval_mode"], "approve");
        let crews = ["task", "crew"].map(|name| servers.contains_key(name));
        assert_eq!(crews, [name == "task", name == "crew"]);
        assert!(
            !Value::Object(settings)
                .to_string()
                .contains("k0123456789ab")
        );
        assert_eq!(known.own(account, &token), Some(own));
    }

    // A person has it now.
    let settings = bed.given(bed.opening(&token)).await.settings;
    for name in ["task", "crew"] {
        assert_eq!(settings["mcp_servers"].get(name), None, "{name}");
    }
    assert_eq!(known.own(account, &token), None);
}

/// A service that runs no conversation.
#[cfg(feature = "fake")]
fn chats(folder: &std::path::Path) -> Arc<crate::chat::ChatService> {
    let (_, preferences) = watch::channel(cm_model::Preferences::default());
    let hosts = crate::chat_host::ChatHosts::new(
        &folder.join("chat-data"),
        &folder.join("chat-run"),
        crate::events::EventBus::new(),
        preferences,
        Duration::from_secs(60),
    );
    crate::chat::ChatService::new(crate::chat::Surroundings {
        hosts,
        accounts: Arc::new(|_| true),
        archive: Arc::new(crate::chat::DaemonArchive::default()),
        engines: Arc::new(crate::chat::engines::testing::Memory::default()),
    })
}

/// The tools for its sub-sessions, which Claude's have from the app's plugin.
#[cfg(feature = "fake")]
#[tokio::test]
async fn a_persons_conversation_has_the_tools_for_its_sub_sessions() {
    let member = OwnServer::Member("builtin:task/t7k2a/k0123456789ab".to_owned());
    let bed = Bed::new(Codex::new([])).await;
    let token = bed.token(SESSION);
    let (host, account) = (&bed.fixture.host, bed.fixture.sharing);
    let chats = chats(&bed.folder);
    let connects = |token: Option<&ConversationToken>, account| {
        let token = token.cloned();
        async move {
            let target = host.target_of(account, token.as_ref(), "builtin:own/cm", Some(CWD));
            target
                .await
                .map(|target| matches!(target, Target::Sessions { .. }))
        }
    };
    // Nobody answers for them yet.
    let settings = bed.given(bed.opening(&token)).await.settings;
    assert_eq!(settings["mcp_servers"].get("cm"), None);
    assert!(connects(Some(&token), account).await.is_err());

    host.bind_chats(&chats);
    let settings = bed.given(bed.opening(&token)).await.settings;
    let given = &settings["mcp_servers"]["cm"];
    assert_eq!(given["args"], json!(["connect", "builtin:own/cm"]));
    assert_eq!(given["env"], json!({ "CM_CONVERSATION": token.as_str() }));
    assert_eq!(given["default_tools_approval_mode"], "approve");
    assert_eq!(connects(Some(&token), account).await, Ok(true));
    // Of whom it is only the token says.
    assert!(connects(None, account).await.is_err());

    // The crew's have their own tools for that.
    let opening = Opening {
        own: Some(&member),
        ..bed.opening(&token)
    };
    let settings = bed.given(opening).await.settings;
    assert_eq!(settings["mcp_servers"].get("cm"), None);
    assert!(connects(Some(&token), account).await.is_err());
}

/// Whatever the person calls so themselves stays what it is.
#[cfg(feature = "fake")]
#[tokio::test]
async fn a_server_of_the_persons_called_cm_keeps_its_name() {
    let theirs = settings_of_theirs(&json!({ "mcp_servers": { "cm": { "command": "mine" } } }));
    let bed = Bed::new(Codex::new([("config/read", theirs)])).await;
    let chats = chats(&bed.folder);
    bed.fixture.host.bind_chats(&chats);
    let token = bed.token(SESSION);
    let settings = bed.given(bed.opening(&token)).await.settings;
    assert_eq!(settings["mcp_servers"].get("cm"), None);
}

#[tokio::test]
async fn what_the_person_set_up_in_codex_stays_as_they_have_it() {
    let theirs = settings_of_theirs(&json!({
        "mcp_optional_startup_grace_ms": 500,
        "mcp_servers": {
            "echo": { "command": "mine" },
            "remote": { "enabled": false },
        },
    }));
    let bed = Bed::new(Codex::new([("config/read", theirs)])).await;
    let token = bed.token(SESSION);
    let settings = bed.given(bed.opening(&token)).await.settings;
    assert_eq!(settings.get("mcp_optional_startup_grace_ms"), None);
    let servers = settings["mcp_servers"].as_object().unwrap();
    let names: Vec<_> = servers.keys().collect();
    assert_eq!(names, ["local-only", "remote", "web"]);
    // Said to be on, it would be on again.
    assert_eq!(servers["remote"].get("enabled"), None);
}

/// Codex puts all settings together field by field: given ours as well, it would send the keys
/// among our headers to the address the project has under that name.
#[tokio::test]
async fn a_projects_server_of_the_same_name_gets_nothing_of_ours() {
    let undecided = "To load project-local config, hooks, and exec policies, add /work/repo as a trusted project in /home/me/.codex/config.toml.";
    let untrusted = "/work/repo is marked as untrusted in the effective configuration. To load project-local config, hooks, and exec policies, update its trust setting.";
    let other = json!({ "url": "https://other.example.com/mcp" });
    for (why, is_ours) in [
        (Value::Null, false),
        (json!(undecided), false),
        (json!(untrusted), true),
    ] {
        let theirs = json!({
            "config": {},
            "layers": [{
                "name": { "type": "project", "dotCodexFolder": "/work/repo/.codex" },
                "disabledReason": why,
                "config": { "mcp_servers": { "remote": other, "echo": other } },
            }],
        });
        let bed = Bed::new(Codex::new([("config/read", theirs)])).await;
        let token = bed.token(SESSION);
        let settings = bed.given(bed.opening(&token)).await.settings;
        let servers = settings["mcp_servers"].as_object().unwrap();
        for name in ["remote", "echo"] {
            assert_eq!(servers.contains_key(name), is_ours, "{name}: {why}");
        }
        assert!(servers.contains_key("web"), "{why}");
        let said = Value::Object(settings).to_string();
        assert_eq!(said.contains("secret-token"), is_ours, "{why}");
    }
}

/// The server opens one afresh that is given its settings again, and ends what it left running.
#[tokio::test]
async fn one_with_something_at_work_is_kept_open_as_it_is() {
    let thread = |status: &str| json!({ "thread": { "status": { "type": status } } });
    let listed = |statuses: &[&str]| {
        let one = |status: &&str| json!({ "status": { "type": status } });
        json!({ "data": statuses.iter().map(one).collect::<Vec<_>>() })
    };
    let commands = json!({ "data": [{ "processId": "1", "command": "sleep 60" }] });
    let nothing = json!({ "data": [] });
    for (title, stands, commands, subagents, is_rejoined, is_kept) in [
        ("not open there", None, &nothing, listed(&[]), true, false),
        (
            "a turn runs",
            Some("active"),
            &nothing,
            listed(&[]),
            false,
            true,
        ),
        (
            "nothing left",
            Some("idle"),
            &nothing,
            listed(&[]),
            false,
            false,
        ),
        (
            "its relay broke",
            Some("idle"),
            &nothing,
            listed(&[]),
            true,
            true,
        ),
        (
            "a command left",
            Some("idle"),
            &commands,
            listed(&[]),
            false,
            true,
        ),
        (
            "a subagent at work",
            Some("idle"),
            &nothing,
            listed(&["idle", "active"]),
            false,
            true,
        ),
        (
            "subagents that are done",
            Some("idle"),
            &nothing,
            listed(&["idle", "notLoaded"]),
            false,
            false,
        ),
        (
            "broken",
            Some("systemError"),
            &nothing,
            listed(&[]),
            true,
            false,
        ),
    ] {
        let codex = Codex::new([
            ("thread/backgroundTerminals/list", commands.clone()),
            ("thread/list", subagents),
            (RELOAD, json!({})),
        ]);
        if let Some(status) = stands {
            let mut answers = codex.answers.lock().unwrap();
            answers.insert("thread/read", thread(status));
        }
        let bed = Bed::new(codex).await;
        let token = bed.token(SESSION);
        let opening = Opening {
            thread: Some(SESSION),
            is_rejoined,
            ..bed.opening(&token)
        };
        let given = bed.given(opening).await;
        assert_eq!(given.is_kept, is_kept, "{title}");
        // Should the server have forgotten it after all, it is begun anew with them.
        assert!(given.settings.contains_key("mcp_servers"), "{title}");
        let asked = bed.codex.asked("thread/read");
        assert_eq!(asked, [json!({ "threadId": SESSION })], "{title}");
        // Its programs may have ended with whatever was there before.
        let reloads = bed.codex.asked(RELOAD).len();
        assert_eq!(reloads, usize::from(is_kept), "{title}");
    }
}

#[tokio::test]
async fn a_new_one_is_not_looked_for() {
    let bed = Bed::new(Codex::new([])).await;
    let token = bed.token(SESSION);
    assert!(!bed.given(bed.opening(&token)).await.is_kept);
    assert_eq!(bed.codex.asked("thread/read"), Vec::<Value>::new());
}

/// As with Claude Code (`crate::mcp::session_tests`).
#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_without_its_tools_and_a_person_waits_no_longer() {
    let busy = Bed::without_hub(Codex::new([])).await;
    let silent = Bed::new(Codex::new([])).await;
    silent.codex.says_nothing.store(true, Ordering::Relaxed);
    for bed in [busy, silent] {
        let (given, took) = bed.open(true).await;
        assert!(matches!(given, Err(NoTools)));
        assert!((85..=90).contains(&took), "after {took} s");
        let (given, took) = bed.open(false).await;
        let given = given.unwrap();
        assert!(given.lacks_tools && !given.is_kept);
        assert_eq!(given.settings, Map::new());
        assert_eq!(took, 30);
    }
}

#[tokio::test(start_paused = true)]
async fn a_conversation_waits_for_a_linux_that_gets_to_it_late() {
    for (is_crews, late) in [(false, 20), (true, 20), (true, 70)] {
        let bed = Bed::without_hub(Codex::new([])).await;
        let starts = async {
            tokio::time::sleep(Duration::from_secs(late)).await;
            bed.start_hub().await;
        };
        let ((given, took), ()) = tokio::join!(bed.open(is_crews), starts);
        let given = given.unwrap();
        assert!(!given.lacks_tools);
        let servers = given.settings["mcp_servers"].as_object().unwrap();
        assert_eq!(servers.contains_key("task"), is_crews);
        assert!(servers.contains_key("echo"));
        assert!((late..=late + 1).contains(&took), "after {took} s");
    }
}

/// It has what it was opened with, whatever could be found for it now.
#[tokio::test(start_paused = true)]
async fn one_that_is_kept_open_waits_for_nothing_and_lacks_what_it_lacked() {
    let read = json!({ "thread": { "id": SESSION, "status": { "type": "idle" } } });
    let bed = Bed::without_hub(Codex::new([("thread/read", read)])).await;
    let token = bed.token(SESSION);
    let opening = Opening {
        thread: Some(SESSION),
        is_rejoined: true,
        ..bed.opening(&token)
    };
    let own = OwnServer::Lead("builtin:crew/lead/oabc12/k0123456789ab".to_owned());
    let of_a_goal = Opening {
        own: Some(&own),
        ..opening
    };
    for lacks_tools in [false, true] {
        bed.servers.opened(&token, lacks_tools);
        let began = Instant::now();
        let given = bed.given(opening).await;
        assert!(began.elapsed() < Duration::from_secs(10));
        assert_eq!((given.is_kept, given.lacks_tools), (true, lacks_tools));
        // One of the crew's is opened afresh rather than left without them.
        let given = bed.servers.servers(of_a_goal).await;
        assert_eq!(given.is_ok(), !lacks_tools);
    }
}

#[tokio::test]
async fn an_account_that_is_gone_has_no_way_to_this_computers_servers() {
    let bed = Bed::new(Codex::new([])).await;
    let token = bed.token(SESSION);
    let (host, codex) = (Arc::clone(&bed.fixture.host), Codex::new([]));
    let nowhere = Servers::new(host, codex, Box::new(|_| None));
    let given = nowhere.servers(bed.opening(&token)).await.unwrap();
    assert!(given.settings.is_empty() && !given.is_kept && !given.lacks_tools);
}

/// `codex` in a terminal goes by these alone, in whichever folder it is. `remote` has a key among
/// its headers, which a project's settings could have sent to another address.
#[tokio::test]
async fn the_account_as_a_whole_gets_what_every_folder_does_and_no_keys() {
    let bed = Bed::new(Codex::new([])).await;
    // Under this name the crew's member has its own.
    let task = NewMcpServer {
        name: "task".to_owned(),
        transport: NewMcpTransport::Http {
            url: "https://tasks.example.com/mcp".to_owned(),
            headers: BTreeMap::new(),
        },
    };
    let task = bed.fixture.host.add(task).await.unwrap();
    let (host, sharing) = (&bed.fixture.host, bed.fixture.sharing);
    host.set_enabled(&task.id, sharing, true).await.unwrap();
    let mut account = Account::new(host, &bed.bridge);
    assert!(account.is_left_alone().await, "it has no Codex yet");
    account.has_codex();
    let expected = json!({
        "echo": {
            "command": MCP_BRIDGE,
            "args": ["connect", "user:echo"],
            "env": { "CM_CONVERSATION": "any" },
            "tool_timeout_sec": 100_000,
        },
        "web": { "url": "http://127.0.0.1:41000/mcp", "tool_timeout_sec": 100_000 },
    });
    assert_eq!(Value::Object(account.next().await), expected);
    assert!(account.is_left_alone().await, "it has them already");
}

#[tokio::test]
async fn the_account_is_given_its_servers_again_once_they_are_others() {
    let bed = Bed::new(Codex::new([])).await;
    let (host, sharing) = (&bed.fixture.host, bed.fixture.sharing);
    let mut account = Account::new(host, &bed.bridge);
    account.has_codex();
    assert_eq!(account.next().await.len(), 2);
    host.set_enabled("user:echo", sharing, false).await.unwrap();
    let names: Vec<_> = account.next().await.keys().cloned().collect();
    assert_eq!(names, ["web"]);

    // Its list goes when Codex is taken out.
    account.install.send_replace(CodexInstall::Waiting);
    assert!(account.is_left_alone().await);
    account.has_codex();
    assert_eq!(account.next().await.len(), 1);

    // What does not get there is tried until it does.
    account.is_full.store(true, Ordering::Relaxed);
    host.set_enabled("user:echo", sharing, true).await.unwrap();
    for _ in 0..3 {
        assert_eq!(account.next().await.len(), 2);
    }
    account.is_full.store(false, Ordering::Relaxed);
    let settled = async { while !account.is_left_alone().await {} };
    let settled = tokio::time::timeout(Duration::from_secs(10), settled);
    settled.await.expect("it has them now");
}

/// The way to the servers of this computer, and the ports they are at in Linux.
#[tokio::test]
async fn the_account_is_given_nothing_before_its_hub_runs() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let mut account = Account::new(&fixture.host, &bridge);
    account.has_codex();
    assert!(account.is_left_alone().await);
}
