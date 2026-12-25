//! What a phone reads of an account's list: `list.get` page by page, `list.rows` for more of one
//! project, and `list.path` for the one path a person may copy.

use std::fmt;

use cm_chat_proto::{ChatNeed, ChatRef, ConversationState, InstanceId, Provider, Timestamp};
use serde::{Deserialize, Serialize};

use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// `list.get`: the account's list as the computer's sidebar shows it, in as many pages as it
/// needs, as it was when the first was asked for; a page's `next` is good until another first
/// page is asked for in the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetList {
    pub account: InstanceId,
    /// Lists the conversations that only ever ran in the background too (`claude -p`, scripts,
    /// tasks other accounts handed out), as the computer's 「顯示背景對話」 does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Top-level conversations each project gives with the first pages:
    /// [`LIST_FIRST_ROWS`](crate::api::limits::LIST_FIRST_ROWS) when absent, at most
    /// [`MAX_LIST_ROWS`](crate::api::limits::MAX_LIST_ROWS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// One page of `list.get`. What its lists hold is added to what the pages before held:
/// `projects` in the computer's order, then `rows`: the pinned conversations with what hangs
/// under them, then project by project its first top-level conversations, newest first, each
/// followed by what hangs under it. A conversation's descendants may go on in the next page.
/// Every row's `project` is among `projects`: after those the computer lists come, with
/// `conversations` 0, the projects only pinned rows (or rows under another project's) are in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountList {
    pub account: InstanceId,
    #[serde(default)]
    pub background: bool,
    /// The list's revision the pages are of.
    #[serde(default)]
    pub revision: u64,
    /// On the first page only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ListSummary>,
    #[serde(default)]
    pub projects: Vec<ListProject>,
    #[serde(default)]
    pub rows: Vec<ListChat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl fmt::Debug for AccountList {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountList")
            .field("account", &self.account)
            .field("background", &self.background)
            .field("revision", &self.revision)
            .field("summary", &self.summary)
            .field("projects", &self.projects.len())
            .field("rows", &self.rows.len())
            .field("next", &self.next.is_some())
            .finish()
    }
}

/// What holds for the whole list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSummary {
    #[serde(default, deserialize_with = "or_unknown")]
    pub source: ListSource,
    /// Some conversations were left out: the computer reads at most
    /// [`MAX_LIST_CONVERSATIONS`](crate::api::limits::MAX_LIST_CONVERSATIONS), or a folder
    /// could not be read.
    #[serde(default)]
    pub is_partial: bool,
    /// The person put the projects in an order of their own; otherwise the newest activity
    /// leads.
    #[serde(default)]
    pub is_arranged: bool,
    /// Conversations that only ran in the background, left out because the request did not ask
    /// for them.
    #[serde(default)]
    pub hidden_background: u32,
    /// When the conversations were read; for `saved`, when Linux last answered.
    pub read_at: Timestamp,
}

/// Where the computer read the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListSource {
    /// Just now.
    Live,
    /// The last list the account's Linux gave, which keeps the conversations on its own disk
    /// and does not run now.
    Saved,
    /// Nothing is known yet: start the account to read it.
    Nothing,
    #[default]
    #[serde(other)]
    Unknown,
}

/// A project folder: where conversations started; a worktree's
/// (`<repository>/.claude/worktrees/<name>`) belongs to its repository.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListProject {
    /// 1–64 of `[A-Za-z0-9_-]`, the computer's own name for it in this account's list.
    pub id: String,
    /// The folder's own name.
    #[serde(default)]
    pub name: String,
    /// The parent folders that tell it apart from another project of the same name, outermost
    /// first, such as `Work` or `Work/client`; shown after the name, quieter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The account's own folder (「這臺電腦」): the phone names it in its language.
    #[serde(default)]
    pub is_this_computer: bool,
    /// Only in the account's Linux, outside every folder shared with it: shown with a disk, and
    /// no new conversation starts there from a phone.
    #[serde(default)]
    pub is_linux_only: bool,
    /// Its top-level conversations, pinned ones left out: the count the computer shows. 0 for a
    /// project only pinned rows, or rows under another project's, are in: the computer lists it
    /// in no section and names it only beside a pinned row; it is in no `order` and does not
    /// move.
    #[serde(default)]
    pub conversations: u32,
    /// The latest change to any of its conversations.
    pub updated_at: Timestamp,
    #[serde(default)]
    pub rev: u64,
}

impl fmt::Debug for ListProject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListProject")
            .field("id", &self.id)
            .field("name", &Length(self.name.len()))
            .field("hint", &self.hint.as_ref().map(|hint| Length(hint.len())))
            .field("is_this_computer", &self.is_this_computer)
            .field("is_linux_only", &self.is_linux_only)
            .field("conversations", &self.conversations)
            .field("updated_at", &self.updated_at)
            .field("rev", &self.rev)
            .finish()
    }
}

