//! What Linux gets before Claude Desktop opens (docs/claude-desktop.md〈內建功能〉): Claude
//! Manager's plugin for the Code tab, written under `~/.cache/cm-desktop` with the folders of
//! earlier ones removed, and our entries among the Chat tab's MCP servers in
//! `~/.config/Claude/claude_desktop_config.json`, merged in while Claude Desktop is not
//! running. A Python helper (`features.py`) does both as the user, so whatever it creates
//! belongs to the user; it never follows a link and replaces files whole.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::error::{InstanceError, Result, excerpt};
use crate::runtime::Inner;

const SCRIPT: &str = include_str!("features.py");
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ANSWER: usize = 8 * 1024;
const MAX_PATH: usize = 4096;
/// The plugins' folder, under the home folder.
const PLUGINS: &str = ".cache/cm-desktop";
/// Hex digits of the content hash in a plugin's folder name.
const DIGEST_CHARS: usize = 16;

/// The names of Claude Manager's entries among the Chat tab's servers start with this; with
/// the MCP bridge as their command, they are the ones Claude Manager adds and removes.
pub const DESKTOP_CHAT_PREFIX: &str = "cm-";

/// A Claude Code plugin for Claude Desktop's Code tab: its files' text by their path inside
/// the plugin, such as `.claude-plugin/plugin.json`. Each part of a path is letters, digits,
/// `.`, `_` or `-`; the helper refuses anything else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopPlugin {
    files: BTreeMap<String, String>,
}

impl DesktopPlugin {
    pub fn with_file(mut self, path: &str, contents: impl Into<String>) -> Self {
        self.files.insert(path.to_owned(), contents.into());
        self
    }

    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    /// `plugin-<hash of the files>`: another folder whenever the content changes, so a
    /// running Claude never sees one half written.
    pub fn folder_name(&self) -> String {
        let mut hasher = Sha256::new();
        for (path, contents) in &self.files {
            hasher.update(path.as_bytes());
            hasher.update([0]);
            hasher.update(
                u64::try_from(contents.len())
                    .unwrap_or(u64::MAX)
                    .to_le_bytes(),
            );
            hasher.update(contents.as_bytes());
        }
        let digest = super::hex(&hasher.finalize());
        format!("plugin-{}", &digest[..DIGEST_CHARS])
    }
}

/// What Claude Desktop's next start is given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopPreparation {
    /// `None`: no plugin, and the folders of earlier ones are removed.
    pub plugin: Option<DesktopPlugin>,
    /// Our entries for the Chat tab by their full name, each starting with
    /// [`DESKTOP_CHAT_PREFIX`] and running the MCP bridge's `connect`; others are left out.
    /// `None` leaves the file as it is.
    pub chat_servers: Option<Map<String, Value>>,
}

/// How the preparation went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPrepared {
    /// The plugin's folder in Linux, an absolute path; `None` without a plugin or when it
    /// could not be written (`plugin_problem`).
    pub plugin_dir: Option<String>,
    pub plugin_problem: Option<PluginProblem>,
    /// Folders of earlier plugins removed.
    pub removed: u32,
    pub chat: ChatConfigState,
    /// Of our Chat tab entries, how many were left out for a server of the user's own by
    /// the same name.
    pub conflicts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginProblem {
    /// `~/.cache` or its `cm-desktop` is a link or not a folder.
    Folder,
    /// Another user owns one of them.
    Owner,
    Failed,
}

/// What became of `claude_desktop_config.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatConfigState {
    Written,
    /// It held our entries already.
    Current,
    /// Nothing was asked of it.
    Skipped,
    /// Claude Desktop runs and could write it meanwhile; left alone.
    Running,
    /// Not a JSON object with an object of `mcpServers`, or too large; left alone.
    Malformed,
    /// A link or not a regular file; left alone.
    Unsupported,
    /// Someone changed it while it was being written; left as they wrote it.
    Changed,
    /// `~/.config` or `~/.config/Claude` is a link or not a folder.
    Folder,
    Owner,
    Failed,
}

