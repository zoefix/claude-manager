//! How the computer reads each of a phone's requests about a conversation beyond the first
//! version: strictly, and only as far as a phone may go. Whether a conversation, an item, a task
//! or a worktree is there, and the phone's to name, the computer checks itself.

use cm_chat_proto::limits::is_valid_key;
use cm_chat_proto::{Capability, ChatRef, is_session_id};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::act::{
    BranchChat, BranchKind, ChangeChatSetting, ChatFilesQuery, ChatSettingAction, EndChat,
    StopChatTask,
};
use super::detail::{TaskOutputQuery, ToolDetailQuery};
use super::panel::{GetChatPanel, RefreshChatPanel, UnwatchChatPanel, WatchChatPanel};
use super::worktree::{
    ListWorktrees, NewWorktree, RemoveWorktree, WorktreeBase, WorktreeStatusQuery,
};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::codex::require_codex;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    MAX_FILES_QUERY_CHARS, MAX_ID_CHARS, MAX_MCP_SERVER_CHARS, MAX_STYLE_NAME_CHARS,
    MAX_WORKTREE_NAME_CHARS,
};
use crate::api::list::check_project;

fn check(holds: bool, field: &str) -> Result<(), ApiError> {
    if holds {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

/// A request that names a conversation: its `chat` holds the account and the session alone,
/// which the chat contract's own reading of a reference does not hold it to.
pub(crate) fn parse_about_chat<T: DeserializeOwned>(body: &[u8]) -> Result<T, DecodeError> {
    let value: Value = parse(body)?;
    let chat = value
        .get("chat")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::invalid("chat"))?;
    check(
        chat.keys().all(|key| key == "instance" || key == "session"),
        "chat",
    )?;
    serde_json::from_value(value).map_err(DecodeError::Malformed)
}

pub(crate) fn check_chat(chat: &ChatRef) -> Result<(), ApiError> {
    check(is_session_id(&chat.session), "chat.session")
}

/// One line the computer gave, such as an item's or a task's id: some text, no control
/// characters, within `max` characters.
fn check_line(field: &str, text: &str, max: usize) -> Result<(), ApiError> {
    if text.chars().count() > max {
        return Err(ApiError::too_large(field, max));
    }
    check(
        !text.trim().is_empty() && !text.chars().any(char::is_control),
        field,
    )
}

fn check_key(field: &str, key: &str) -> Result<(), ApiError> {
    check(is_valid_key(key), field)
}

/// A worktree's name as Claude Code takes one.
pub(crate) fn check_worktree_name(name: &str) -> Result<(), ApiError> {
    let mut chars = name.chars();
    let is_sound = chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && name.len() <= MAX_WORKTREE_NAME_CHARS;
    check(is_sound, "worktree.name")
}

pub(crate) fn check_new_worktree(worktree: &NewWorktree) -> Result<(), ApiError> {
    if let Some(name) = &worktree.name {
        check_worktree_name(name)?;
    }
    match worktree.base {
        Some(WorktreeBase::Unknown) => Err(ApiError::unsupported("worktree.base")),
        _ => Ok(()),
    }
}

/// What `fullItems` lets through is read only by a session given it.
fn require_full_items(granted: &Granted) -> Result<(), ApiError> {
    if granted.has(Capability::FullItems) {
        Ok(())
    } else {
        Err(ApiError::unsupported("fullItems"))
    }
}

impl PhoneRequest for ToolDetailQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse_about_chat(body)?;
        check_chat(&query.chat)?;
        check_line("item", &query.item, MAX_ID_CHARS)?;
        require_full_items(granted)?;
        Ok(query)
    }
}

impl PhoneRequest for TaskOutputQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse_about_chat(body)?;
        check_chat(&query.chat)?;
        check_line("task", &query.task, MAX_ID_CHARS)?;
        require_full_items(granted)?;
        Ok(query)
    }
}

impl PhoneRequest for GetChatPanel {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let get: Self = parse_about_chat(body)?;
        check_chat(&get.chat)?;
        Ok(get)
    }
}

impl PhoneRequest for WatchChatPanel {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let watch: Self = parse_about_chat(body)?;
        check_chat(&watch.chat)?;
        Ok(watch)
    }
}

impl PhoneRequest for UnwatchChatPanel {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for RefreshChatPanel {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let refresh: Self = parse_about_chat(body)?;
        check_chat(&refresh.chat)?;
        Ok(refresh)
    }
}

impl PhoneRequest for ChangeChatSetting {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let change: Self = parse_about_chat(body)?;
        check_chat(&change.chat)?;
        check_key("key", &change.key)?;
        match &change.action {
            ChatSettingAction::Fast { .. }
            | ChatSettingAction::Ultracode { .. }
            | ChatSettingAction::Engine { .. } => {}
            ChatSettingAction::OutputStyle { name } => {
                check_line("name", name, MAX_STYLE_NAME_CHARS)?;
            }
            ChatSettingAction::ReconnectMcp { server } => {
                check_line("server", server, MAX_MCP_SERVER_CHARS)?;
            }
            ChatSettingAction::Tier { tier } => {
                require_codex(granted)?;
                tier.as_deref()
                    .map_or(Ok(()), |tier| check_line("tier", tier, MAX_ID_CHARS))?;
            }
        }
        Ok(change)
    }
}

impl PhoneRequest for StopChatTask {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let stop: Self = parse_about_chat(body)?;
        check_chat(&stop.chat)?;
        check_line("task", &stop.task, MAX_ID_CHARS)?;
        check_key("key", &stop.key)?;
        Ok(stop)
    }
}

impl PhoneRequest for ChatFilesQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse_about_chat(body)?;
        check_chat(&query.chat)?;
        if query.query.chars().count() > MAX_FILES_QUERY_CHARS {
            return Err(ApiError::too_large("query", MAX_FILES_QUERY_CHARS).into());
        }
        check(!query.query.chars().any(char::is_control), "query")?;
        Ok(query)
    }
}

impl PhoneRequest for BranchChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let branch: Self = parse_about_chat(body)?;
        check_chat(&branch.chat)?;
        check_key("key", &branch.key)?;
        match (branch.kind, &branch.from) {
            (BranchKind::Rewind | BranchKind::Fork, Some(from)) => {
                check_line("from", from, MAX_ID_CHARS)?;
            }
            (BranchKind::Duplicate, None) => {}
            _ => return Err(ApiError::invalid("from").into()),
        }
        Ok(branch)
    }
}

impl PhoneRequest for EndChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let end: Self = parse_about_chat(body)?;
        check_chat(&end.chat)?;
        check_key("key", &end.key)?;
        Ok(end)
    }
}

impl PhoneRequest for ListWorktrees {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let list: Self = parse(body)?;
        check_project(&list.project)?;
        Ok(list)
    }
}

impl PhoneRequest for WorktreeStatusQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        check_key("worktree", &query.worktree)?;
        Ok(query)
    }
}

impl PhoneRequest for RemoveWorktree {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let remove: Self = parse(body)?;
        check_key("worktree", &remove.worktree)?;
        check_key("key", &remove.key)?;
        check(remove.confirm, "confirm")?;
        Ok(remove)
    }
}
