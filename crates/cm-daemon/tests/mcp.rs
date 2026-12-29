//! `mcp.*` through the protocol: servers configured in Claude Code in the (temporary) home
//! folder, turned on and off per account, and servers added in Claude Manager with their
//! values in the keychain. Simulated accounts; project folders under Cargo's target folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_proto::method;
use cm_proto::{
    DeleteInstance, ErrorCode, McpRoute, McpServerTarget, McpServers, McpSource, McpTransport,
    NewMcpServer, NewMcpTransport, RESET_CONFIRMATION, ResetParams, SetMcpEnabled,
};
use common::{
    TestDaemon, canonical, create_instance, fast_timing, project_dir, share, test_shortcuts,
};
use serde_json::json;
use tempfile::TempDir;

/// A daemon whose home folder, where Claude Code's settings are read, is a temporary one.
async fn start_daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

fn server<'a>(servers: &'a McpServers, id: &str) -> &'a cm_proto::McpServer {
    servers
        .servers
        .iter()
        .find(|server| server.id == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

#[tokio::test]
async fn servers_are_listed_turned_off_added_and_removed() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let project = project_dir();
    let project_path = canonical(project.path());
    share(&client, &project_path, work).await;
    let claude = json!({
        "mcpServers": {
            "chrome": {"command": "npx", "args": ["chrome-devtools-mcp@latest"],
                "env": {"API_KEY": "do-not-show"}},
            "figma": {"type": "sse", "url": "http://127.0.0.1:3845/sse"},
            "github": {"type": "http", "url": "https://api.githubcopilot.com/mcp/",
                "headers": {"Authorization": "Bearer do-not-show"}},
            "socket": {"type": "ws", "url": "ws://localhost:1"},
        },
        "projects": {
            project_path.to_str().unwrap(): {"mcpServers": {"unity": {"type": "http",
                "url": "http://localhost:8090/mcp"}}},
        },
    });
    std::fs::write(daemon.home().join(".claude.json"), claude.to_string()).unwrap();

    let listed = client.call::<method::McpList>(()).await.unwrap();
    let text = serde_json::to_string(&listed).unwrap();
    assert!(!text.contains("do-not-show"), "{text}");
    let chrome = server(&listed, "user:chrome");
    assert_eq!(chrome.route, McpRoute::ThisComputer);
    assert_eq!(chrome.source, McpSource::ClaudeUser);
    assert_eq!(
        chrome.transport,
        McpTransport::Stdio {
            command: "npx".into(),
            args: vec!["chrome-devtools-mcp@latest".into()],
            env_names: vec!["API_KEY".into()],
        }
    );
    assert_eq!(server(&listed, "user:figma").route, McpRoute::Forwarded);
    assert_eq!(server(&listed, "user:github").route, McpRoute::Direct);
    assert!(server(&listed, "user:socket").problem.is_some());
    let unity = server(&listed, &format!("local:{}:unity", project_path.display()));
    assert_eq!(
        unity.source,
        McpSource::ClaudeProject {
            path: project_path.display().to_string()
        }
    );

    let turned_off = client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: "user:chrome".into(),
            instance: "claude1".into(),
            enabled: false,
        })
        .await
        .unwrap();
    assert_eq!(turned_off.disabled_for, [work]);
    let unknown = client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: "user:nope".into(),
            instance: "Work".into(),
            enabled: false,
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);

    let added = client
        .call::<method::McpAdd>(NewMcpServer {
            name: "unity-editor".into(),
            transport: NewMcpTransport::Stdio {
                command: "/usr/local/bin/unity-mcp".into(),
                args: vec!["--stdio".into()],
                env: BTreeMap::from([("UNITY_TOKEN".to_owned(), "t0ps3cret".to_owned())]),
            },
        })
        .await
        .unwrap();
    assert_eq!(added.id, "manual:unity-editor");
    assert_eq!(added.source, McpSource::Manual);
    let listed = client.call::<method::McpList>(()).await.unwrap();
    assert!(
        !serde_json::to_string(&listed)
            .unwrap()
            .contains("t0ps3cret")
    );
    let taken = client
        .call::<method::McpAdd>(NewMcpServer {
            name: "chrome".into(),
            transport: NewMcpTransport::Http {
                url: "http://localhost:9222/mcp".into(),
                headers: BTreeMap::new(),
            },
        })
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::InvalidRequest);

    let configured = client
        .call::<method::McpRemove>(McpServerTarget {
            server: "user:chrome".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(configured.code, ErrorCode::InvalidRequest);
    client
        .call::<method::McpRemove>(McpServerTarget {
            server: "manual:unity-editor".into(),
        })
        .await
        .unwrap();
    let listed = client.call::<method::McpList>(()).await.unwrap();
    assert!(
        !listed
            .servers
            .iter()
            .any(|server| server.id == "manual:unity-editor")
    );

    // An account's choices go with it.
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: work,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let listed = client.call::<method::McpList>(()).await.unwrap();
    assert!(server(&listed, "user:chrome").disabled_for.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_reset_removes_added_servers_and_every_choice() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let claude = json!({"mcpServers": {"chrome": {"command": "npx"}}});
    std::fs::write(daemon.home().join(".claude.json"), claude.to_string()).unwrap();
    client
        .call::<method::McpAdd>(NewMcpServer {
            name: "figma".into(),
            transport: NewMcpTransport::Http {
                url: "http://127.0.0.1:3845/mcp".into(),
                headers: BTreeMap::from([("X-Figma-Token".to_owned(), "figd_x".to_owned())]),
            },
        })
        .await
        .unwrap();
    client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: "user:chrome".into(),
            instance: "Work".into(),
            enabled: false,
        })
        .await
        .unwrap();
    // Claude's own reporting is on until turned off.
    let feedback = client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: "builtin:feedback".into(),
            instance: "Work".into(),
            enabled: false,
        })
        .await
        .unwrap();
    assert_eq!(feedback.disabled_for.len(), 1);
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    let listed = client.call::<method::McpList>(()).await.unwrap();
    let ids: Vec<&str> = listed
        .servers
        .iter()
        .map(|server| server.id.as_str())
        .collect();
    assert_eq!(ids, ["user:chrome", "builtin:feedback", "builtin:pages"]);
    assert!(listed.servers[0].disabled_for.is_empty());
    create_instance(&client, "Fresh", None).await;
    let listed = client.call::<method::McpList>(()).await.unwrap();
    assert!(server(&listed, "builtin:feedback").disabled_for.is_empty());
    assert!(server(&listed, "builtin:pages").disabled_for.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn the_host_server_can_be_turned_off_and_on_when_available() {
    let daemon = start_daemon().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let listed = client.call::<method::McpList>(()).await.unwrap();
    if listed
        .servers
        .iter()
        .any(|server| server.id == "builtin:hostctl")
    {
        let disabled = client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:hostctl".into(),
                instance: "Work".into(),
                enabled: false,
            })
            .await
            .unwrap();
        assert_eq!(disabled.disabled_for, [work]);
        let enabled = client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:hostctl".into(),
                instance: "Work".into(),
                enabled: true,
            })
            .await
            .unwrap();
        assert!(enabled.disabled_for.is_empty());
    } else {
        let missing = client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:hostctl".into(),
                instance: "Work".into(),
                enabled: false,
            })
            .await
            .unwrap_err();
        assert_eq!(missing.code, ErrorCode::NotFound);
    }
    daemon.stop().await;
}
