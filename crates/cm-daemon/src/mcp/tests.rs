//! The bridge's decisions and its daemon side end to end, with a scratch home folder, an
//! in-memory database, and a fake Linux that only plays the hub and its programs.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_model::{
    Environment as AccountEnvironment, Folder, FolderId, FolderIdentity, InstanceName, Locale,
    Resources, Timezone,
};
use cm_platform::MemoryStore;
use cm_store::{NewInstanceRecord, Store};
use futures::future::BoxFuture;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::login_env::Environment;
use super::pipe::testing::{self, Program};
use super::*;

pub(super) struct Fixture {
    _dir: tempfile::TempDir,
    pub(super) home: PathBuf,
    pub(super) repo: PathBuf,
    other: PathBuf,
    pub(super) host: Arc<McpHost>,
    pub(super) store: StoreHandle,
    pub(super) sharing: InstanceId,
    pub(super) lonely: InstanceId,
    web_port: u16,
}

pub(super) async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let repo = home.join("repo");
    let other = home.join("other");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("app")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web_port = web.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = web.accept().await {
            tokio::spawn(async move {
                let (mut reader, mut writer) = stream.split();
                let _ = tokio::io::copy(&mut reader, &mut writer).await;
            });
        }
    });
    let claude = json!({
        "mcpServers": {
            "echo": {"command": "cat"},
            "web": {"type": "http", "url": format!("http://127.0.0.1:{web_port}/mcp")},
            "remote": {"type": "http", "url": "https://mcp.example.com/mcp",
                "headers": {"Authorization": "Bearer ${TOKEN}"}},
        },
        "projects": {
            repo.to_str().unwrap(): {"mcpServers": {"local-only": {"command": "/bin/cat"}}},
        },
    });
    std::fs::write(home.join(".claude.json"), claude.to_string()).unwrap();

    let mut store = Store::open_in_memory().unwrap();
    let sharing = new_account(&mut store, "Work");
    let lonely = new_account(&mut store, "Spare");
    let folder = Folder {
        id: FolderId::generate(),
        path: repo.to_str().unwrap().to_owned(),
        identity: FolderIdentity {
            file_id: 1,
            birth_ns: 1,
        },
        created_at: Timestamp::UNIX_EPOCH,
    };
    store.create_folder(&folder, &[sharing], &[]).unwrap();
    let store = StoreHandle::new(store);
    let environment = Environment::from_pairs([
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("TOKEN".to_owned(), "secret-token".to_owned()),
    ]);
    let host = McpHost::with_environment(
        home.clone(),
        store.clone(),
        Arc::new(MemoryStore::new()),
        ChildRegistry::new(dir.path().join("pids")),
        environment,
    );
    std::fs::create_dir_all(dir.path().join("pids")).unwrap();
    Fixture {
        _dir: dir,
        home,
        repo,
        other,
        host,
        store,
        sharing,
        lonely,
        web_port,
    }
}

fn new_account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: AccountEnvironment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

