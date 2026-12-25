//! An account's whole conversation list (`docs/conversation-sync.md` 〈對話列表〉): every
//! conversation Claude Code kept for it, grouped by the folder it started in, with the links the
//! app keeps between sub-sessions and their parents and the order the person gave the folders.

use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most conversations one index lists; past it the newest are kept and `isPartial` says so.
pub const MAX_INDEXED_CONVERSATIONS: usize = 5000;
/// Most project folders one `conversations.arrangeProjects` may name.
pub const MAX_ARRANGED_PROJECTS: usize = 500;
/// Longest project path accepted in `conversations.arrangeProjects`, in bytes.
pub const MAX_PROJECT_PATH: usize = 4096;

/// Where an index came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ConversationIndexSource {
    /// Read just now: from this computer's copy of the account's conversations while
    /// conversation sync is on, else from its running Linux.
    Live,
    /// The last list read from Linux, which keeps the conversations on its own disk and does
    /// not run now (or could not be asked in time).
    Saved,
    /// Nothing is known yet: Linux keeps the conversations and has not been asked since.
    Unknown,
}

/// A folder conversations started in. A conversation started in a worktree at
/// `<repository>/.claude/worktrees/<name>` belongs to its repository's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IndexedProject {
    /// The folder: a path on this computer, or in Linux when `isLinuxOnly`. Also its key in
    /// `conversations.arrangeProjects`.
    pub path: String,
    /// Only in the account's Linux, outside every folder shared with it: its conversations can
    /// be continued only from a terminal there.
    pub is_linux_only: bool,
    /// The latest change to any of its conversations.
    pub updated_at: Timestamp,
    pub conversations: u32,
}

/// Who started a conversation, when it was not this account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConversationStart {
    /// This computer's own Claude Code.
    Computer,
    /// Another account, through a shared folder.
    Account { instance: InstanceId },
}

/// One conversation as the list shows it. The person's own title and its pin come from
/// `conversations.labels`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IndexedConversation {
    /// Claude Code's session id, or the id Codex gave it, in lower case.
    pub session: String,
    /// Whom it is with; absent for Claude.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
    pub provider: Provider,
    /// `IndexedProject::path` of its folder.
    pub project: String,
    /// Where it started: the project folder, or a worktree in it.
    pub cwd: String,
    /// The worktree's name, when it started in `<project>/.claude/worktrees/<name>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    /// Claude Code's own title: the one given with `/rename` when `isTitleCustom`, else the
    /// one it made up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    pub is_title_custom: bool,
    /// The first line of words of its first message, without pasted content, tags and markers
    /// (the rules of `promptTitle.ts`); at most 200 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub prompt: Option<String>,
    /// Its first message was nothing but pasted text without a line of words.
    pub is_paste_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub created_at: Option<Timestamp>,
    /// When its record last changed.
    pub updated_at: Timestamp,
    /// The conversation it was started from as a sub-session, as the app linked them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
    /// The title it was started with as a sub-session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub given_title: Option<String>,
    /// Who started it, when it was not this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub origin: Option<ConversationStart>,
    /// Claude Code has it open right now: in the account's Linux, or this computer's own (which
    /// a delete waits for too).
    pub is_open: bool,
    /// It only ever ran headless (`claude -p` or the Agent SDK: every record's `entrypoint` is
    /// `sdk-…`), such as a delegated task or a script; lists leave it out unless asked. Taken up
    /// interactively later, it is not.
    #[serde(default)]
    pub is_headless: bool,
}

/// `conversations.index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationIndex {
    pub instance: InstanceId,
    pub source: ConversationIndexSource,
    /// In the list's order: newer projects the person has not placed yet by their latest
    /// activity, then the ones the person dragged, in that order.
    pub projects: Vec<IndexedProject>,
    /// The newest first.
    pub conversations: Vec<IndexedConversation>,
    /// The person dragged the projects into an order of their own.
    pub is_arranged: bool,
    /// Some conversations were left out: a limit was reached or a folder could not be read.
    pub is_partial: bool,
    /// When the conversations were read; for `saved`, when Linux last answered.
    pub read_at: Timestamp,
}

/// Puts the account's project folders in the person's order; an empty list goes back to the
/// order of their latest activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArrangeProjects {
    pub instance: String,
    /// `IndexedProject::path`s, first to last.
    pub projects: Vec<String>,
}

/// Records that a conversation was started from another as a sub-session, or with no `parent`
/// forgets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkConversation {
    pub instance: String,
    pub session: String,
    #[serde(default)]
    pub parent: Option<String>,
    /// The title it was started with.
    #[serde(default)]
    pub title: Option<String>,
}

/// `conversations.indexChanged`: the account's list changed; clients read it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConversationIndexChanged {
    pub instance: InstanceId,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A conversation with Claude says nothing of a provider, and one that says nothing is
    /// Claude's, as before there was another.
    #[test]
    fn only_a_conversation_that_is_not_claudes_names_its_provider() {
        let earlier = json!({
            "session": "33333333-2222-4333-8444-555555555555",
            "project": "/Users/me/app",
            "cwd": "/Users/me/app",
            "title": "Fix auth",
            "isTitleCustom": false,
            "isPasteOnly": false,
            "updatedAt": "2026-12-01T08:00:00Z",
            "isOpen": false,
            "isHeadless": false,
        });
        let mut conversation: IndexedConversation =
            serde_json::from_value(earlier.clone()).unwrap();
        assert_eq!(conversation.provider, Provider::Claude);
        assert_eq!(serde_json::to_value(&conversation).unwrap(), earlier);

        conversation.provider = Provider::Codex;
        let mut codexs = earlier;
        codexs["provider"] = json!("codex");
        assert_eq!(serde_json::to_value(&conversation).unwrap(), codexs);
        assert_eq!(
            serde_json::from_value::<IndexedConversation>(codexs).unwrap(),
            conversation
        );
    }
}
