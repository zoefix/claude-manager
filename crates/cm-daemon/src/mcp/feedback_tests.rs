//! The `cm-feedback` server through an account's hub, as Claude Code inside Linux reaches it:
//! on for every account until turned off, the caller is the hub's account, screenshots are read
//! by the real reader program (run on this computer standing in for Linux) and refused when
//! they are links, pipes, too large or not pictures, the text is cleaned, and the limits hold.
//! The daemon's sending is played by a recorder; `tests/feedback_claude.rs` sends for real to
//! the fake account server.
#![cfg(unix)]

use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_model::Language;
use cm_model::redact::Known;
use cm_proto::{Event, FeedbackItem, FeedbackItemKind};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::feedback::ClaudeReports;
use crate::feedback::claude::{Context, Delivered, Outgoing, Pipeline};

const HIDDEN: &str = "corp-gw.example.test";

/// Records what would be sent; refuses like the daemon when the store turned the tool off.
struct Recorder {
    store: StoreHandle,
    sent: Mutex<Vec<Outgoing>>,
}

#[async_trait]
impl Pipeline for Recorder {
    async fn refusal(&self, instance: InstanceId) -> Option<String> {
        let disabled = self.store.call(|store| store.mcp_disabled()).await.ok()?;
        disabled
            .iter()
            .any(|row| row.server == builtin_feedback::ID && row.instance == instance)
            .then(|| "the user turned this tool off for this account in Claude Manager".into())
    }

    async fn context(&self, _instance: InstanceId) -> Result<Context, String> {
        Ok(Context {
            known: Known {
                own_email: None,
                homes: Vec::new(),
                hidden: vec![HIDDEN.into()],
            },
            language: Language::En,
            account: "Work".into(),
        })
    }

    async fn deliver(&self, outgoing: Outgoing) -> Result<Delivered, String> {
        let mut sent = self.sent.lock().unwrap();
        sent.push(outgoing);
        Ok(Delivered {
            reference: format!("TEST{:04}", sent.len()),
            items: vec![FeedbackItem {
                name: "system.json".into(),
                kind: FeedbackItemKind::System,
                size: 10,
                instance: None,
                date: None,
                process: None,
                truncated: false,
                redactions: 0,
            }],
        })
    }
}

async fn ask(attach: &mut Program, id: u64, method: &str, params: Value) -> Value {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    attach
        .writes
        .send(Bytes::from(format!("{request}\n")))
        .await
        .unwrap();
    let Some(ToGuest::Data(bytes)) = attach.reads.recv().await else {
        panic!("expected an answer");
    };
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["id"], id, "{answer}");
    answer
}