/// One more account, sharing no folder.
pub(super) async fn another_account(fixture: &Fixture, name: &'static str) -> InstanceId {
    fixture
        .store
        .call(move |store| Ok(new_account(store, name)))
        .await
        .unwrap()
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[tokio::test]
async fn every_request_from_linux_is_checked() {
    let fixture = fixture().await;
    let app = fixture.repo.join("app");
    let local = format!("local:{}:local-only", fixture.repo.display());
    let target = |instance, server: &str, cwd: Option<&str>| {
        let host = Arc::clone(&fixture.host);
        let (server, cwd) = (server.to_owned(), cwd.map(str::to_owned));
        async move { host.target(instance, &server, cwd.as_deref()).await }
    };

    let Ok(Target::Run(launch)) = target(fixture.sharing, "user:echo", Some(text(&app))).await
    else {
        panic!("expected a program");
    };
    let cat = if cfg!(target_os = "linux") {
        "/usr/bin/cat"
    } else {
        "/bin/cat"
    };
    assert_eq!(launch.program, Path::new(cat));
    assert_eq!(launch.cwd, fixture.home);
    assert!(
        launch
            .env
            .contains(&("TOKEN".to_owned(), "secret-token".to_owned()))
    );
    // Local scope follows the repository's top folder, and runs there.
    let Ok(Target::Run(launch)) = target(fixture.sharing, &local, Some(text(&app))).await else {
        panic!("expected a program");
    };
    assert_eq!(launch.cwd, fixture.repo);
    let Ok(Target::Connect { host, port }) = target(fixture.sharing, "user:web", None).await else {
        panic!("expected a forwarded connection");
    };
    assert_eq!((host.as_str(), port), ("127.0.0.1", fixture.web_port));

    let refused = [
        (
            fixture.sharing,
            "user:nope",
            Some(text(&app)),
            "no MCP server",
        ),
        (
            fixture.sharing,
            &local,
            Some(text(&fixture.other)),
            "not shared",
        ),
        (
            fixture.sharing,
            "user:echo",
            Some("/Users/x/../etc"),
            "not valid",
        ),
        (fixture.sharing, "user:echo", Some("relative"), "not valid"),
        (fixture.sharing, "user:echo", None, "not offered"),
        (fixture.sharing, "user:remote", None, "not offered"),
        (fixture.sharing, "user:web", Some(text(&app)), "not offered"),
    ];
    for (instance, server, cwd, expected) in refused {
        let error = target(instance, server, cwd).await.unwrap_err();
        assert!(error.contains(expected), "{server} {cwd:?}: {error}");
    }
    for cwd in ["/home/zoe", "/", text(&fixture.repo)] {
        assert!(matches!(
            target(fixture.lonely, "user:echo", Some(cwd)).await,
            Ok(Target::Run(_))
        ));
    }
    for cwd in [
        "/home/zoe/../root",
        "/home//zoe",
        "/home/zoe/",
        "/home/./zoe",
        "/home/zoe\n",
    ] {
        assert!(
            target(fixture.lonely, "user:echo", Some(cwd))
                .await
                .unwrap_err()
                .contains("not valid")
        );
    }
    assert!(
        target(fixture.lonely, &local, Some(text(&fixture.repo)))
            .await
            .unwrap_err()
            .contains("not shared")
    );

    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, false)
        .await
        .unwrap();
    let error = target(fixture.sharing, "user:echo", Some(text(&app)))
        .await
        .unwrap_err();
    assert!(error.contains("turned off"), "{error}");
    let _ = &fixture.store;
}

#[test]
fn a_server_starts_in_its_folder_named_without_the_verbatim_prefix() {
    let home = Path::new(r"C:\Users\me");
    let folder = PathBuf::from(r"\\?\D:\work");
    for scope in [Scope::Local(folder.clone()), Scope::Project(folder.clone())] {
        assert_eq!(
            working_folder(&scope, home, |path| path == folder),
            Path::new(r"D:\work")
        );
        assert_eq!(working_folder(&scope, home, |_| false), home);
    }
    for kept in [r"D:\work", r"\\?\UNC\server\share\work", "/Users/me/work"] {
        let scope = Scope::Project(kept.into());
        assert_eq!(working_folder(&scope, home, |_| true), Path::new(kept));
    }
    assert_eq!(working_folder(&Scope::User, home, |_| true), home);
}

/// Plays the account's Linux: hands each program the bridge starts to the test.
pub(super) struct FakeLinux(pub(super) mpsc::UnboundedSender<(Vec<String>, Program)>);

fn empty_native_inventory() -> GuestPipe {
    let (pipe, mut program) = testing::pipe();
    tokio::spawn(async move {
        while let Some(ToGuest::Data(_)) = program.reads.recv().await {}
        let _ = program
            .writes
            .send(Bytes::from_static(
                b"{\"version\":1,\"ok\":true,\"servers\":[],\"complete\":true}\n",
            ))
            .await;
    });
    pipe
}

