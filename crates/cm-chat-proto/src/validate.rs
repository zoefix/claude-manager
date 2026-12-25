//! What a viewer's request is checked for beyond its type (`protocol.md`, 指令 and 安全).

use serde_json::Value;

use crate::card::{CardAnswer, PermissionDecision, PlanDecision};
use crate::command::{ChatAction, ChatCommand, StartChat, WorktreeStart};
use crate::desktop::DesktopWorktreeBase;
use crate::event::{CloseChat, OpenChat};
use crate::id::{ChatRef, is_session_id};
use crate::limits;
use crate::list::{ChatImageQuery, ChatItemsQuery, ChatListQuery, ItemTextQuery, MarkChatSeen};
use crate::provider::Provider;
use crate::request::{RequestError, ViewerRequest};
use crate::shape;
use crate::status::PermissionModeId;
use crate::version::ChatHello;

pub(crate) const MAX_ID_CHARS: usize = 256;
const MAX_CURSOR_CHARS: usize = 1024;
const MAX_FOLDER_CHARS: usize = 4096;
const MAX_MODEL_CHARS: usize = 100;
const MAX_LEVEL_CHARS: usize = 20;
const MAX_WORKTREE_CHARS: usize = 64;

pub(crate) fn check_length(
    field: &'static str,
    text: &str,
    limit: usize,
) -> Result<(), RequestError> {
    if text.chars().count() > limit {
        Err(RequestError::TooLong { field, limit })
    } else {
        Ok(())
    }
}

/// A single-line value: present, bounded, and free of control characters.
pub(crate) fn check_line(
    field: &'static str,
    text: &str,
    limit: usize,
) -> Result<(), RequestError> {
    if text.is_empty() {
        return Err(RequestError::Invalid(field));
    }
    check_length(field, text, limit)?;
    if text.chars().any(char::is_control) {
        return Err(RequestError::ControlCharacter(field));
    }
    Ok(())
}

/// The person's words: line breaks and tabs, and no other control character, since they may be
/// typed into the CLI's terminal.
pub(crate) fn check_text(
    field: &'static str,
    text: &str,
    limit: usize,
) -> Result<(), RequestError> {
    check_length(field, text, limit)?;
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(RequestError::ControlCharacter(field));
    }
    Ok(())
}

pub(crate) fn check_key(key: &str) -> Result<(), RequestError> {
    if limits::is_valid_key(key) {
        Ok(())
    } else {
        Err(RequestError::Invalid("key"))
    }
}

pub(crate) fn check_chat(chat: &ChatRef) -> Result<(), RequestError> {
    if is_session_id(&chat.session) {
        Ok(())
    } else {
        Err(RequestError::Invalid("chat.session"))
    }
}

fn check_mode(field: &'static str, mode: PermissionModeId) -> Result<(), RequestError> {
    if mode == PermissionModeId::Unknown {
        Err(RequestError::Unsupported(field))
    } else {
        Ok(())
    }
}

/// A mode to go over to: never `dontAsk`, which no key of the CLI's leads back to.
fn check_next_mode(field: &'static str, mode: PermissionModeId) -> Result<(), RequestError> {
    if mode == PermissionModeId::DontAsk {
        Err(RequestError::Unsupported(field))
    } else {
        check_mode(field, mode)
    }
}

fn check_images(images: &[String]) -> Result<(), RequestError> {
    if images.len() > limits::MAX_IMAGES {
        return Err(RequestError::TooLong {
            field: "images",
            limit: limits::MAX_IMAGES,
        });
    }
    if images.iter().all(|id| limits::is_valid_key(id)) {
        Ok(())
    } else {
        Err(RequestError::Invalid("images"))
    }
}

fn check_message(text: &str, images: &[String]) -> Result<(), RequestError> {
    check_images(images)?;
    if text.trim().is_empty() && images.is_empty() {
        return Err(RequestError::Invalid("text"));
    }
    check_text("text", text, limits::MAX_SEND_CHARS)
}

/// An alias or a full id as the CLI's `/model` takes one: `[A-Za-z0-9][A-Za-z0-9._:[\]-]*`.
fn check_model(model: &str) -> Result<(), RequestError> {
    let mut chars = model.chars();
    let is_sound = chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._:[]-".contains(c))
        && model.len() <= MAX_MODEL_CHARS;
    if is_sound {
        Ok(())
    } else {
        Err(RequestError::Invalid("model"))
    }
}

