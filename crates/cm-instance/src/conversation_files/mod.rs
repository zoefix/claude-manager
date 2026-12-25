//! Claude Code conversations inside an account's Linux: which ones live Claude Code processes
//! hold, and, for deleting one, ending the processes that hold it and removing what belongs to
//! it alone under `~/.claude`.
//!
//! A Python helper runs as the account's user over its SSH connection. It only touches entries
//! named after the session id, which is checked here and again by the helper, and never follows
//! a link. A record that lives in this computer's conversation library is removed on this
//! computer: the view refuses to let Linux delete one.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use serde::Deserialize;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

pub(crate) const SCRIPT: &str = include_str!("conversation.py");
/// Ending waits up to 7 seconds for the processes to go; removing a large checkpoint folder
/// may take a while on a slow disk.
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_OUTPUT: usize = 4096;

/// How ending a conversation's processes went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct StoppedConversation {
    /// Processes that held it and ended.
    pub stopped: u32,
    /// Processes that still hold it.
    pub left: u32,
}

/// How removing a conversation's files in Linux went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct RemovedConversationFiles {
    /// Files and folders removed.
    pub removed: u32,
    /// Ones that could not be removed.
    pub failed: u32,
    /// Records, and conversation folders holding subagents' records, the conversation view
    /// would not let Linux delete: they are in this computer's conversation library and go
    /// from there.
    #[serde(default)]
    pub kept: u32,
    /// The kind of entry that failed first (`projects`, `file-history`, `records`...), for the
    /// log; never a path.
    #[serde(default, deserialize_with = "label")]
    pub failed_step: Option<String>,
    /// Its error's name, such as `EACCES`.
    #[serde(default, deserialize_with = "label")]
    pub failed_error: Option<String>,
}

/// A short name from the helper, or `other` for anything that does not look like one.
fn label<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.map(|text| {
        let is_label = (1..=32).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        if is_label { text } else { "other".to_owned() }
    }))
}

/// Ends the Claude Code processes in Linux that registered `session`.
pub(crate) async fn stop(inner: &Arc<Inner>, session: &str) -> Result<StoppedConversation> {
    let output = run(inner, "stop", session, "ending a conversation").await?;
    parse(&output, "ending a conversation")
}

/// Like [`stop`], but leaves the Claude Code that Claude Desktop runs.
pub(crate) async fn release(inner: &Arc<Inner>, session: &str) -> Result<StoppedConversation> {
    let output = run(inner, "release", session, "letting go of a conversation").await?;
    parse(&output, "letting go of a conversation")
}

/// Removes what belongs to `session` alone under `~/.claude` in Linux.
pub(crate) async fn remove(inner: &Arc<Inner>, session: &str) -> Result<RemovedConversationFiles> {
    let output = run(inner, "remove", session, "removing a conversation").await?;
    parse(&output, "removing a conversation")
}

/// Runs the helper to the end even if the caller gives up, so nothing is left half done.
async fn run(
    inner: &Arc<Inner>,
    action: &'static str,
    session: &str,
    context: &'static str,
) -> Result<Vec<u8>> {
    let script = command(action, session)?;
    let client = inner.claude_machine()?.connected_client().await?;
    let hold = inner.activity.hold();
    tokio::spawn(async move {
        let _hold = hold;
        let output = client.run(&script, options()).await?;
        if !output.status.is_success() || output.truncated {
            return Err(InstanceError::GuestCommand {
                action: context,
                detail: cm_guest::excerpt(&output.stderr_text()),
            });
        }
        Ok(output.stdout)
    })
    .await
    .map_err(InstanceError::join(context))?
}

/// Prints the conversations live Claude Code processes hold, one registration a line; fails
/// when Linux cannot tell.
pub(crate) fn open_command() -> String {
    format!("python3 -I -c {} open", cm_guest::quote(SCRIPT))
}

fn command(action: &str, session: &str) -> Result<String> {
    if !is_session(session) {
        return Err(InstanceError::GuestCommand {
            action: "naming a conversation",
            detail: "not a Claude Code session id".to_owned(),
        });
    }
    Ok(format!(
        "python3 -I -c {} {action} {session}",
        cm_guest::quote(SCRIPT)
    ))
}

fn options() -> RunOpts {
    RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    }
}

fn parse<T: for<'de> Deserialize<'de>>(stdout: &[u8], action: &'static str) -> Result<T> {
    let line = stdout
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    serde_json::from_slice(line).map_err(|_| InstanceError::GuestCommand {
        action,
        detail: "unexpected answer from Linux".to_owned(),
    })
}

/// A Claude Code session id: a UUID in its usual spelling, which can name nothing but itself.
fn is_session(id: &str) -> bool {
    cm_conversations::session_of(&format!("{id}.jsonl")).is_some()
}

#[cfg(test)]
mod tests;