/// A Linux whose registration files cannot be looked at: `cm-mcp-files` says nothing.
fn silent_files_check() -> GuestPipe {
    let (pipe, mut program) = testing::pipe();
    tokio::spawn(async move { while let Some(ToGuest::Data(_)) = program.reads.recv().await {} });
    pipe
}

impl Launcher for FakeLinux {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        if argv == [cm_instance::MCP_ACCOUNT] {
            return Box::pin(async move { Ok(empty_native_inventory()) });
        }
        if argv == [cm_instance::MCP_FILES] {
            return Box::pin(async move { Ok(silent_files_check()) });
        }
        let (pipe, program) = testing::pipe();
        if argv == [cm_instance::MCP_REGISTRATION] {
            tokio::spawn(async move {
                let mut program = program;
                while let Some(ToGuest::Data(_)) = program.reads.recv().await {}
                let _ = program
                    .writes
                    .send(Bytes::from_static(b"{\"registered\":0,\"conflicts\":0}\n"))
                    .await;
            });
            return Box::pin(async move { Ok(pipe) });
        }
        let sent = self.0.send((argv, program));
        Box::pin(async move {
            sent.map_err(|_| "Linux is gone".to_owned())?;
            Ok(pipe)
        })
    }

    /// Runs the program on this computer, from `/`, standing in for Linux.
    fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        Box::pin(async move { super::host_linux::host_process(&argv) })
    }
}

pub(super) async fn line(program: &mut Program) -> Value {
    let Some(ToGuest::Data(bytes)) = program.reads.recv().await else {
        panic!("expected a line for the hub");
    };
    serde_json::from_slice(&bytes).unwrap()
}

pub(super) async fn say(program: &Program, message: Value) {
    let line = format!("{message}\n");
    program.writes.send(Bytes::from(line)).await.unwrap();
}

pub(super) const NONCE: &str = "00112233445566778899aabbccddeeff";

#[tokio::test]
async fn the_hub_gets_ports_connections_and_refusals() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        launcher,
        connections.clone(),
    ));

    say(&hub, json!({"ready": 1})).await;
    assert_eq!(
        line(&mut hub).await,
        json!({"listen": [{"server": "user:web", "port": fixture.web_port}]})
    );
    say(&hub, json!({"listening": {"user:web": 41000}})).await;

    // A program on this computer: `cat` echoes what Claude Code sends.
    let cwd = text(&fixture.repo).to_owned();
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": "user:echo", "cwd": cwd}),
    )
    .await;
    let (argv, mut attach) = started.recv().await.unwrap();
    assert_eq!(argv, [MCP_BRIDGE, "attach", "1", NONCE]);
    attach
        .writes
        .send(Bytes::from_static(b"{\"jsonrpc\":\"2.0\"}\n"))
        .await
        .unwrap();
    let Some(ToGuest::Data(echoed)) = attach.reads.recv().await else {
        panic!("expected the echo");
    };
    assert_eq!(&echoed[..], b"{\"jsonrpc\":\"2.0\"}\n");
    drop(attach.writes);
    assert!(matches!(attach.reads.recv().await, Some(ToGuest::Eof)));

    // A forwarded port: bytes reach the TCP server on this computer and come back.
    say(
        &hub,
        json!({"open": 2, "nonce": NONCE, "server": "user:web", "cwd": null}),
    )
    .await;
    let (_, forwarded) = started.recv().await.unwrap();
    forwarded
        .writes
        .send(Bytes::from_static(b"GET /mcp HTTP/1.1\r\n\r\n"))
        .await
        .unwrap();
    let mut forwarded = forwarded;
    let Some(ToGuest::Data(back)) = forwarded.reads.recv().await else {
        panic!("expected the TCP echo");
    };
    assert_eq!(&back[..], b"GET /mcp HTTP/1.1\r\n\r\n");

    say(
        &hub,
        json!({"open": 3, "nonce": NONCE, "server": "user:nope", "cwd": cwd}),
    )
    .await;
    let refusal = line(&mut hub).await;
    assert_eq!(refusal["reject"], 3);
    assert!(
        refusal["reason"]
            .as_str()
            .unwrap()
            .contains("no MCP server")
    );

    // Anything malformed is ignored; the hub ending ends the service.
    say(&hub, json!({"open": "x"})).await;
    drop(hub.writes);
    assert_eq!(serving.await.unwrap(), Ended::Exited);
    connections.cancel();
}

