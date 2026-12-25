//! The servers one conversation is offered: the same for Claude Code and for Codex, each of
//! which has its own words for them (`config.rs`, `codex/spelling.rs`).

use std::collections::{BTreeMap, BTreeSet};

use cm_instance::MCP_BRIDGE;
use cm_proto::McpRoute;
use serde_json::{Map, Value, json};

use super::catalog::Place;
use super::hub::AccountBridge;
use super::{
    Loaded, McpHost, SessionTools, allowed_rules, builtin_developer, config, listen_set,
    shared_folders,
};

pub(super) struct Offer {
    /// By name, in Claude Code's words.
    pub(super) entries: Map<String, Value>,
    /// The permission rules for those that need no asking, in Claude Code's words.
    pub(super) allowed: Vec<&'static str>,
    /// How many of them are servers of this computer.
    pub(super) servers: usize,
}

/// The entry of a server the bridge connects to.
pub(super) fn bridged(server: &str) -> Value {
    json!({
        "type": "stdio",
        "command": MCP_BRIDGE,
        "args": ["connect", server],
    })
}

impl McpHost {
    /// What a conversation of `bridge`'s account at `place` is offered; without one, what all of
    /// them are, wherever they work. The names in `taken` are servers of the person's own in that
    /// Linux, which keep them.
    pub(super) async fn offer(
        &self,
        bridge: &AccountBridge,
        loaded: &Loaded,
        place: Option<Place<'_>>,
        taken: &BTreeSet<String>,
        tools: SessionTools<'_>,
    ) -> Offer {
        let instance = bridge.instance;
        let shared = shared_folders(&loaded.folders, instance);
        let mut effective = match place {
            Some(place) => loaded.catalog.effective(instance, place, &shared),
            None => loaded.catalog.globals(instance),
        };
        effective.retain(|server| !taken.contains(&server.name));
        let ports = if effective
            .iter()
            .any(|server| server.route == McpRoute::Forwarded)
        {
            bridge.listen(listen_set(loaded, instance)).await
        } else {
            BTreeMap::new()
        };
        let is_ssh_offered = self.offers_ssh(instance).await;
        let mut entries = config::entries(&effective, &ports);
        if is_ssh_offered {
            entries.insert(
                crate::ssh_servers::SERVER_NAME.to_owned(),
                bridged(crate::ssh_servers::SERVER_ID),
            );
        }
        if let Some(server) = tools.lead {
            entries.insert(crate::crew::LEAD_SERVER_NAME.to_owned(), bridged(server));
        }
        if let Some(server) = tools.task {
            entries.insert(crate::crew::TASK_SERVER_NAME.to_owned(), bridged(server));
        }
        if let Some(plugin_tools) = self.plugin_tools.get() {
            for (name, entry) in plugin_tools.session_entries(instance).await {
                // A server of the person's own keeps its name.
                if entries.contains_key(&name) || taken.contains(&name) {
                    tracing::warn!(%instance, server = %name, "a plugin's tools share a name with another MCP server; the plugin's are left out");
                    continue;
                }
                entries.insert(name, entry);
            }
        }
        let has_developer_tools = tools.developer
            && self.developer.get().is_some()
            && !entries.contains_key(builtin_developer::NAME)
            && !taken.contains(builtin_developer::NAME);
        if has_developer_tools {
            entries.insert(
                builtin_developer::NAME.to_owned(),
                bridged(builtin_developer::ID),
            );
        }
        let mut allowed = allowed_rules(&effective, is_ssh_offered, tools.task.is_some());
        if tools.lead.is_some() {
            allowed.push(crate::crew::LEAD_ALLOW_RULE);
        }
        if has_developer_tools {
            allowed.extend(builtin_developer::ALLOWED_WITHOUT_ASKING);
        }
        Offer {
            entries,
            allowed,
            servers: effective.len(),
        }
    }
}
