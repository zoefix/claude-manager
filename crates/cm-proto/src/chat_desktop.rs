//! The desktop's part of the local `chat.*` protocol, which only `gui` clients may call:
//! `chat.desktop`, `chat.desktopCommand`, `chat.ask`, `chat.addFile`, `chat.sendState`,
//! `chat.subSessionModels` and `chat.switchSubSessions`. The state and the commands are the
//! contract's desktop extension, re-exported here; `chat.ask` and `chat.addFile` are local only,
//! since their questions and answers name paths in the account (and `chat.ask` answers in the
//! bridge's own lines), and so are `chat.sendState`, for a window that lost its connection to the
//! daemon under a message, and the two for a conversation's sub-sessions: no phone and no plugin
//! switches the model of a conversation but the one it is in.

use std::fmt;
use std::time::Duration;

pub use cm_chat_proto::desktop::*;

use cm_chat_proto::limits::is_valid_key;
use cm_chat_proto::{ChatRef, InstanceId, RequestError, ViewerRequest, is_session_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Questions one conversation answers at once; more wait.
pub const MAX_ASKS_PER_CHAT: usize = 4;
/// How long a question waits for the bridge before `busy`.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(30);
/// Removing a worktree waits for git, which takes long in a large repository.
pub const WORKTREE_REMOVE_TIMEOUT: Duration = Duration::from_secs(180);
/// The bridge's lines that answer one question, as JSON together.
pub const MAX_ASK_ANSWER_BYTES: usize = 12 * 1024 * 1024;
/// The largest file `chat.addFile` takes.
pub const MAX_CHAT_FILE_BYTES: usize = 30 * 1024 * 1024;

const MAX_PATH_CHARS: usize = 4096;
const MAX_QUERY_CHARS: usize = 1024;
const MAX_REF_CHARS: usize = 64;
const MAX_TASK_CHARS: usize = 256;
const MAX_LISTED_FILES: u32 = 50;

/// Parameters of `chat.desktop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatDesktopQuery {
    pub chat: ChatRef,
}

impl ViewerRequest for ChatDesktopQuery {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        // The same question `chat.close` asks of its `chat`.
        cm_chat_proto::CloseChat::check_shape(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        cm_chat_proto::CloseChat {
            chat: self.chat.clone(),
        }
        .validate()
    }
}

/// Parameters of `chat.sendState`: a message by the `key` its `send` went under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatSendQuery {
    pub chat: ChatRef,
    pub key: String,
}

impl ChatSendQuery {
    pub fn validate(&self) -> Result<(), RequestError> {
        ChatDesktopQuery {
            chat: self.chat.clone(),
        }
        .validate()?;
        if is_valid_key(&self.key) {
            Ok(())
        } else {
            Err(RequestError::Invalid("key"))
        }
    }
}

/// What became of a message whose answer its window never heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSendState {
    pub state: SendState,
    /// The log that was asked. A log knows the keys of the commands it took itself, for an hour:
    /// from another one than the message went to, `unknown` says nothing.
    pub epoch: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SendState {
    /// No `send` came under this key.
    Unknown,
    /// It stands on the queue's list, also one that waits for the person.
    Waiting,
    /// It went in, or is on its way into the terminal.
    Taken,
    /// Somebody took it back out of the queue: it went nowhere.
    Withdrawn,
}

/// `chat.subSessionModels`: whether the open sub-sessions of `chat` go on with its own model and
/// effort. Asked as its model menu opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubSessionModels {
    /// How many it opened itself are open now.
    pub open: u32,
    /// Those of them that go on with something else, and wait for no switch to it.
    pub others: u32,
}