#[tokio::test]
async fn a_restarted_hub_must_be_ready_before_it_gets_requests() {
    for abort in [false, true] {
        let fixture = fixture().await;
        let bridge = AccountBridge::new(fixture.sharing);
        let (programs, _started) = mpsc::unbounded_channel();
        let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
        let (pipe, mut hub) = testing::pipe();
        let cancel = CancellationToken::new();
        let serving = tokio::spawn(serve(
            pipe,
            Arc::clone(&bridge),
            Arc::clone(&fixture.host),
            Arc::clone(&launcher),
            cancel.clone(),
        ));
        say(&hub, json!({"ready": 1})).await;
        let _ = line(&mut hub).await;
        say(&hub, json!({"listening": {"user:web": 41000}})).await;
        if abort {
            serving.abort();
            assert!(serving.await.unwrap_err().is_cancelled());
        } else {
            cancel.cancel();
            assert_eq!(serving.await.unwrap(), Ended::Exited);
        }

        let waiting = Arc::clone(&bridge);
        let listening = tokio::spawn(async move { waiting.listen(Vec::new()).await });
        let (pipe, mut restarted) = testing::pipe();
        let cancel = CancellationToken::new();
        let serving = tokio::spawn(serve(
            pipe,
            Arc::clone(&bridge),
            Arc::clone(&fixture.host),
            launcher,
            cancel.clone(),
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(50), restarted.reads.recv(),)
                .await
                .is_err()
        );
        assert!(!listening.is_finished());
        say(&restarted, json!({"ready": 1})).await;
        loop {
            let request = line(&mut restarted).await;
            let requested = request["listen"].as_array().unwrap();
            say(&restarted, json!({"listening": {}})).await;
            if requested.is_empty() {
                break;
            }
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(1), listening)
                .await
                .unwrap()
                .unwrap()
                .is_empty()
        );
        cancel.cancel();
        assert_eq!(serving.await.unwrap(), Ended::Exited);
    }
}

#[tokio::test]
async fn sessions_get_a_config_with_what_linux_can_reach() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher = Arc::new(FakeLinux(programs));
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        Arc::clone(&launcher) as Arc<dyn Launcher>,
        CancellationToken::new(),
    ));
    say(&hub, json!({"ready": 1})).await;
    let fake_hub = tokio::spawn(async move {
        // Answers every listen request with port 41000, as a hub does.
        while let Some(ToGuest::Data(bytes)) = hub.reads.recv().await {
            let message: Value = serde_json::from_slice(&bytes).unwrap();
            if let Some(listen) = message["listen"].as_array() {
                let ports: serde_json::Map<String, Value> = listen
                    .iter()
                    .map(|item| (item["server"].as_str().unwrap().to_owned(), json!(41000)))
                    .collect();
                say(&hub, json!({"listening": ports})).await;
            }
        }
    });
    let writer = tokio::spawn(async move {
        let (argv, mut program) = started.recv().await.unwrap();
        let mut written = Vec::new();
        while let Some(ToGuest::Data(bytes)) = program.reads.recv().await {
            written.extend_from_slice(&bytes);
        }
        program
            .writes
            .send(Bytes::from_static(
                b"/home/zoe/.cache/cm-mcp/configs/session-1.json\n",
            ))
            .await
            .unwrap();
        (argv, written)
    });

    let app = fixture.repo.join("app");
    let path = fixture
        .host
        .session_config(
            &bridge,
            launcher.as_ref(),
            &app,
            "session-1",
            crate::mcp::SessionTools::default(),
        )
        .await;
    assert_eq!(
        path.as_ref().map(|session| session.path.as_str()),
        Some("/home/zoe/.cache/cm-mcp/configs/session-1.json")
    );
    assert!(path.is_some_and(|session| session.allowed.is_empty()));
    let (argv, written) = writer.await.unwrap();
    assert_eq!(argv, [MCP_BRIDGE, "write-config", "session-1"]);
    let config: Value = serde_json::from_slice(&written).unwrap();
    let local = format!("local:{}:local-only", fixture.repo.display());
    assert_eq!(
        config,
        json!({"mcpServers": {
            "echo": {"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "user:echo"]},
            "local-only": {"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", local]},
            "web": {"type": "http", "url": "http://127.0.0.1:41000/mcp"},
            "remote": {"type": "http", "url": "https://mcp.example.com/mcp",
                "headers": {"Authorization": "Bearer secret-token"}},
        }})
    );
    serving.abort();
    fake_hub.abort();
}