/// One conversation as the computer's list shows it.
///
/// Its mark, as the computer draws it: `state` waiting on the person (`needs…`) is orange with
/// `need` on a second line; `replying` and `idle` run, green; `finished` with `isUnseen` is blue;
/// otherwise nothing runs it, no mark, and the row reads a step quieter.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListChat {
    pub chat: ChatRef,
    /// Whose agent it is with; absent for Claude.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    pub provider: Provider,
    /// [`ListProject::id`] of its folder.
    pub project: String,
    /// The session it hangs under, at any depth: the computer took out links that would go
    /// round. Sub-sessions stay under it in the order they started, then its running tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// As the computer's rules choose it: the person's own, then one given with `/rename` or in
    /// Codex, the one it was started with as a sub-session, Claude Code's, its first message, then
    /// 「貼上的內容」 or where it works, worded in the phone's language.
    pub title: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub title_from: ListTitleFrom,
    /// The person gave the title; `automatic` is what it goes back to.
    #[serde(default)]
    pub is_custom: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<String>,
    /// Its place among the pinned, from 0; pinned ones leave their project for the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// Top-level conversations go newest first by it.
    pub updated_at: Timestamp,
    #[serde(default = "unknown_state")]
    pub state: ConversationState,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_unknown"
    )]
    pub need: Option<ChatNeed>,
    /// A turn ended that nobody has seen yet.
    #[serde(default)]
    pub is_unseen: bool,
    /// It only ever ran in the background (`claude -p`, scripts, tasks).
    #[serde(default)]
    pub is_background: bool,
    #[serde(default)]
    pub is_linux_only: bool,
    /// The worktree's name, when it started in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_unknown"
    )]
    pub origin: Option<ListOrigin>,
    /// The start of its first message, for searching; absent when the title is that message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Its subagents and background tasks while they run: at most
    /// [`MAX_LIST_TASKS`](crate::api::limits::MAX_LIST_TASKS), parents before their own, oldest
    /// first; `moreTasks` counts the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ListTask>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_tasks: u32,
    #[serde(default)]
    pub rev: u64,
}

fn unknown_state() -> ConversationState {
    ConversationState::Unknown
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl fmt::Debug for ListChat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListChat")
            .field("chat", &self.chat)
            .field("provider", &self.provider)
            .field("project", &self.project)
            .field("parent", &self.parent)
            .field("title", &Length(self.title.len()))
            .field("title_from", &self.title_from)
            .field("is_custom", &self.is_custom)
            .field("pin", &self.pin)
            .field("updated_at", &self.updated_at)
            .field("state", &self.state)
            .field("is_unseen", &self.is_unseen)
            .field("is_background", &self.is_background)
            .field("tasks", &self.tasks.len())
            .field("more_tasks", &self.more_tasks)
            .field("rev", &self.rev)
            .finish_non_exhaustive()
    }
}

/// Where a conversation's title came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListTitleFrom {
    /// The person gave it, on the computer or a phone.
    Custom,
    /// The program's: given with `/rename`, one Claude Code made up, or the name Codex has for it.
    Claude,
    /// The one it was started with as a sub-session.
    Given,
    /// Its first message.
    Said,
    /// Its first message was only pasted text: the title is 「貼上的內容」.
    Pasted,
    /// Nothing names it yet: the title is where it works, its worktree's name or folder's.
    Place,
    /// As `place`, in the account's own folder: 「這臺電腦」.
    ThisComputer,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Who started a conversation, when it was not this account at the computer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ListOrigin {
    /// This computer's own Claude Code.
    Computer,
    /// A phone, while the computer runs it for the phone.
    Phone,
    /// Another account, through a shared folder.
    Account { account: InstanceId },
    #[default]
    #[serde(other)]
    Unknown,
}

/// A subagent or background task a conversation runs now. Nothing of what it was given or gave
/// back.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListTask {
    /// Unique among the conversation's tasks.
    pub id: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: ListTaskKind,
    #[serde(default)]
    pub name: String,
    /// A subagent's type, such as `Explore`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The tool of the call it is making now, as the conversation names it (`Bash`, `Read`):
    /// worded as a call of the conversation is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    /// The task it hangs under, by `id`: the subagent that started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
}

impl fmt::Debug for ListTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListTask")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("name", &Length(self.name.len()))
            .field("started_at", &self.started_at)
            .field("under", &self.under)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListTaskKind {
    /// A subagent.
    Agent,
    /// A background command.
    Shell,
    Monitor,
    Workflow,
    Other,
    #[default]
    #[serde(other)]
    Unknown,
}

/// `list.rows`: more top-level conversations of one project, each with what hangs under it, as
/// the list stands now. Pinned ones are not among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListRowsQuery {
    pub account: InstanceId,
    /// A [`ListProject::id`].
    pub project: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// How many top-level conversations to skip, newest first.
    #[serde(default)]
    pub offset: u32,
    /// Top-level conversations: [`LIST_ROWS_PAGE`](crate::api::limits::LIST_ROWS_PAGE) when
    /// absent, at most [`MAX_LIST_ROWS_PAGE`](crate::api::limits::MAX_LIST_ROWS_PAGE); fewer
    /// when the answer would not fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRows {
    pub project: String,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub rows: Vec<ListChat>,
    /// The offset of the next top-level conversation; none past the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
}

impl fmt::Debug for ListRows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListRows")
            .field("project", &self.project)
            .field("revision", &self.revision)
            .field("rows", &self.rows.len())
            .field("next", &self.next)
            .finish()
    }
}

/// `list.path`: the folder of a project, or the one a conversation works in (its worktree's when
/// it has one), to copy. Exactly one of `project` and `session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListPathQuery {
    pub account: InstanceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A path to show and copy, the home folder written as `~`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListPath {
    pub path: String,
}

impl fmt::Debug for ListPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListPath")
            .field("path", &Length(self.path.len()))
            .finish()
    }
}
