//! What is written to the bridge's standard input: its program, then `init`, then one JSON
//! command per line (`BridgeCommand` in `protocol.ts`, read by `guest/claude-gui/bridge.py`).
//! The bridge checks every command again; nothing here makes one safe to skip that.

use std::collections::BTreeMap;

use secrecy::{ExposeSecret, SecretString};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

#[derive(Debug, thiserror::Error)]
#[error("could not write a bridge command as JSON")]
pub struct EncodeError(#[from] serde_json::Error);

fn expose<S: Serializer>(token: &SecretString, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(token.expose_secret())
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BridgeCommand {
    /// The first line after the program: the plugin's token and files, and the session to
    /// claim when the CLI already wrote it.
    Init {
        #[serde(serialize_with = "expose")]
        token: SecretString,
        session: String,
        files: BTreeMap<String, String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        claim: Option<String>,
        /// The files of more Claude Code plugins for `claude` to load, one map each: the skills,
        /// commands and agents of account-level plugins.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        account_plugins: Vec<BTreeMap<String, String>>,
    },
    /// Whom a sub-session can be with, for the plugin's own tools to say: sent only where the
    /// account has more than one agent, before the plugin's `hello` and again whenever it changes.
    SessionAgents {
        /// Each agent's word, which `start_session` takes as `agent`; this conversation's own too.
        agents: Vec<String>,
        /// What the tool's description says of them.
        about: String,
    },
    View {
        view: View,
    },
    /// Ends the running turn. `note`: what the model reads beside the next turn's prompt, and
    /// the person does not see.
    Abort {
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// The app's own words, entered while a turn ran: after a stop they start no turn.
    OwnWords {
        text: String,
    },
    Answer {
        id: String,
        decision: Decision,
        /// A question's answers by its text; what the app says of a sub-session's request.
        #[serde(skip_serializing_if = "Option::is_none")]
        answers: Option<Map<String, Value>>,
        /// Why the person said no, for the model to read.
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// With `allow`: the index of the CLI's suggestion to apply as well.
        #[serde(skip_serializing_if = "Option::is_none")]
        suggestion: Option<u32>,
        /// How the answer reads, which the bridge tells back in its `answered` line.
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Runs the CLI's own `/effort`, from the next message on.
    SwitchEffort {
        request_id: String,
        level: String,
    },
    /// Runs the CLI's own `/model`, which moves the whole session.
    SwitchModel {
        request_id: String,
        model: String,
    },
    SetUltracode {
        is_on: bool,
    },
    Usage,
    Context,
    ListCommands,
    ListModels,
    ListSessions {
        request_id: String,
    },
    ReadSession {
        request_id: String,
        id: String,
    },
    ReadTitle {
        request_id: String,
        id: String,
    },
    ReadImage {
        request_id: String,
        id: String,
        #[serde(rename = "ref")]
        reference: String,
        index: u32,
    },
    ReadTaskOutput {
        task: String,
    },
    CopySession {
        request_id: String,
        id: String,
        /// The prompt to go back to; none with `all`, which copies the whole conversation.
        at: Option<String>,
        mode: CopyMode,
    },
    Image {
        id: String,
        ext: String,
        data: String,
    },
    RepoInfo {
        request_id: String,
    },
    /// `detail` counts each worktree's changes and commits, which takes git a while.
    ListWorktrees {
        request_id: String,
        detail: bool,
    },
    WorktreeStatus {
        request_id: String,
        path: String,
        detail: bool,
    },
    WorktreeRemove {
        request_id: String,
        path: String,
        force: bool,
        /// Wait for the tab's `claude` to be gone first.
        wait: bool,
    },
    WorktreeIgnore {
        request_id: String,
    },
    /// Takes off the lock the tab's own `claude` left on its worktree, once it is gone.
    WorktreeRelease {
        request_id: String,
        path: String,
        wait: bool,
    },
    /// The bridge lists the folder itself; no `root` means the folder it runs in.
    ListFiles {
        request_id: String,
        query: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        root: Option<String>,
        limit: u32,
    },
    /// The notes folder of the group whose root conversation's session is `group`.
    NotesFolder {
        request_id: String,
        group: String,
    },
    NotesMember {
        group: String,
        session: String,
    },
    /// Writes the terminal's box, as the person would type it. `over`: only when the box holds
    /// these words, which stay as they are there.
    FillPrompt {
        request_id: String,
        text: String,
        mode: FillMode,
        #[serde(skip_serializing_if = "Option::is_none")]
        over: Option<String>,
    },
    StopTask {
        request_id: String,
        task: String,
    },
    SetFast {
        request_id: String,
        is_on: bool,
    },
    SetOutputStyle {
        request_id: String,
        name: String,
    },
    ReadModes,
    /// The bridge adds what the configuration names; the plugin answers with `mcp`.
    ReadMcp,
    /// Runs the CLI's own `/mcp reconnect` for a server the session knows, or `all`.
    ReconnectMcp {
        request_id: String,
        server: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Chat,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    AllowSession,
    Deny,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyMode {
    Before,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillMode {
    Replace,
    Append,
}

impl BridgeCommand {
    /// The command as one line, newline included.
    pub fn encode(&self) -> Result<String, EncodeError> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }
}

/// The bridge's program as the first line: a JSON string, which the loader on its command line
/// reads and runs.
pub fn encode_source(source: &str) -> Result<String, EncodeError> {
    let mut line = serde_json::to_string(source)?;
    line.push('\n');
    Ok(line)
}