#[tokio::test]
async fn servers_added_here_keep_their_values_in_the_keychain() {
    let fixture = fixture().await;
    let added = fixture
        .host
        .add(NewMcpServer {
            name: "unity".into(),
            transport: cm_proto::NewMcpTransport::Stdio {
                command: "/bin/cat".into(),
                args: Vec::new(),
                env: [("UNITY_KEY".to_owned(), "k3y".to_owned())].into(),
            },
        })
        .await
        .unwrap();
    assert_eq!(added.id, "manual:unity");
    assert_eq!(added.source, cm_proto::McpSource::Manual);
    let error = fixture
        .host
        .add(NewMcpServer {
            name: "echo".into(),
            transport: cm_proto::NewMcpTransport::Http {
                url: "http://localhost:1/".into(),
                headers: Default::default(),
            },
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::InvalidRequest);

    let cwd = text(&fixture.repo).to_owned();
    let Ok(Target::Run(launch)) = fixture
        .host
        .target(fixture.sharing, "manual:unity", Some(&cwd))
        .await
    else {
        panic!("expected a program");
    };
    assert!(
        launch
            .env
            .contains(&("UNITY_KEY".to_owned(), "k3y".to_owned()))
    );
    let listed = fixture.host.list().await.unwrap();
    assert!(!serde_json::to_string(&listed).unwrap().contains("k3y"));
    let stored_id = fixture
        .store
        .call(|store| {
            Ok(store
                .list_mcp_servers()?
                .into_iter()
                .find(|record| record.name == "unity")
                .unwrap()
                .id)
        })
        .await
        .unwrap();
    assert!(
        fixture
            .host
            .secrets
            .mcp_secrets(&stored_id)
            .unwrap()
            .is_some()
    );

    let error = fixture.host.remove("user:echo").await.unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::InvalidRequest);
    fixture.host.remove("manual:unity").await.unwrap();
    let error = fixture.host.remove("manual:unity").await.unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::NotFound);
    assert!(
        fixture
            .host
            .secrets
            .mcp_secrets(&stored_id)
            .unwrap()
            .is_none()
    );
}

struct PausedSecrets {
    values: MemoryStore,
    written: tokio::sync::Notify,
    resume: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    panic_after_write: bool,
}

