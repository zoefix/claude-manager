//! The `cm-pages` server through an account's hub, as Claude Code inside Linux reaches it: on
//! for every account until turned off, the caller is the hub's account, a page's files are read
//! by the real reader program (run on this computer standing in for Linux) and refused before
//! uploading when they break the rules, and each call checks the sign-in again. The share server
//! is played by an in-memory stand-in; `tests/share_pages.rs` uses the fake account server.
#![cfg(unix)]

use std::io::{Cursor, Read};
use std::sync::Arc;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_proto::Event;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::share_pages::SharePages;
use crate::share_pages::stand_in::StandIn;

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

async fn call(attach: &mut Program, id: u64, name: &str, arguments: Value) -> (bool, Value) {
    let answer = ask(
        attach,
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
    .await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    (
        answer["result"]["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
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

async fn open(running: &mut Running, conn: u64, cwd: &str) -> Result<Program, String> {
    say(
        &running.hub,
        json!({"open": conn, "nonce": NONCE, "server": builtin_pages::ID, "cwd": cwd}),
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

fn entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn write(root: &std::path::Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

#[tokio::test]
async fn an_account_publishes_through_its_hub_and_bad_files_never_leave() {
    let fixture = fixture().await;
    let events = EventBus::new();
    let mut announced = events.subscribe();
    let server = Arc::new(StandIn::new(4 * 1024 * 1024));
    let pages = SharePages::new(
        fixture.store.clone(),
        events,
        Arc::<StandIn>::clone(&server),
    );
    fixture.host.bind_pages(Arc::clone(&pages));

    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let site = folder.join("dist");
    write(&site, "index.html", b"<script src=app.js></script>");
    write(&site, "app.js", b"document.title = 'demo'");
    write(&site, ".env", b"TOKEN=secret");
    std::os::unix::fs::symlink("/etc/hosts", folder.join("linked.html")).unwrap();
    write(&folder, "bad/index.html", b"x");
    write(&folder, "bad/run.sh", b"#!/bin/sh");

    let mut running = hub(&fixture.host, fixture.sharing).await;
    let cwd = folder.to_str().unwrap();
    let mut attach = open(&mut running, 1, cwd).await.unwrap();
    let initialized = ask(&mut attach, 1, "initialize", json!({})).await;
    assert_eq!(initialized["result"]["serverInfo"]["name"], "cm-pages");
    let tools = ask(&mut attach, 2, "tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "publish_page",
            "update_page",
            "list_pages",
            "set_page_enabled",
            "delete_page"
        ]
    );

    for (index, (arguments, expected)) in [
        (
            json!({"title": "Link", "path": "linked.html"}),
            "is a symbolic link",
        ),
        (
            json!({"title": "Bad", "path": "bad"}),
            "run.sh has a type a page may not hold",
        ),
        (
            json!({"title": "Gone", "path": "missing"}),
            "does not exist in Linux",
        ),
        (json!({"title": "None"}), "give either path"),
    ]
    .into_iter()
    .enumerate()
    {
        let (is_error, answer) =
            call(&mut attach, 10 + index as u64, "publish_page", arguments).await;
        assert!(is_error, "{answer}");
        assert!(error_of(&answer).contains(expected), "{answer}");
    }
    assert_eq!(
        server.counts(),
        (0, 0, 0),
        "nothing was uploaded for refusals"
    );

    let (is_error, answer) = call(
        &mut attach,
        20,
        "publish_page",
        json!({"title": "Demo", "path": "dist", "expires_in_hours": 48}),
    )
    .await;
    assert!(!is_error, "{answer}");
    let url = answer["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("https://cmc.moe/"), "{url}");
    assert!(!answer["expires_at"].is_null());
    let message = answer["message"].as_str().unwrap();
    assert!(message.contains(&url), "{message}");
    assert!(message.contains("Give the user the link"), "{message}");
    assert!(message.contains("Left out 1 hidden entry"), "{message}");
    assert_eq!(answer["skipped"], json!([".env"]));
    let stored = server.pages();
    let (page, zip) = &stored[0];
    assert_eq!(
        page.account.as_ref().map(|account| account.name.as_str()),
        Some("Work")
    );
    assert_eq!(
        page.account.as_ref().unwrap().id,
        fixture.sharing.to_string()
    );
    let sent = entries(zip);
    let sent_names: Vec<&str> = sent.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(sent_names, ["app.js", "index.html"]);
    assert!(matches!(
        announced.recv().await,
        Ok(Event::SharePagesChanged)
    ));

    let slug = url.rsplit('/').next().unwrap().to_owned();
    let (is_error, answer) = call(
        &mut attach,
        21,
        "update_page",
        json!({"page": url, "html": "<h1>v2</h1>", "never_expires": true}),
    )
    .await;
    assert!(!is_error, "{answer}");
    assert!(answer["expires_at"].is_null());
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .contains("every file replaced")
    );
    assert_eq!(
        entries(&server.pages()[0].1),
        [("index.html".to_owned(), b"<h1>v2</h1>".to_vec())]
    );
    let (is_error, answer) = call(
        &mut attach,
        22,
        "set_page_enabled",
        json!({"page": slug, "enabled": false}),
    )
    .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["status"], "disabled");
    let (is_error, answer) = call(&mut attach, 23, "list_pages", json!({})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["pages"].as_array().unwrap().len(), 1);
    assert_eq!(answer["usage"]["max_pages"], 100);
    let (is_error, answer) = call(
        &mut attach,
        24,
        "delete_page",
        json!({"page": "zzzzzzzzzzzz"}),
    )
    .await;
    assert!(is_error);
    assert!(error_of(&answer).contains("list_pages shows"), "{answer}");
    let (is_error, answer) = call(&mut attach, 25, "delete_page", json!({"page": page.id})).await;
    assert!(!is_error, "{answer}");
    assert!(server.pages().is_empty());
    let (is_error, answer) = call(&mut attach, 26, "unpublish", json!({})).await;
    assert!(is_error);
    assert!(error_of(&answer).contains("the tools are"), "{answer}");

    // Signed out, then turned off: calls on the open connection are refused.
    server.sign_out();
    let (is_error, answer) = call(&mut attach, 30, "list_pages", json!({})).await;
    assert!(is_error);
    assert!(
        error_of(&answer).contains("sign in to Claude Manager"),
        "{answer}"
    );
    fixture
        .host
        .set_enabled(builtin_pages::ID, fixture.sharing, false)
        .await
        .unwrap();
    let (is_error, answer) = call(&mut attach, 31, "list_pages", json!({})).await;
    assert!(is_error);
    assert!(
        error_of(&answer).contains("turned this tool off"),
        "{answer}"
    );
    let Err(refused) = open(&mut running, 2, cwd).await else {
        panic!("a new connection is refused");
    };
    assert!(refused.contains("turned off"), "{refused}");
}

#[tokio::test]
async fn every_account_has_it_until_turned_off_and_its_name_is_reserved() {
    let fixture = fixture().await;
    let pages = SharePages::new(
        fixture.store.clone(),
        EventBus::new(),
        Arc::new(StandIn::new(1024)),
    );
    fixture.host.bind_pages(pages);
    let listed = fixture.host.list().await.unwrap();
    let server = listed
        .servers
        .iter()
        .find(|server| server.id == builtin_pages::ID)
        .expect("listed with the other servers");
    assert_eq!(server.name, "cm-pages");
    assert_eq!(server.source, cm_proto::McpSource::BuiltIn);
    assert!(server.disabled_for.is_empty(), "on for every account");
    assert!(server.problem.is_none());

    let target = |instance, cwd: Option<&'static str>| {
        let host = Arc::clone(&fixture.host);
        async move { host.target(instance, builtin_pages::ID, cwd).await }
    };
    assert!(matches!(
        target(fixture.lonely, Some("/home/me")).await,
        Ok(Target::Pages { cwd, .. }) if cwd == "/home/me"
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
        .set_enabled(builtin_pages::ID, fixture.lonely, false)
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
            name: "cm-pages".into(),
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
async fn sessions_get_it_with_its_tools_allowed_unless_turned_off() {
    let fixture = fixture().await;
    let pages = SharePages::new(
        fixture.store.clone(),
        EventBus::new(),
        Arc::new(StandIn::new(1024)),
    );
    fixture.host.bind_pages(pages);
    fixture
        .host
        .set_enabled(builtin_pages::ID, fixture.lonely, false)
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
        let entry = &config["mcpServers"]["cm-pages"];
        if is_offered {
            assert_eq!(
                *entry,
                json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:pages"]})
            );
            assert_eq!(session.allowed, ["mcp__cm-pages"]);
        } else {
            assert!(entry.is_null());
            assert!(session.allowed.is_empty());
        }
    }
}