/// `chat.switchSubSessions`: how each open sub-session of `chat` came to the model and the effort
/// `chat` runs with, in the order they were opened. Answered once every one is over or waits.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubSessionSwitches {
    pub sessions: Vec<SubSessionSwitch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SubSessionSwitch {
    /// The session it was started under.
    pub session: String,
    pub title: String,
    pub outcome: SubSessionSwitchOutcome,
    /// Why it was not switched, or not wholly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<SubSessionSwitchReason>,
    /// Claude Code's own words for that, where it gave any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub said: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubSessionSwitchOutcome {
    /// It runs on both now.
    Switched,
    /// It did before.
    Already,
    /// It is busy, or still starting: both go in once it is free, before its next turn.
    Waiting,
    /// The model is in force, the effort is not.
    ModelOnly,
    /// Neither is, or nobody could tell.
    Failed,
    /// It ended meanwhile.
    Closed,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubSessionSwitchReason {
    /// Fast mode is on there, which the model does not have.
    NoFast,
    /// Its own model menu does not have the model.
    ModelNotOffered,
    /// The model does not take the effort.
    EffortNotOffered,
    /// Claude Code turned it down.
    Refused,
    /// Claude Code did not answer in time: it may still act on it.
    Unanswered,
    /// Something else was chosen in the sub-session itself meanwhile.
    Overridden,
    #[serde(other)]
    Unknown,
}

/// `chat.addFile`: a file for a message. Once whole it is written into the account's Linux,
/// and the message names it there by its path.
///
/// Without `total`, `data` (base64) is the whole file, as far as one request holds it. With
/// `total` (the whole file's bytes) it comes in parts: the first names no `upload`; every later
/// one names the `upload` the first one's answer gave as its `id`, the `offset` (the decoded
/// bytes before it) the last answer gave as `next`, and the same `total`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddChatFile {
    pub instance: InstanceId,
    /// The file's name where it came from; the daemon makes it safe for Linux and `@path`.
    pub name: String,
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub upload: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub total: Option<u32>,
}

/// Without the file's name and content, which are nobody's business in a log.
impl fmt::Debug for AddChatFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AddChatFile")
            .field("instance", &self.instance)
            .field("encoded_bytes", &self.data.len())
            .field("upload", &self.upload)
            .field("offset", &self.offset)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

/// The answer to `chat.addFile`. While `next` is there the file is not whole: send its part from
/// that offset with `upload` set to `id`. Once `path` is there the file is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatFileAdded {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<u32>,
    /// The file in the account's Linux: an absolute path without whitespace, quotes, control or
    /// format characters, so that it can follow `@` as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub path: Option<String>,
}

/// Parameters of `chat.ask`: one question for the conversation's bridge, as the desktop's
/// history, worktree, mention and MCP code asked it of its own bridge in stage 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AskChat {
    pub chat: ChatRef,
    pub question: ChatQuestion,
}

/// A bridge command without its `requestId`, which the daemon gives it. Paths are Linux paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ChatQuestion {
    /// Files of the session's folder, or of `root`, that match `query`, best first.
    ListFiles {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        root: Option<String>,
        limit: u32,
    },
    /// The notes folder of the group whose root conversation's session is `group`.
    NotesFolder {
        group: String,
    },
    NotesMember {
        group: String,
        session: String,
    },
    ReadMcp {},
    ListSessions {},
    ReadSession {
        id: String,
    },
    ReadTitle {
        id: String,
    },
    ReadImage {
        id: String,
        #[serde(rename = "ref")]
        reference: String,
        index: u32,
    },
    ReadTaskOutput {
        task: String,
    },
    /// What the subagent did that call `item` started, for a conversation whose tasks do not
    /// have it (Codex): a `subagent` with its `task`, as `chat.desktop` lists one, or with none.
    ReadSubagent {
        item: String,
    },
    /// Copies a session to rewind or branch it: up to the prompt `at`, or whole with `all`.
    CopySession {
        id: String,
        #[serde(default)]
        at: Option<String>,
        mode: CopySessionMode,
    },
    RepoInfo {},
    ListWorktrees {
        detail: bool,
    },
    WorktreeStatus {
        path: String,
        detail: bool,
    },
    WorktreeRemove {
        path: String,
        force: bool,
        wait: bool,
    },
    WorktreeIgnore {},
    WorktreeRelease {
        path: String,
        wait: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CopySessionMode {
    Before,
    All,
}

/// The answer to `chat.ask`: every line the bridge answered with, in order, as checked and in
/// its own shape, so that the desktop's parsers read it as before. Empty for a question the
/// bridge does not answer (`notes_member`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatAskAnswer {
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "Array<Record<string, unknown>>"))]
    pub replies: Vec<Value>,
}

impl ChatQuestion {
    /// How long the daemon waits for its answer.
    pub fn timeout(&self) -> Duration {
        match self {
            Self::WorktreeRemove { .. } => WORKTREE_REMOVE_TIMEOUT,
            _ => ASK_TIMEOUT,
        }
    }
}

fn check_line(field: &'static str, text: &str, limit: usize) -> Result<(), RequestError> {
    if text.is_empty() {
        return Err(RequestError::Invalid(field));
    }
    if text.chars().count() > limit {
        return Err(RequestError::TooLong { field, limit });
    }
    if text.chars().any(char::is_control) {
        return Err(RequestError::ControlCharacter(field));
    }
    Ok(())
}

fn check_session(field: &'static str, session: &str) -> Result<(), RequestError> {
    if is_session_id(session) {
        Ok(())
    } else {
        Err(RequestError::Invalid(field))
    }
}