impl SecretStore for PausedSecrets {
    fn proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
    ) -> Result<Option<cm_model::ProxyCredentials>, cm_platform::SecretError> {
        self.values.proxy_credentials(proxy)
    }

    fn set_proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
        credentials: &cm_model::ProxyCredentials,
    ) -> Result<(), cm_platform::SecretError> {
        self.values.set_proxy_credentials(proxy, credentials)
    }

    fn delete_proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
    ) -> Result<(), cm_platform::SecretError> {
        self.values.delete_proxy_credentials(proxy)
    }

    fn check_access(&self) -> Result<(), cm_platform::SecretError> {
        self.values.check_access()
    }

    fn mcp_secrets(
        &self,
        server: &str,
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, cm_platform::SecretError> {
        self.values.mcp_secrets(server)
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), cm_platform::SecretError> {
        self.values.set_mcp_secrets(server, value)?;
        self.written.notify_one();
        let _ = self.resume.lock().unwrap().recv();
        assert!(!self.panic_after_write, "simulated keychain worker failure");
        Ok(())
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), cm_platform::SecretError> {
        self.values.delete_mcp_secrets(server)
    }

    fn session_secret(
        &self,
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, cm_platform::SecretError> {
        self.values.session_secret()
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), cm_platform::SecretError> {
        self.values.set_session_secret(value)
    }

    fn delete_session_secret(&self) -> Result<(), cm_platform::SecretError> {
        self.values.delete_session_secret()
    }
}

fn paused_keychain(
    fixture: &Fixture,
    panic_after_write: bool,
) -> (
    Arc<McpHost>,
    Arc<PausedSecrets>,
    std::sync::mpsc::Sender<()>,
) {
    let (resume, receiver) = std::sync::mpsc::channel();
    let secrets = Arc::new(PausedSecrets {
        values: MemoryStore::new(),
        written: tokio::sync::Notify::new(),
        resume: std::sync::Mutex::new(receiver),
        panic_after_write,
    });
    let host = McpHost::with_environment(
        fixture.home.clone(),
        fixture.store.clone(),
        secrets.clone(),
        ChildRegistry::new(fixture._dir.path().join("pids")),
        Environment::from_pairs([("PATH".into(), "/usr/bin:/bin".into())]),
    );
    (host, secrets, resume)
}

fn manual_with_secret(name: &str) -> NewMcpServer {
    NewMcpServer {
        name: name.into(),
        transport: cm_proto::NewMcpTransport::Stdio {
            command: "/bin/cat".into(),
            args: Vec::new(),
            env: [("FIXTURE_KEY".to_owned(), "fixture-value".to_owned())].into(),
        },
    }
}

#[tokio::test]
async fn removing_a_server_waits_for_its_keychain_write_to_finish() {
    let fixture = fixture().await;
    let (host, secrets, resume) = paused_keychain(&fixture, false);
    let adding = {
        let host = Arc::clone(&host);
        tokio::spawn(async move { host.add(manual_with_secret("race")).await })
    };
    tokio::time::timeout(Duration::from_secs(5), secrets.written.notified())
        .await
        .unwrap();
    let records = fixture
        .store
        .call(|store| store.list_mcp_servers())
        .await
        .unwrap();
    assert_eq!(records.len(), 1);
    let id = records[0].id.clone();
    assert!(secrets.mcp_secrets(&id).unwrap().is_some());
    let removing = host.remove("manual:race");
    tokio::pin!(removing);
    assert!(futures::poll!(&mut removing).is_pending());
    assert!(
        host.mutation.try_lock().is_err(),
        "the keychain write owns the mutation lock"
    );
    resume.send(()).unwrap();
    adding.await.unwrap().unwrap();
    removing.await.unwrap();
    assert!(
        fixture
            .store
            .call(|store| store.list_mcp_servers())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(secrets.mcp_secrets(&id).unwrap().is_none());
}

#[tokio::test]
async fn a_keychain_worker_panic_rolls_back_both_the_record_and_partial_secret() {
    let fixture = fixture().await;
    let (host, secrets, resume) = paused_keychain(&fixture, true);
    let adding = {
        let host = Arc::clone(&host);
        tokio::spawn(async move { host.add(manual_with_secret("rollback")).await })
    };
    tokio::time::timeout(Duration::from_secs(5), secrets.written.notified())
        .await
        .unwrap();
    let id = fixture
        .store
        .call(|store| Ok(store.list_mcp_servers()?[0].id.clone()))
        .await
        .unwrap();
    resume.send(()).unwrap();
    let error = adding.await.unwrap().unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::Internal);
    assert!(
        fixture
            .store
            .call(|store| store.list_mcp_servers())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(secrets.mcp_secrets(&id).unwrap().is_none());
    let mut retry = manual_with_secret("rollback");
    if let cm_proto::NewMcpTransport::Stdio { env, .. } = &mut retry.transport {
        env.clear();
    }
    assert!(host.add(retry).await.is_ok());
}

#[tokio::test]
async fn persistent_registration_keeps_global_and_project_scopes_separate_per_account() {
    let fixture = fixture().await;
    fixture
        .store
        .call(|store| {
            let record = store.list_folders()?.remove(0);
            store.set_folder_read_only(record.folder.id, record.instances[0], true)
        })
        .await
        .unwrap();
    std::fs::write(
        fixture.repo.join(".mcp.json"),
        json!({"mcpServers": {
            "project-only": {"command": "/bin/cat"},
            "local-only": {"command": "/usr/bin/env"},
        }})
        .to_string(),
    )
    .unwrap();
    fixture
        .host
        .add(manual_with_secret("manual-global"))
        .await
        .unwrap();
    let loaded = fixture.host.load(true).await.unwrap();
    let ports = std::collections::BTreeMap::from([("user:web".to_owned(), 41000)]);
    let snapshot = |instance| -> Value {
        let shared = shared_folders(&loaded.folders, instance);
        serde_json::from_str(&registration::snapshot(
            &loaded.catalog,
            instance,
            &shared,
            &ports,
        ))
        .unwrap()
    };
    let sharing = snapshot(fixture.sharing);
    let lonely = snapshot(fixture.lonely);
    assert_eq!(sharing["version"], 1);
    assert!(sharing["mcpServers"].get("manual-global").is_some());
    assert!(sharing["mcpServers"].get("local-only").is_none());
    assert!(sharing["mcpServers"].get("project-only").is_none());
    assert_eq!(
        sharing["mcpServers"]["web"]["url"],
        "http://127.0.0.1:41000/mcp"
    );
    assert_eq!(
        sharing["mcpServers"]["remote"]["headers"]["Authorization"],
        "Bearer secret-token"
    );
    let project = cm_instance::guest_path(&fixture.repo).unwrap();
    assert_eq!(
        sharing["projects"][&project]["mcpServers"]["local-only"]["args"][1],
        format!("local:{}:local-only", fixture.repo.display())
    );
    assert!(
        sharing["projects"][&project]["mcpServers"]
            .get("project-only")
            .is_some()
    );
    assert!(lonely["projects"].as_object().unwrap().is_empty());
    assert!(lonely["mcpServers"].get("echo").is_some());
    let host_stdio = serde_json::to_string(&sharing["mcpServers"]["manual-global"]).unwrap();
    assert!(!host_stdio.contains("fixture-value"));
    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, false)
        .await
        .unwrap();
    let loaded = fixture.host.load(true).await.unwrap();
    let sharing: Value = serde_json::from_str(&registration::snapshot(
        &loaded.catalog,
        fixture.sharing,
        &shared_folders(&loaded.folders, fixture.sharing),
        &ports,
    ))
    .unwrap();
    assert!(sharing["mcpServers"].get("echo").is_none());
}

struct RegistrationRequest {
    snapshot: Value,
    finish: tokio::sync::oneshot::Sender<()>,
}

struct RegistrationLinux(mpsc::UnboundedSender<RegistrationRequest>);

impl Launcher for RegistrationLinux {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        if argv == [cm_instance::MCP_ACCOUNT] {
            return Box::pin(async move { Ok(empty_native_inventory()) });
        }
        if argv == [cm_instance::MCP_FILES] {
            return Box::pin(async move { Ok(silent_files_check()) });
        }
        assert_eq!(argv, [cm_instance::MCP_REGISTRATION]);
        let (pipe, mut program) = testing::pipe();
        let registrations = self.0.clone();
        tokio::spawn(async move {
            let mut text = Vec::new();
            while let Some(ToGuest::Data(bytes)) = program.reads.recv().await {
                text.extend_from_slice(&bytes);
            }
            let snapshot = serde_json::from_slice(&text).unwrap();
            let (finish, finished) = tokio::sync::oneshot::channel();
            if registrations
                .send(RegistrationRequest { snapshot, finish })
                .is_err()
            {
                return;
            }
            if finished.await.is_ok() {
                let _ = program
                    .writes
                    .send(Bytes::from_static(b"{\"registered\":1,\"conflicts\":0}\n"))
                    .await;
            }
        });
        Box::pin(async move { Ok(pipe) })
    }
}