impl ChatConfigState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Current => "current",
            Self::Skipped => "skipped",
            Self::Running => "running",
            Self::Malformed => "malformed",
            Self::Unsupported => "unsupported",
            Self::Changed => "changed",
            Self::Folder => "folder",
            Self::Owner => "owner",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    plugin: Option<String>,
    #[serde(default)]
    plugin_problem: Option<PluginProblem>,
    #[serde(default)]
    removed: u32,
    chat: ChatConfigState,
    #[serde(default)]
    conflicts: u32,
}

/// Writes the plugin and merges the Chat tab's entries. Only while Linux is ready; never
/// counts as activity.
pub(crate) async fn prepare(
    inner: &Arc<Inner>,
    preparation: &DesktopPreparation,
) -> Result<DesktopPrepared> {
    let input = Bytes::from(request(preparation).to_string());
    let client = inner.claude_machine()?.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_ANSWER,
        ..RunOpts::default()
    };
    let output = client.run_with_input(&command(), input, options).await?;
    if !output.status.is_success() || output.truncated {
        return Err(InstanceError::GuestCommand {
            action: "preparing Claude Desktop's start",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        });
    }
    parse(&output.stdout, preparation)
}

fn command() -> String {
    format!("python3 -I -c {}", cm_guest::quote(SCRIPT))
}

/// The helper's input; Chat tab entries that are not ours are left out.
fn request(preparation: &DesktopPreparation) -> Value {
    let plugin = preparation.plugin.as_ref().map(|plugin| {
        json!({
            "name": plugin.folder_name(),
            "files": plugin.files(),
        })
    });
    let chat = preparation.chat_servers.as_ref().map(|servers| {
        let servers: Map<String, Value> = servers
            .iter()
            .filter(|(name, entry)| {
                let is_ours = name.starts_with(DESKTOP_CHAT_PREFIX) && is_bridge(entry);
                if !is_ours {
                    tracing::debug!(name = %name, "left out a Chat tab entry that is not Claude Manager's");
                }
                is_ours
            })
            .map(|(name, entry)| (name.clone(), entry.clone()))
            .collect();
        json!({
            "prefix": DESKTOP_CHAT_PREFIX,
            "bridge": crate::MCP_BRIDGE,
            "servers": servers,
        })
    });
    json!({ "plugin": plugin, "chat": chat })
}

fn is_bridge(entry: &Value) -> bool {
    entry["command"] == crate::MCP_BRIDGE
        && entry["args"]
            .as_array()
            .and_then(|args| args.first())
            .is_some_and(|first| first == "connect")
}

fn parse(stdout: &[u8], preparation: &DesktopPreparation) -> Result<DesktopPrepared> {
    let unexpected = || InstanceError::GuestCommand {
        action: "preparing Claude Desktop's start",
        detail: "unexpected answer from Linux".to_owned(),
    };
    let line = stdout
        .split(|&byte| byte == b'\n')
        .next()
        .ok_or_else(unexpected)?;
    let answer: Answer = serde_json::from_slice(line).map_err(|_| unexpected())?;
    let plugin_dir = match (&answer.plugin, &preparation.plugin) {
        (None, _) => None,
        (Some(folder), Some(plugin)) if is_plugin_folder(folder, &plugin.folder_name()) => {
            Some(folder.clone())
        }
        (Some(_), _) => return Err(unexpected()),
    };
    Ok(DesktopPrepared {
        plugin_dir,
        plugin_problem: answer.plugin_problem,
        removed: answer.removed,
        chat: answer.chat,
        conflicts: answer.conflicts,
    })
}

/// A plain absolute path ending in the plugins' folder and `name`.
fn is_plugin_folder(path: &str, name: &str) -> bool {
    let suffix = format!("/{PLUGINS}/{name}");
    path.len() <= MAX_PATH
        && path.starts_with('/')
        && path.ends_with(&suffix)
        && !path.chars().any(char::is_control)
        && !path.contains(':')
        && !path.split('/').any(|part| part == "." || part == "..")
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "features_tests.rs"]
mod tests;