/// An absolute Linux path without `..`; the bridge checks it again against the session.
fn check_path(field: &'static str, path: &str) -> Result<(), RequestError> {
    check_line(field, path, MAX_PATH_CHARS)?;
    if !path.starts_with('/') || path.split('/').any(|segment| segment == "..") {
        return Err(RequestError::Invalid(field));
    }
    Ok(())
}

impl AskChat {
    pub fn validate(&self) -> Result<(), RequestError> {
        ChatDesktopQuery {
            chat: self.chat.clone(),
        }
        .validate()?;
        match &self.question {
            ChatQuestion::ListFiles { query, root, limit } => {
                if query.chars().count() > MAX_QUERY_CHARS {
                    return Err(RequestError::TooLong {
                        field: "query",
                        limit: MAX_QUERY_CHARS,
                    });
                }
                if query.chars().any(char::is_control) {
                    return Err(RequestError::ControlCharacter("query"));
                }
                if !(1..=MAX_LISTED_FILES).contains(limit) {
                    return Err(RequestError::Invalid("limit"));
                }
                root.as_deref()
                    .map_or(Ok(()), |root| check_path("root", root))
            }
            ChatQuestion::NotesFolder { group } => check_session("group", group),
            ChatQuestion::NotesMember { group, session } => {
                check_session("group", group)?;
                check_session("session", session)
            }
            ChatQuestion::ReadSession { id } | ChatQuestion::ReadTitle { id } => {
                check_session("id", id)
            }
            ChatQuestion::ReadImage { id, reference, .. } => {
                check_session("id", id)?;
                check_line("ref", reference, MAX_REF_CHARS)
            }
            ChatQuestion::ReadTaskOutput { task } => check_line("task", task, MAX_TASK_CHARS),
            ChatQuestion::ReadSubagent { item } => check_line("item", item, MAX_TASK_CHARS),
            ChatQuestion::CopySession { id, at, .. } => {
                check_session("id", id)?;
                at.as_deref()
                    .map_or(Ok(()), |at| check_line("at", at, MAX_REF_CHARS))
            }
            ChatQuestion::WorktreeStatus { path, .. }
            | ChatQuestion::WorktreeRemove { path, .. }
            | ChatQuestion::WorktreeRelease { path, .. } => check_path("path", path),
            ChatQuestion::ReadMcp {}
            | ChatQuestion::ListSessions {}
            | ChatQuestion::RepoInfo {}
            | ChatQuestion::ListWorktrees { .. }
            | ChatQuestion::WorktreeIgnore {} => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
    const SESSION: &str = "33333333-2222-4333-8444-555555555555";

    fn ask(question: serde_json::Value) -> serde_json::Value {
        json!({"chat": {"instance": INSTANCE, "session": SESSION}, "question": question})
    }

    fn read(question: serde_json::Value) -> Result<AskChat, serde_json::Error> {
        serde_json::from_value(ask(question))
    }

    #[test]
    fn questions_are_the_bridges_commands_without_their_ids() {
        let cases = [
            json!({"type": "list_files", "query": "src/au", "root": "/work/app", "limit": 24}),
            json!({"type": "notes_folder", "group": SESSION}),
            json!({"type": "notes_member", "group": SESSION, "session": SESSION}),
            json!({"type": "read_mcp"}),
            json!({"type": "list_sessions"}),
            json!({"type": "read_session", "id": SESSION}),
            json!({"type": "read_title", "id": SESSION}),
            json!({"type": "read_image", "id": SESSION, "ref": "u-1", "index": 0}),
            json!({"type": "read_task_output", "task": "bash_1"}),
            json!({"type": "read_subagent", "item": "call_1@turn-1"}),
            json!({"type": "copy_session", "id": SESSION, "at": "u-1", "mode": "before"}),
            json!({"type": "copy_session", "id": SESSION, "at": null, "mode": "all"}),
            json!({"type": "repo_info"}),
            json!({"type": "list_worktrees", "detail": true}),
            json!({"type": "worktree_status", "path": "/work/app/.claude/worktrees/x", "detail": false}),
            json!({"type": "worktree_remove", "path": "/work/x", "force": false, "wait": true}),
            json!({"type": "worktree_ignore"}),
            json!({"type": "worktree_release", "path": "/work/x", "wait": false}),
        ];
        for question in cases {
            let asked =
                read(question.clone()).unwrap_or_else(|error| panic!("{question}: {error}"));
            assert!(asked.validate().is_ok(), "{question}");
            assert_eq!(serde_json::to_value(&asked).unwrap(), ask(question));
        }
        let removal =
            read(json!({"type": "worktree_remove", "path": "/w", "force": true, "wait": false}))
                .unwrap();
        assert_eq!(removal.question.timeout(), WORKTREE_REMOVE_TIMEOUT);
        let status = read(json!({"type": "repo_info"})).unwrap();
        assert_eq!(status.question.timeout(), ASK_TIMEOUT);
    }

    #[test]
    fn refuses_questions_the_bridge_was_never_asked() {
        for question in [
            json!({"type": "fill_prompt", "text": "x", "mode": "replace"}),
            json!({"type": "abort"}),
            json!({"type": "read_mcp", "requestId": "c-1"}),
            json!({"type": "repo_info", "path": "/x"}),
            json!({"type": "list_files", "query": "a", "limit": 5, "hidden": true}),
        ] {
            assert!(read(question.clone()).is_err(), "{question}");
        }
        for question in [
            json!({"type": "list_files", "query": "a", "root": "work", "limit": 5}),
            json!({"type": "list_files", "query": "a", "root": "/w/../etc", "limit": 5}),
            json!({"type": "list_files", "query": "a", "limit": 500}),
            json!({"type": "read_session", "id": "--resume"}),
            json!({"type": "worktree_status", "path": "/w\u{0}x", "detail": false}),
            json!({"type": "read_task_output", "task": ""}),
            json!({"type": "read_subagent", "item": "a\u{1b}b"}),
        ] {
            let asked = read(question.clone()).unwrap();
            assert!(asked.validate().is_err(), "{question}");
        }
    }

    #[test]
    fn a_message_is_asked_after_by_its_key() {
        let asked = |key: &str| -> ChatSendQuery {
            serde_json::from_value(
                json!({"chat": {"instance": INSTANCE, "session": SESSION}, "key": key}),
            )
            .unwrap()
        };
        assert!(asked("send-1").validate().is_ok());
        for key in ["", "a key", &"k".repeat(65)] {
            assert!(asked(key).validate().is_err(), "{key:?}");
        }
        let answer = ChatSendState {
            state: SendState::Withdrawn,
            epoch: "e-1".into(),
        };
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            json!({"state": "withdrawn", "epoch": "e-1"})
        );
    }

    #[test]
    fn a_switch_of_the_sub_sessions_says_how_each_came_out() {
        let answer = SubSessionSwitches {
            sessions: vec![
                SubSessionSwitch {
                    session: SESSION.into(),
                    title: "Docs".into(),
                    outcome: SubSessionSwitchOutcome::Switched,
                    reason: None,
                    said: None,
                },
                SubSessionSwitch {
                    session: SESSION.into(),
                    title: "CI".into(),
                    outcome: SubSessionSwitchOutcome::Failed,
                    reason: Some(SubSessionSwitchReason::Refused),
                    said: Some("model not found".into()),
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            json!({"sessions": [
                {"session": SESSION, "title": "Docs", "outcome": "switched"},
                {"session": SESSION, "title": "CI", "outcome": "failed", "reason": "refused", "said": "model not found"},
            ]})
        );
        let newer: SubSessionSwitch = serde_json::from_value(
            json!({"session": SESSION, "title": "", "outcome": "beamed", "reason": "stars"}),
        )
        .unwrap();
        assert_eq!(newer.outcome, SubSessionSwitchOutcome::Unknown);
        assert_eq!(newer.reason, Some(SubSessionSwitchReason::Unknown));
    }

    #[test]
    fn answers_and_the_desktop_query_have_their_shapes() {
        let answer = ChatAskAnswer {
            replies: vec![
                json!({"type": "files", "requestId": "f-1", "entries": [], "isPartial": false}),
            ],
        };
        let wire = serde_json::to_value(&answer).unwrap();
        assert_eq!(wire["replies"][0]["type"], "files");
        assert_eq!(
            serde_json::from_value::<ChatAskAnswer>(wire).unwrap(),
            answer
        );
        let query: ChatDesktopQuery =
            serde_json::from_value(json!({"chat": {"instance": INSTANCE, "session": SESSION}}))
                .unwrap();
        assert!(query.validate().is_ok());
        assert!(
            serde_json::from_value::<ChatDesktopQuery>(
                json!({"chat": {"instance": INSTANCE, "session": SESSION}, "all": true})
            )
            .is_err()
        );
        assert!(
            ChatDesktopQuery::check_shape(
                &json!({"chat": {"instance": INSTANCE, "session": SESSION, "computer": "c"}})
            )
            .is_err()
        );
    }
}