struct RegistrationHub {
    input: mpsc::Sender<Bytes>,
    closing: CancellationToken,
    serving: tokio::task::JoinHandle<Ended>,
    answering: tokio::task::JoinHandle<()>,
}

impl RegistrationHub {
    fn new(
        host: Arc<McpHost>,
        bridge: Arc<AccountBridge>,
        registrations: mpsc::UnboundedSender<RegistrationRequest>,
    ) -> Self {
        let (pipe, mut hub) = testing::pipe();
        let input = hub.writes.clone();
        let closing = CancellationToken::new();
        let serving = tokio::spawn(serve(
            pipe,
            bridge,
            host,
            Arc::new(RegistrationLinux(registrations)),
            closing.clone(),
        ));
        let answering = tokio::spawn(async move {
            while let Some(ToGuest::Data(bytes)) = hub.reads.recv().await {
                let message: Value = serde_json::from_slice(&bytes).unwrap();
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

async fn next_registration(
    registrations: &mut mpsc::UnboundedReceiver<RegistrationRequest>,
) -> RegistrationRequest {
    tokio::time::timeout(Duration::from_secs(5), registrations.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn ready_and_hub_restart_each_register_a_complete_snapshot() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let (registrations, mut received) = mpsc::unbounded_channel();
    for _ in 0..2 {
        let hub = RegistrationHub::new(
            Arc::clone(&fixture.host),
            Arc::clone(&bridge),
            registrations.clone(),
        );
        assert!(received.try_recv().is_err());
        hub.ready().await;
        let request = next_registration(&mut received).await;
        assert!(request.snapshot["mcpServers"].get("echo").is_some());
        request.finish.send(()).unwrap();
        hub.stop().await;
    }
}

#[tokio::test]
async fn a_revision_during_registration_is_followed_by_the_new_snapshot_before_unlocking() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let (registrations, mut received) = mpsc::unbounded_channel();
    let hub = RegistrationHub::new(
        Arc::clone(&fixture.host),
        Arc::clone(&bridge),
        registrations,
    );
    hub.ready().await;
    let older = next_registration(&mut received).await;
    assert!(older.snapshot["mcpServers"].get("echo").is_some());
    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, false)
        .await
        .unwrap();
    older.finish.send(()).unwrap();
    let newer = next_registration(&mut received).await;
    assert!(newer.snapshot["mcpServers"].get("echo").is_none());
    newer.finish.send(()).unwrap();
    hub.stop().await;
}

#[tokio::test]
async fn external_configuration_removal_periodically_sends_an_empty_snapshot() {
    let fixture = fixture().await;
    let (registrations, mut received) = mpsc::unbounded_channel();
    let hub = RegistrationHub::new(
        Arc::clone(&fixture.host),
        AccountBridge::new(fixture.sharing),
        registrations,
    );
    hub.ready().await;
    next_registration(&mut received)
        .await
        .finish
        .send(())
        .unwrap();
    std::fs::write(fixture.home.join(".claude.json"), "{}").unwrap();
    let removed = tokio::time::timeout(Duration::from_secs(25), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        removed.snapshot,
        json!({"version": 1, "mcpServers": {}, "projects": {}})
    );
    removed.finish.send(()).unwrap();
    hub.stop().await;
}

#[path = "bounded_preparation_tests.rs"]
mod bounded_preparation_tests;
#[path = "registration_tests.rs"]
mod registration_tests;
