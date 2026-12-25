//! How the computer reads each of a phone's requests about the list: strictly, and only as far as
//! a phone may go. Whether a project or a conversation is the account's it checks itself.

use cm_chat_proto::limits::is_valid_key;
use cm_chat_proto::{ChatRef, PermissionModeId, StartChat, ViewerRequest, is_session_id};

use super::act::{DeleteChat, MoveProject, PinChat, RenameChat, ResetProjectOrder, StartInProject};
use super::read::{GetList, ListPathQuery, ListRowsQuery};
use super::watch::{UnwatchList, WatchList};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::codex::check_provider;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    MAX_CONVERSATION_TITLE_CHARS, MAX_LIST_CONVERSATIONS, MAX_LIST_ROWS, MAX_LIST_ROWS_PAGE,
    MAX_RENAME_BYTES,
};
use crate::api::validate::check_start_worktree;

fn check(holds: bool, field: &str) -> Result<(), ApiError> {
    if holds {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

/// A project's id as the computer makes it: `j` and 24 lower-case hex digits.
pub(crate) fn check_project(id: &str) -> Result<(), ApiError> {
    let bytes = id.as_bytes();
    let is_id = bytes.len() == 25
        && bytes.first() == Some(&b'j')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte));
    check(is_id, "project")
}

fn check_chat(chat: &ChatRef) -> Result<(), ApiError> {
    check(is_session_id(&chat.session), "chat.session")
}

impl PhoneRequest for GetList {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let get: Self = parse(body)?;
        check(get.rows.is_none_or(|rows| rows <= MAX_LIST_ROWS), "rows")?;
        check(get.after.as_deref().is_none_or(is_valid_key), "after")?;
        Ok(get)
    }
}

impl PhoneRequest for ListRowsQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        check_project(&query.project)?;
        let is_limit = query
            .limit
            .is_none_or(|limit| (1..=MAX_LIST_ROWS_PAGE).contains(&limit));
        check(is_limit, "limit")?;
        check(query.offset <= MAX_LIST_CONVERSATIONS, "offset")?;
        Ok(query)
    }
}

impl PhoneRequest for ListPathQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        match (&query.project, &query.session) {
            (Some(project), None) => check_project(project)?,
            (None, Some(session)) => check(is_session_id(session), "session")?,
            _ => return Err(ApiError::invalid("project").into()),
        }
        Ok(query)
    }
}

impl PhoneRequest for WatchList {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for UnwatchList {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for RenameChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let rename: Self = parse(body)?;
        check_chat(&rename.chat)?;
        if rename.title.len() > MAX_RENAME_BYTES {
            return Err(ApiError::too_large("title", MAX_RENAME_BYTES).into());
        }
        let title = rename.title.trim();
        if title.chars().count() > MAX_CONVERSATION_TITLE_CHARS {
            return Err(ApiError::too_large("title", MAX_CONVERSATION_TITLE_CHARS).into());
        }
        check(!title.chars().any(char::is_control), "title")?;
        Ok(rename)
    }
}

impl PhoneRequest for PinChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let pin: Self = parse(body)?;
        check_chat(&pin.chat)?;
        Ok(pin)
    }
}

impl PhoneRequest for MoveProject {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let moved: Self = parse(body)?;
        check_project(&moved.project)?;
        Ok(moved)
    }
}

impl PhoneRequest for ResetProjectOrder {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for DeleteChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let delete: Self = parse(body)?;
        check_chat(&delete.chat)?;
        check(delete.confirm, "confirm")?;
        Ok(delete)
    }
}

impl PhoneRequest for StartInProject {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let start: Self = parse(body)?;
        check_project(&start.project)?;
        if start.mode == Some(PermissionModeId::Bypass) && !start.confirm_dangerous {
            return Err(ApiError::invalid("confirmDangerous").into());
        }
        check_start_worktree(start.worktree.as_ref(), granted)?;
        check_provider(start.provider, granted)?;
        // The chat contract checks the rest, as for `chat.start`.
        let probe: StartChat = start.clone().into_start_chat(start.project.clone());
        probe.validate().map_err(DecodeError::Chat)?;
        probe
            .check_rights(&granted.chat_rights())
            .map_err(DecodeError::Chat)?;
        Ok(start)
    }
}