async fn submit(attach: &mut Program, id: u64, arguments: Value) -> (bool, Value) {
    let answer = ask(
        attach,
        id,
        "tools/call",
        json!({"name": "submit_feedback", "arguments": arguments}),
    )
    .await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    (
        answer["result"]["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

fn report(summary: &str, screenshots: &[&str]) -> Value {
    json!({
        "kind": "bug",
        "summary": summary,
        "details": format!("The proxy {HIDDEN} drops the browser tool."),
        "steps": "1. Open the browser tool\n2. Wait",
        "expected": "It keeps working",
        "screenshots": screenshots,
    })
}

fn png(path: &Path) {
    let picture = image::RgbaImage::from_pixel(32, 20, image::Rgba([10, 120, 200, 255]));
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(path, bytes).unwrap();
}

struct Running {
    hub: Program,
    started: mpsc::UnboundedReceiver<(Vec<String>, Program)>,
    _serving: tokio::task::JoinHandle<Ended>,
}

async fn hub(host: &Arc<McpHost>, instance: InstanceId) -> Running {
    let bridge = AccountBridge::new(instance);
    let (pipe, hub) = testing::pipe();
    let (programs, started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let serving = tokio::spawn(serve(
        pipe,
        bridge,
        Arc::clone(host),
        launcher,
        CancellationToken::new(),
    ));
    say(&hub, json!({"ready": 1})).await;
    Running {
        hub,
        started,
        _serving: serving,
    }
}

/// Asks the hub for connection `conn` to `cm-feedback`: the attached program, or the refusal.
async fn open(running: &mut Running, conn: u64, cwd: &str) -> Result<Program, String> {
    say(
        &running.hub,
        json!({"open": conn, "nonce": NONCE, "server": builtin_feedback::ID, "cwd": cwd}),
    )
    .await;
    loop {
        tokio::select! {
            opened = running.started.recv() => {
                let (argv, program) = opened.unwrap();
                assert_eq!(argv, [cm_instance::MCP_BRIDGE.to_owned(), "attach".into(), conn.to_string(), NONCE.into()]);
                return Ok(program);
            }
            message = line(&mut running.hub) => {
                if let Some(reason) = message["reason"].as_str() {
                    return Err(reason.to_owned());
                }
                say(&running.hub, json!({"listening": {}})).await;
            }
        }
    }
}

fn error_of(answer: &Value) -> &str {
    answer["error"].as_str().unwrap()
}

#[tokio::test]
async fn an_account_reports_through_its_hub_and_screenshots_are_read_safely() {
    let fixture = fixture().await;
    let ledger = tempfile::tempdir().unwrap();
    let events = EventBus::new();
    let mut announced = events.subscribe();
    let reports = ClaudeReports::new(ledger.path().join("claude"), events);
    let recorder = Arc::new(Recorder {
        store: fixture.store.clone(),
        sent: Mutex::default(),
    });
    reports.bind(Arc::clone(&recorder) as Arc<dyn Pipeline>);
    fixture.host.bind_feedback(Arc::clone(&reports));

    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    png(&folder.join("shot.png"));
    std::os::unix::fs::symlink(folder.join("shot.png"), folder.join("link.png")).unwrap();
    std::fs::create_dir(folder.join("folder.png")).unwrap();
    std::fs::write(folder.join("notes.png"), "not a picture").unwrap();
    let big = std::fs::File::create(folder.join("big.png")).unwrap();
    big.set_len(13 * 1024 * 1024).unwrap();
    nix::unistd::mkfifo(&folder.join("pipe.png"), nix::sys::stat::Mode::S_IRWXU).unwrap();

    let mut running = hub(&fixture.host, fixture.sharing).await;
    let cwd = folder.to_str().unwrap();
    let mut attach = open(&mut running, 1, cwd).await.unwrap();
    let initialized = ask(&mut attach, 1, "initialize", json!({})).await;
    assert_eq!(initialized["result"]["serverInfo"]["name"], "cm-feedback");
    let tools = ask(&mut attach, 2, "tools/list", json!({})).await;
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "submit_feedback");

    let refusals = [
        ("link.png", "not a regular file"),
        ("folder.png", "not a regular file"),
        ("pipe.png", "not a regular file"),
        ("missing.png", "does not exist"),
        ("big.png", "larger than the 12 MB"),
        ("notes.png", "not a PNG, JPEG, WebP or GIF picture"),
    ];
    for (index, (name, expected)) in refusals.into_iter().enumerate() {
        let (is_error, answer) = submit(
            &mut attach,
            10 + index as u64,
            report(&format!("Broken {index}"), &[name]),
        )
        .await;
        assert!(is_error, "{name}: {answer}");
        assert!(error_of(&answer).contains(expected), "{name}: {answer}");
    }
    let (is_error, answer) = submit(&mut attach, 20, json!({"kind": "bug"})).await;
    assert!(is_error);
    assert!(error_of(&answer).contains("summary"), "{answer}");
    assert!(
        recorder.sent.lock().unwrap().is_empty(),
        "nothing was sent for refusals"
    );

    // Refused screenshots were Claude's mistakes: they do not count against the hour.
    let (is_error, answer) = submit(
        &mut attach,
        21,
        report(&format!("Browser tool drops at {HIDDEN}"), &["shot.png"]),
    )
    .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["sent"], true);
    assert_eq!(answer["reference"], "TEST0001");
    assert_eq!(answer["attached"], json!({"files": 1, "screenshots": 1}));
    {
        let sent = recorder.sent.lock().unwrap();
        let outgoing = &sent[0];
        assert_eq!(outgoing.instance, fixture.sharing);
        assert!(outgoing.include_logs);
        assert!(!outgoing.title.contains(HIDDEN), "{}", outgoing.title);
        assert!(
            !outgoing.description.contains(HIDDEN),
            "{}",
            outgoing.description
        );
        assert!(
            outgoing
                .description
                .contains("Steps to reproduce:\n1. Open")
        );
        assert!(outgoing.description.contains("cm-feedback"));
        assert_eq!(outgoing.pictures.len(), 1);
        assert_eq!(
            (outgoing.pictures[0].width, outgoing.pictures[0].height),
            (32, 20)
        );
        assert!(outgoing.pictures[0].png.starts_with(b"\x89PNG"));
    }
    let Ok(Event::FeedbackClaudeSent(summary)) = announced.recv().await else {
        panic!("expected the report to be announced");
    };
    assert_eq!(summary.reference, "TEST0001");
    assert_eq!(summary.instance, fixture.sharing);
    assert_eq!(summary.account, "Work");
    let listed = reports.list().await.unwrap();
    assert_eq!(listed.len(), 1);
    let shown = reports
        .get(cm_proto::ClaudeFeedbackTarget {
            id: listed[0].id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(shown.images.len(), 1);
    assert!(
        shown.images[0]
            .preview
            .starts_with("data:image/jpeg;base64,")
    );

    // The same summary goes once a day, whatever its case and spacing.
    let (is_error, answer) = submit(
        &mut attach,
        22,
        report(
            &format!("browser tool  DROPS at {HIDDEN}"),
            &["/does/not/matter.png"],
        ),
    )
    .await;
    assert!(is_error);
    assert!(
        error_of(&answer).contains("already sent as TEST0001"),
        "{answer}"
    );
    for index in 0..2 {
        let (is_error, answer) = submit(
            &mut attach,
            30 + index,
            report(&format!("Other {index}"), &[]),
        )
        .await;
        assert!(!is_error, "{answer}");
    }
    let (is_error, answer) = submit(&mut attach, 40, report("One too many", &[])).await;
    assert!(is_error);
    assert!(
        error_of(&answer).contains("at most 3 reports an hour from this account"),
        "{answer}"
    );

    // Turned off: a call on the open connection and new connections are refused.
    fixture
        .host
        .set_enabled(builtin_feedback::ID, fixture.sharing, false)
        .await
        .unwrap();
    let (is_error, answer) = submit(&mut attach, 41, report("After turning off", &[])).await;
    assert!(is_error);
    assert!(
        error_of(&answer).contains("turned this tool off"),
        "{answer}"
    );
    let Err(refused) = open(&mut running, 2, cwd).await else {
        panic!("a new connection is refused");
    };
    assert!(refused.contains("turned off"), "{refused}");
    assert_eq!(recorder.sent.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn every_account_has_it_until_turned_off_and_a_folder_is_checked() {
    let fixture = fixture().await;
    let ledger = tempfile::tempdir().unwrap();
    let reports = ClaudeReports::new(ledger.path().join("claude"), EventBus::new());
    fixture.host.bind_feedback(Arc::clone(&reports));
    let listed = fixture.host.list().await.unwrap();
    let server = listed
        .servers
        .iter()
        .find(|server| server.id == builtin_feedback::ID)
        .expect("listed with the other servers");
    assert_eq!(server.name, "cm-feedback");
    assert_eq!(server.source, cm_proto::McpSource::BuiltIn);
    assert!(server.disabled_for.is_empty(), "on for every account");
    assert!(server.problem.is_none());

    let target = |instance, cwd: Option<&'static str>| {
        let host = Arc::clone(&fixture.host);
        async move { host.target(instance, builtin_feedback::ID, cwd).await }
    };
    assert!(matches!(
        target(fixture.lonely, Some("/home/me")).await,
        Ok(Target::Feedback { cwd, .. }) if cwd == "/home/me"
    ));
    for cwd in [None, Some("relative"), Some("/home/../etc")] {
        assert!(
            target(fixture.lonely, cwd)
                .await
                .unwrap_err()
                .contains("not valid")
        );
    }
    let changed = fixture
        .host
        .set_enabled(builtin_feedback::ID, fixture.lonely, false)
        .await
        .unwrap();
    assert_eq!(changed.disabled_for, [fixture.lonely]);
    assert!(
        target(fixture.lonely, Some("/home/me"))
            .await
            .unwrap_err()
            .contains("turned off")
    );
    assert!(target(fixture.sharing, Some("/home/me")).await.is_ok());
    let taken = fixture
        .host
        .add(cm_proto::NewMcpServer {
            name: "cm-feedback".into(),
            transport: cm_proto::NewMcpTransport::Stdio {
                command: "/bin/cat".into(),
                args: Vec::new(),
                env: Default::default(),
            },
        })
        .await
        .unwrap_err();
    assert_eq!(taken.code, cm_proto::ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn sessions_get_it_with_its_tool_allowed_unless_turned_off() {
    let fixture = fixture().await;
    let ledger = tempfile::tempdir().unwrap();
    let reports = ClaudeReports::new(ledger.path().join("claude"), EventBus::new());
    fixture.host.bind_feedback(reports);
    fixture
        .host
        .set_enabled(builtin_feedback::ID, fixture.lonely, false)
        .await
        .unwrap();
    for (account, is_offered) in [(fixture.sharing, true), (fixture.lonely, false)] {
        let bridge = AccountBridge::new(account);
        let (programs, mut started) = mpsc::unbounded_channel();
        let launcher = Arc::new(FakeLinux(programs));
        let writer = tokio::spawn(async move {
            let (_, mut program) = started.recv().await.unwrap();
            let mut written = Vec::new();
            while let Some(ToGuest::Data(bytes)) = program.reads.recv().await {
                written.extend_from_slice(&bytes);
            }
            program
                .writes
                .send(Bytes::from_static(
                    b"/home/zoe/.cache/cm-mcp/configs/s.json\n",
                ))
                .await
                .unwrap();
            written
        });
        let app = fixture.repo.join("app");
        let session = fixture
            .host
            .session_config(
                &bridge,
                launcher.as_ref(),
                &app,
                "s",
                crate::mcp::SessionTools::default(),
            )
            .await
            .unwrap();
        let config: Value = serde_json::from_slice(&writer.await.unwrap()).unwrap();
        let entry = &config["mcpServers"]["cm-feedback"];
        if is_offered {
            assert_eq!(
                *entry,
                json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:feedback"]})
            );
            assert_eq!(session.allowed, ["mcp__cm-feedback"]);
        } else {
            assert!(entry.is_null());
            assert!(session.allowed.is_empty());
        }
    }
}
