//! The MCP servers of a whole account, in the settings its Codex has for all of Linux: what its
//! conversations are offered wherever they work. `codex` in a terminal goes by these alone, as
//! nothing of ours opens its conversations.

use std::collections::BTreeSet;
use std::future::Future;
use std::time::Duration;

use cm_instance::CodexInstall;
use cm_proto::ApiError;
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use super::spelling;
use crate::crew::{LEAD_SERVER_NAME, TASK_SERVER_NAME};
use crate::mcp::{AccountBridge, McpHost, SessionTools};

/// What this app changes is heard of at once; this is for the files of this computer that name
/// servers, and for plugins.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// Has `write` put the servers of `bridge`'s account into Linux, and again whenever they are
/// others, while its Codex is installed and the hub runs that they go through. What fails is tried
/// again at the next look. Returns only once the account is gone.
pub(crate) async fn keep<Written>(
    host: &McpHost,
    bridge: &AccountBridge,
    install: watch::Receiver<CodexInstall>,
    write: impl Fn(Map<String, Value>) -> Written,
) where
    Written: Future<Output = Result<(), String>>,
{
    looking(LOOK_EVERY, host, bridge, install, write).await;
}

pub(super) async fn looking<Written>(
    every: Duration,
    host: &McpHost,
    bridge: &AccountBridge,
    mut install: watch::Receiver<CodexInstall>,
    write: impl Fn(Map<String, Value>) -> Written,
) where
    Written: Future<Output = Result<(), String>>,
{
    let instance = bridge.instance;
    let (mut changes, mut hub) = (host.changes(), bridge.hub_runs());
    let mut looks = tokio::time::interval(every);
    looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut held = None;
    loop {
        let heard = tokio::select! {
            _ = looks.tick() => Ok(()),
            changed = changes.changed() => changed,
            changed = hub.changed() => changed,
            changed = install.changed() => changed,
        };
        if heard.is_err() {
            return;
        }
        if !matches!(*install.borrow_and_update(), CodexInstall::Ready { .. }) {
            // Taking Codex out takes the list along.
            held = None;
            continue;
        }
        if !*hub.borrow_and_update() {
            continue;
        }
        let servers = match host.servers_of_account(bridge).await {
            Ok(servers) => servers,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "cannot read the MCP settings; the account's Codex keeps the servers it has");
                continue;
            }
        };
        if held.as_ref() == Some(&servers) {
            continue;
        }
        match write(servers.clone()).await {
            Ok(()) => {
                tracing::info!(%instance, servers = servers.len(), "gave the account's Codex its MCP servers");
                held = Some(servers);
            }
            Err(error) => {
                tracing::warn!(%instance, %error, "could not give the account's Codex its MCP servers");
            }
        }
    }
}

impl McpHost {
    /// Without those that need a key (`spelling::servers`).
    async fn servers_of_account(
        &self,
        bridge: &AccountBridge,
    ) -> Result<Map<String, Value>, ApiError> {
        let loaded = self.load(true).await?;
        let tools = SessionTools {
            developer: true,
            ..SessionTools::default()
        };
        // The conversations the crew runs have servers of the crew's under these names.
        let taken = BTreeSet::from([TASK_SERVER_NAME, LEAD_SERVER_NAME].map(str::to_owned));
        let offer = self.offer(bridge, &loaded, None, &taken, tools).await;
        Ok(spelling::servers(&offer.entries, &[], None))
    }
}