/// Whether `level` is built as the CLI names an effort: `[a-z][a-z0-9_-]{0,19}`, one this app
/// may not know yet. Never read as an option.
pub fn is_level_name(level: &str) -> bool {
    level.len() <= MAX_LEVEL_CHARS
        && level.starts_with(|c: char| c.is_ascii_lowercase())
        && level
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

/// A level's name; whether the session offers it is the daemon's to check.
fn check_level(level: &str) -> Result<(), RequestError> {
    if is_level_name(level) {
        Ok(())
    } else {
        Err(RequestError::Invalid("effort"))
    }
}

fn check_worktree(field: &'static str, name: &str) -> Result<(), RequestError> {
    let mut chars = name.chars();
    let is_sound = chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && name.len() <= MAX_WORKTREE_CHARS;
    if is_sound {
        Ok(())
    } else {
        Err(RequestError::Invalid(field))
    }
}

/// A worktree that is there already has a name, and a base handed to the CLI is named.
fn check_worktree_start(start: &WorktreeStart) -> Result<(), RequestError> {
    match &start.name {
        Some(name) => check_worktree("worktreeStart.name", name)?,
        None if start.is_existing => return Err(RequestError::Invalid("worktreeStart.isExisting")),
        None => {}
    }
    match start.base {
        Some(DesktopWorktreeBase::Unknown) => Err(RequestError::Unsupported("worktreeStart.base")),
        None if start.sets_base => Err(RequestError::Invalid("worktreeStart.setsBase")),
        _ => Ok(()),
    }
}

fn check_limit(limit: Option<u32>, max: u32) -> Result<(), RequestError> {
    match limit {
        Some(limit) if limit == 0 || limit > max => Err(RequestError::Invalid("limit")),
        _ => Ok(()),
    }
}

fn check_answer(answer: &CardAnswer) -> Result<(), RequestError> {
    match answer {
        CardAnswer::Permission {
            decision,
            option,
            note,
        } => {
            if *decision == PermissionDecision::Unknown {
                return Err(RequestError::Unsupported("answer.decision"));
            }
            if option.is_some() && *decision != PermissionDecision::Allow {
                return Err(RequestError::Invalid("answer.option"));
            }
            note.as_deref().map_or(Ok(()), |note| {
                check_text("answer.note", note, limits::MAX_NOTE_CHARS)
            })
        }
        CardAnswer::Question {
            is_skipped: true,
            answers,
        } => {
            if answers.is_empty() {
                Ok(())
            } else {
                Err(RequestError::Invalid("answer.answers"))
            }
        }
        CardAnswer::Question { answers, .. } => {
            if answers.is_empty() || answers.len() > limits::MAX_QUESTIONS {
                return Err(RequestError::Invalid("answer.answers"));
            }
            for given in answers {
                if given.labels.is_empty() && given.other.as_deref().is_none_or(str::is_empty) {
                    return Err(RequestError::Invalid("answer.answers"));
                }
                for label in &given.labels {
                    check_line("answer.labels", label, limits::MAX_OTHER_CHARS)?;
                }
                if let Some(other) = &given.other {
                    check_text("answer.other", other, limits::MAX_OTHER_CHARS)?;
                }
            }
            Ok(())
        }
        CardAnswer::Plan { decision } => match decision {
            // Full access is never chosen on the way out of a plan: it has no confirmation here.
            PlanDecision::Approve { then } if *then == PermissionModeId::Bypass => {
                Err(RequestError::Unconfirmed)
            }
            PlanDecision::Approve { then } => check_next_mode("answer.then", *then),
            PlanDecision::KeepPlanning { note } => {
                check_text("answer.note", note, limits::MAX_NOTE_CHARS)
            }
            PlanDecision::Unknown => Err(RequestError::Unsupported("answer.decision")),
        },
        CardAnswer::SubSession { .. } | CardAnswer::Terminal => Ok(()),
        CardAnswer::Unknown => Err(RequestError::Unsupported("answer")),
    }
}

fn check_action(action: &ChatAction) -> Result<(), RequestError> {
    match action {
        ChatAction::Send { text, images, .. } => check_message(text, images),
        ChatAction::Stop | ChatAction::Retry => Ok(()),
        ChatAction::Answer { card, answer } => {
            check_line("card", card, MAX_ID_CHARS)?;
            check_answer(answer)
        }
        ChatAction::SetMode {
            mode,
            confirm_dangerous,
        } => {
            check_next_mode("mode", *mode)?;
            if *mode == PermissionModeId::Bypass && !confirm_dangerous {
                return Err(RequestError::Unconfirmed);
            }
            Ok(())
        }
        ChatAction::SetModel { model } => check_model(model),
        ChatAction::SetEffort { level } => check_level(level),
        ChatAction::Unqueue { entry, .. } => check_line("entry", entry, MAX_ID_CHARS),
    }
}

impl ViewerRequest for ChatHello {
    fn check_shape(_: &Value) -> Result<(), serde_json::Error> {
        Ok(())
    }
    fn validate(&self) -> Result<(), RequestError> {
        Ok(())
    }
}

impl ViewerRequest for ChatCommand {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::command(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        check_key(&self.key)?;
        if let Some(viewer) = &self.viewer {
            check_line("viewer", viewer, MAX_ID_CHARS)?;
        }
        check_action(&self.action)
    }
}

fn check_session(field: &'static str, session: &str) -> Result<(), RequestError> {
    if is_session_id(session) {
        Ok(())
    } else {
        Err(RequestError::Invalid(field))
    }
}

/// What only the desktop's tab gives a start: none of it may make the first message optional
/// elsewhere.
fn check_tab(start: &StartChat) -> Result<(), RequestError> {
    if let Some(host) = &start.host {
        check_line("host", host, MAX_ID_CHARS)?;
    }
    if let Some(resume) = &start.resume {
        check_session("resume.session", &resume.session)?;
    }
    if let Some(parent) = &start.parent {
        check_session("parent", parent)?;
    }
    if let Some(worktree) = &start.worktree_start {
        if start.worktree.is_some() {
            return Err(RequestError::Invalid("worktreeStart"));
        }
        check_worktree_start(worktree)?;
    }
    match start.size {
        Some(size) if size.cols == 0 || size.rows == 0 => Err(RequestError::Invalid("size")),
        _ => Ok(()),
    }
}

impl ViewerRequest for StartChat {
    fn check_shape(_: &Value) -> Result<(), serde_json::Error> {
        Ok(())
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_line("folder", &self.folder, MAX_FOLDER_CHARS)?;
        check_key(&self.key)?;
        check_tab(self)?;
        if self.host.is_some() {
            // A tab opens before its first message is written.
            check_images(&self.images)?;
            check_text("text", &self.text, limits::MAX_SEND_CHARS)?;
        } else {
            check_message(&self.text, &self.images)?;
        }
        match self.mode {
            Some(PermissionModeId::Bypass) if !self.confirm_dangerous => {
                return Err(RequestError::Unconfirmed);
            }
            Some(mode) => check_mode("mode", mode)?,
            None => {}
        }
        if self.provider == Some(Provider::Unknown) {
            return Err(RequestError::Unsupported("provider"));
        }
        self.model.as_deref().map_or(Ok(()), check_model)?;
        self.effort.as_deref().map_or(Ok(()), check_level)?;
        self.worktree
            .as_deref()
            .map_or(Ok(()), |name| check_worktree("worktree", name))
    }
}

impl ViewerRequest for OpenChat {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        self.epoch
            .as_deref()
            .map_or(Ok(()), |epoch| check_line("epoch", epoch, MAX_ID_CHARS))
    }
}

impl ViewerRequest for MarkChatSeen {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)
    }
}

impl ViewerRequest for CloseChat {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)
    }
}

impl ViewerRequest for ChatListQuery {
    fn check_shape(_: &Value) -> Result<(), serde_json::Error> {
        Ok(())
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_limit(self.limit, limits::MAX_LIST_PAGE)?;
        self.cursor.as_deref().map_or(Ok(()), |cursor| {
            check_line("cursor", cursor, MAX_CURSOR_CHARS)
        })
    }
}

impl ViewerRequest for ChatItemsQuery {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        check_limit(self.limit, limits::MAX_PAGE_ITEMS)?;
        check_line("cursor", &self.cursor, MAX_CURSOR_CHARS)
    }
}

impl ViewerRequest for ItemTextQuery {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        check_line("item", &self.item, MAX_ID_CHARS)
    }
}

impl ViewerRequest for ChatImageQuery {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        check_line("image", &self.image, MAX_ID_CHARS)
    }
}
