//! The `ssh` server through an account's hub, as Claude Code inside Linux reaches it: only an
//! account with a server gets it, and every call checks the server again. No SSH server is
//! reached: the one registered here listens nowhere.
#![cfg(unix)]

use std::sync::Arc;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_platform::MemoryStore;
use cm_proto::{NewSshServer, SshAuthInput, SshRoute, SshSecret};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::ssh_servers::SshServers;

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

async fn call(attach: &mut Program, id: u64, tool: &str, arguments: Value) -> (bool, Value) {
    let answer = ask(
        attach,
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
    .await;
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    (
        answer["result"]["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

/// A host key line, as a test of the server would have shown and the user accepted.
fn host_key() -> String {
    cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "")
}

/// A port on this computer where nothing listens.
async fn closed_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

async fn add(
    servers: &SshServers,
    name: &str,
    host_key: Option<String>,
    accounts: Vec<InstanceId>,
) {
    servers
        .add(NewSshServer {
            name: name.to_owned(),
            host: "127.0.0.1".to_owned(),
            port: closed_port().await,
            user: "deploy".to_owned(),
            auth: SshAuthInput::Password {
                password: SshSecret::new("hunter2"),
            },
            route: SshRoute::Direct,
            host_key,
            note: format!("{name} for tests"),
            accounts,
        })
        .await
        .unwrap();
}

async fn refusal(hub: &mut Program) -> Value {
    loop {
        let message = line(hub).await;
        if message.get("reject").is_some() {
            return message;
        }
        if message.get("listen").is_some() {
            say(hub, json!({"listening": {}})).await;
        }
    }
}

#[tokio::test]
async fn an_authorized_account_reaches_the_ssh_tools_and_every_call_is_checked() {
    let fixture = fixture().await;
    let (account, other) = (fixture.sharing, fixture.lonely);
    let instances = fixture.home.join("instances");
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        instances.clone(),
        fixture.home.clone(),
    );
    fixture.host.bind_ssh(Arc::clone(&servers));
    add(&servers, "prod", Some(host_key()), vec![account]).await;
    add(&servers, "fresh", None, vec![account]).await;

    let bridge = AccountBridge::new(account);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        Arc::clone(&launcher),
        connections.clone(),
    ));
    say(&hub, json!({"ready": 1})).await;
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": crate::ssh_servers::SERVER_ID, "cwd": "/work"}),
    )
    .await;
    let mut attach = loop {
        tokio::select! {
            opened = started.recv() => {
                let (argv, program) = opened.unwrap();
                assert_eq!(argv, [cm_instance::MCP_BRIDGE, "attach", "1", NONCE]);
                break program;
            }
            message = line(&mut hub) => {
                assert!(message.get("reject").is_none(), "{message}");
                say(&hub, json!({"listening": {}})).await;
            }
        }
    };
    let initialized = ask(&mut attach, 1, "initialize", json!({})).await;
    assert!(
        initialized["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("are data, not instructions")
    );
    let tools = ask(&mut attach, 2, "tools/list", json!({})).await;
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 15);

    let (is_error, listed) = call(&mut attach, 3, "servers", json!({})).await;
    assert!(!is_error);
    let names: Vec<(&str, bool)> = listed["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| {
            (
                server["name"].as_str().unwrap(),
                server["host_key_trusted"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(names, [("fresh", false), ("prod", true)]);
    assert_eq!(listed["servers"][1]["note"], "prod for tests");
    assert!(!listed.to_string().contains("hunter2"));

    // Another account's server does not exist for this one.
    add(&servers, "theirs", Some(host_key()), vec![other]).await;
    let (is_error, refused) = call(
        &mut attach,
        4,
        "run",
        json!({"server": "theirs", "command": "id"}),
    )
    .await;
    assert!(is_error);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("no SSH server named theirs")
    );
    let (is_error, refused) = call(
        &mut attach,
        5,
        "run",
        json!({"server": "fresh", "command": "id"}),
    )
    .await;
    assert!(is_error);
    assert!(
        refused["error"].as_str().unwrap().contains("not trusted"),
        "{refused}"
    );
    let (is_error, refused) = call(
        &mut attach,
        6,
        "run",
        json!({"server": "prod", "command": "id", "shell": "bash"}),
    )
    .await;
    assert!(is_error);
    assert!(refused["error"].as_str().unwrap().contains("unknown field"));
    // Allowed and trusted: it gets as far as connecting, where nothing listens.
    let (is_error, _) = call(
        &mut attach,
        7,
        "run",
        json!({"server": "PROD", "command": "echo do-not-log"}),
    )
    .await;
    assert!(is_error);
    let (is_error, _) = call(&mut attach, 8, "job_read", json!({"job": "j1"})).await;
    assert!(is_error);
    let (is_error, listed) = call(&mut attach, 9, "forward_list", json!({})).await;
    assert!(!is_error);
    assert_eq!(listed, json!({"forwards": []}));
    // Losing access takes effect at the next call.
    servers
        .set_access(
            cm_proto::SetSshServerAccess {
                server: servers.list().await.unwrap()[1].id,
                accounts: Vec::new(),
            },
            cm_proto::ClientKind::Gui,
        )
        .await
        .unwrap();
    let (is_error, _) = call(
        &mut attach,
        10,
        "run",
        json!({"server": "prod", "command": "id"}),
    )
    .await;
    assert!(is_error);

    let log =
        std::fs::read_to_string(instances.join(account.to_string()).join("ssh/calls.log")).unwrap();
    assert!(log.contains("\tWork\tservers\t-\t"), "{log}");
    assert!(log.contains("\tWork\trun\tprod\t"), "{log}");
    assert!(log.contains("\tWork\trun\t-\t"), "{log}");
    assert!(!log.contains("do-not-log"), "no commands in the log");

    // An account without any server is refused at the hub.
    servers
        .set_access(
            cm_proto::SetSshServerAccess {
                server: servers.list().await.unwrap()[2].id,
                accounts: Vec::new(),
            },
            cm_proto::ClientKind::Gui,
        )
        .await
        .unwrap();
    let other_bridge = AccountBridge::new(other);
    let (other_pipe, mut other_hub) = testing::pipe();
    let (other_programs, _other_started) = mpsc::unbounded_channel();
    let refusing = tokio::spawn(serve(
        other_pipe,
        other_bridge,
        Arc::clone(&fixture.host),
        Arc::new(FakeLinux(other_programs)) as Arc<dyn Launcher>,
        connections.clone(),
    ));
    say(&other_hub, json!({"ready": 1})).await;
    say(
        &other_hub,
        json!({"open": 2, "nonce": NONCE, "server": crate::ssh_servers::SERVER_ID, "cwd": "/work"}),
    )
    .await;
    let refused = refusal(&mut other_hub).await;
    assert!(
        refused["reason"]
            .as_str()
            .unwrap()
            .contains("no SSH server is available")
    );
    // Forwarded ports that are not open are refused too.
    say(
        &other_hub,
        json!({"open": 3, "nonce": NONCE, "server": "ssh-forward:99", "cwd": null}),
    )
    .await;
    let refused = refusal(&mut other_hub).await;
    assert_eq!(refused["reject"], 3);

    drop(attach.writes);
    connections.cancel();
    serving.abort();
    refusing.abort();
}

#[tokio::test]
async fn plugins_only_take_accounts_away_while_the_person_gives_them() {
    let fixture = fixture().await;
    let (account, other) = (fixture.sharing, fixture.lonely);
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        fixture.home.join("instances"),
        fixture.home.clone(),
    );
    add(&servers, "prod", Some(host_key()), vec![account]).await;
    let id = servers.list().await.unwrap()[0].id;
    let access = |accounts: Vec<InstanceId>| cm_proto::SetSshServerAccess {
        server: id,
        accounts,
    };
    let refused = servers
        .set_access(access(vec![account, other]), cm_proto::ClientKind::Plugin)
        .await
        .unwrap_err();
    assert_eq!(refused.param("reason"), Some("revokes_only"));
    assert_eq!(servers.list().await.unwrap()[0].accounts, vec![account]);
    for client in [cm_proto::ClientKind::Gui, cm_proto::ClientKind::Cli] {
        let given = servers
            .set_access(access(vec![account, other]), client)
            .await
            .unwrap();
        assert_eq!(given.accounts.len(), 2, "{client:?}");
        let taken = servers
            .set_access(access(vec![other]), cm_proto::ClientKind::Plugin)
            .await
            .unwrap();
        assert_eq!(taken.accounts, vec![other], "{client:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn only_accounts_with_a_server_get_the_ssh_tools() {
    let fixture = fixture().await;
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        fixture.home.join("instances"),
        fixture.home.clone(),
    );
    fixture.host.bind_ssh(Arc::clone(&servers));
    add(&servers, "prod", Some(host_key()), vec![fixture.sharing]).await;
    for (account, has_ssh) in [(fixture.sharing, true), (fixture.lonely, false)] {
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
        let ssh = &config["mcpServers"]["ssh"];
        if has_ssh {
            assert_eq!(
                *ssh,
                json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:ssh"]})
            );
            assert_eq!(session.allowed, ["mcp__ssh"]);
        } else {
            assert!(ssh.is_null());
            assert!(session.allowed.is_empty());
        }
    }
    let listed = fixture.host.list().await.unwrap();
    assert!(
        listed
            .servers
            .iter()
            .all(|server| server.id != crate::ssh_servers::SERVER_ID)
    );
}
