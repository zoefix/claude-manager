//! The crew's own servers through an account's hub: what a session of theirs is configured with,
//! and who may connect.
#![cfg(unix)]

use std::sync::Arc;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::tests::{FakeLinux, fixture};
use super::*;

#[tokio::test(start_paused = true)]
async fn only_a_lead_and_a_tasks_own_run_get_the_crews_servers() {
    let fixture = fixture().await;
    let lead = "builtin:crew/lead/oabc12/k0123456789ab";
    let task = "builtin:task/t7k2a/k0123456789ab";
    for (tools, server, allowed) in [
        (SessionTools::default(), None, Vec::new()),
        (
            SessionTools {
                task: None,
                lead: Some(lead),
                developer: false,
            },
            Some(("crew", lead)),
            vec!["mcp__crew"],
        ),
        (
            SessionTools {
                task: Some(task),
                lead: None,
                developer: false,
            },
            Some(("task", task)),
            vec!["mcp__task"],
        ),
    ] {
        let bridge = AccountBridge::new(fixture.sharing);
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
        let session = fixture
            .host
            .session_config(
                &bridge,
                launcher.as_ref(),
                &fixture.repo.join("app"),
                "s",
                tools,
            )
            .await
            .unwrap();
        let config: Value = serde_json::from_slice(&writer.await.unwrap()).unwrap();
        for name in ["crew", "task", "team"] {
            let expected = match server {
                Some((own, id)) if own == name => {
                    json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", id]})
                }
                _ => Value::Null,
            };
            assert_eq!(config["mcpServers"][name], expected, "{name}");
        }
        assert_eq!(session.allowed, allowed);
    }
}

/// What nobody granted is refused, as are the servers of the collaboration before the crew,
/// which a program an earlier version started may still ask for.
#[tokio::test(start_paused = true)]
async fn servers_nobody_granted_are_refused() {
    let fixture = fixture().await;
    let cwd = cm_instance::guest_path(&fixture.repo.join("app")).unwrap();
    for server in [
        "builtin:team",
        "builtin:team/desktop",
        "builtin:team/lead/gaaaaa/k0123456789abcdef0123456789abcdef",
        "builtin:task/t7k2a/k0123456789abcdef0123456789abcdef",
        "builtin:task/",
        "builtin:crew/lead/oabc12/k0123456789abcdef0123456789abcdef",
    ] {
        let refused = fixture
            .host
            .target(fixture.sharing, server, Some(&cwd))
            .await;
        assert!(refused.is_err(), "{server}");
    }
}
