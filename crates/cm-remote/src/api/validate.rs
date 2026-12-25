//! How the computer reads each of a phone's requests: strictly, and only as far as a phone may
//! go. The chat contract's own requests go through its checks first.

use cm_chat_proto::limits::{base64_len, is_valid_key};
use cm_chat_proto::{
    Capability, CardAnswer, ChatAction, ChatCommand, ChatImageQuery, ChatItemsQuery, ChatListQuery,
    ChatRef, CloseChat, ImageType, ItemTextQuery, MarkChatSeen, OpenChat, PermissionModeId,
    StartChat, ViewerRequest, is_session_id,
};
use serde_json::Value;

use super::avatar::AccountAvatarQuery;
use super::chat::check_new_worktree;
use super::codec::{DecodeError, PhoneRequest, parse, parse_chat};
use super::codex::check_provider;
use super::command::PhoneCommand;
use super::computer::{GetComputer, PhoneFeature, StartAccount, WatchComputer};
use super::conversation::{Forget, ListFolders, ResumeConversation, StartConversation, Visible};
use super::crew;
use super::error::ApiError;
use super::granted::Granted;
use super::limits::{
    IMAGE_PART_BYTES, ITEMS_PAGE, LIST_PAGE, MAX_AVATAR_VERSION_LEN, MAX_IMAGE_BYTES,
    MAX_LANGUAGE_LEN,
};
use super::notification::{NotificationKind, NotificationPrefs};
use super::options::AccountOptionsQuery;
use super::seen::SeenDigest;
use super::upload::{BeginImage, CancelImage, FinishImage, ImagePart};

const HASH_LEN: usize = 64;

fn check_key(field: &str, key: &str) -> Result<(), ApiError> {
    if is_valid_key(key) {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

fn check_limit(limit: Option<u32>, max: u32) -> Result<(), ApiError> {
    match limit {
        Some(limit) if limit > max => Err(ApiError::invalid("limit")),
        _ => Ok(()),
    }
}

/// A conversation named inside a request, which the chat contract's own reading does not reach.
fn check_chat_shape(value: &Value) -> Result<(), ApiError> {
    let Some(chat) = value.get("chat").and_then(Value::as_object) else {
        return Ok(());
    };
    if chat.keys().all(|key| key == "instance" || key == "session") {
        Ok(())
    } else {
        Err(ApiError::invalid("chat"))
    }
}

fn check_chat(chat: &ChatRef) -> Result<(), ApiError> {
    if is_session_id(&chat.session) {
        Ok(())
    } else {
        Err(ApiError::invalid("chat.session"))
    }
}

fn require(granted: &Granted, capability: Capability, what: &str) -> Result<(), ApiError> {
    if granted.has(capability) {
        Ok(())
    } else {
        Err(ApiError::unsupported(what))
    }
}

/// What a phone may ask of a conversation only once `computer.get` gave it the capability, and
/// what only the computer's own desktop may. Every action and answer is named, so that one the
/// chat contract adds is decided here.
fn check_phone_action(action: &ChatAction, granted: &Granted) -> Result<(), ApiError> {
    match action {
        ChatAction::SetEffort { .. } => require(granted, Capability::Effort, "setEffort"),
        ChatAction::Retry => require(granted, Capability::Retry, "retry"),
        ChatAction::Answer {
            answer: CardAnswer::SubSession { .. },
            ..
        } => require(granted, Capability::SubSessions, "subSession"),
        // Moving a card to the terminal leaves it to be answered there, with keys.
        ChatAction::Answer {
            answer: CardAnswer::Terminal,
            ..
        } if granted.has_feature(PhoneFeature::ChatTerminal) => Ok(()),
        ChatAction::Answer {
            answer: CardAnswer::Terminal,
            ..
        } => Err(ApiError::unsupported("terminal")),
        // Any queued message may come back, whoever sent it: the same person sends from each.
        ChatAction::Unqueue { .. }
        | ChatAction::Send { .. }
        | ChatAction::Stop
        | ChatAction::SetMode { .. }
        | ChatAction::SetModel { .. }
        | ChatAction::Answer {
            answer:
                CardAnswer::Permission { .. }
                | CardAnswer::Question { .. }
                | CardAnswer::Plan { .. }
                | CardAnswer::Unknown,
            ..
        } => Ok(()),
    }
}

impl PhoneRequest for GetComputer {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for WatchComputer {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for Forget {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for StartAccount {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for ListFolders {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse(body)
    }
}

impl PhoneRequest for AccountOptionsQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        check_provider(query.provider, granted)?;
        Ok(query)
    }
}

impl PhoneRequest for AccountAvatarQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        let is_version = |version: &str| {
            (1..=MAX_AVATAR_VERSION_LEN).contains(&version.len())
                && version.bytes().all(|byte| byte.is_ascii_alphanumeric())
        };
        if query
            .version
            .as_deref()
            .is_some_and(|version| !is_version(version))
        {
            return Err(ApiError::invalid("version").into());
        }
        Ok(query)
    }
}

impl PhoneRequest for ChatListQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse_chat(body)?;
        check_limit(query.limit, LIST_PAGE)?;
        Ok(query)
    }
}

impl PhoneRequest for OpenChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse_chat(body)
    }
}

impl PhoneRequest for CloseChat {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse_chat(body)
    }
}

impl PhoneRequest for ChatItemsQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let query: Self = parse_chat(body)?;
        check_limit(query.limit, ITEMS_PAGE)?;
        Ok(query)
    }
}

impl PhoneRequest for ItemTextQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse_chat(body)
    }
}

impl PhoneRequest for ChatImageQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse_chat(body)
    }
}

/// The chat contract's command beside this contract's `seen`: `seen` is taken off first, then the
/// rest goes through the contract's own strict reading.
impl PhoneRequest for PhoneCommand {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let mut value: Value = parse(body)?;
        let seen = match value
            .as_object_mut()
            .and_then(|fields| fields.remove("seen"))
        {
            None => None,
            Some(Value::String(text)) => {
                Some(SeenDigest::parse(&text).ok_or_else(|| ApiError::invalid("seen"))?)
            }
            Some(_) => return Err(ApiError::invalid("seen").into()),
        };
        let rest = serde_json::to_vec(&value).map_err(DecodeError::Malformed)?;
        let command: ChatCommand = parse_chat(&rest)?;
        check_phone_action(&command.action, granted)?;
        // Slash commands and skipping a question card need what the session was given. The
        // chat contract lets only a terminal's own viewer move a card to the terminal: a phone
        // given the terminal may too, as long as it names no viewer.
        let mut rights = granted.chat_rights();
        let is_to_terminal = matches!(
            command.action,
            ChatAction::Answer {
                answer: CardAnswer::Terminal,
                ..
            }
        );
        if is_to_terminal && command.viewer.is_none() {
            rights.push(Capability::Terminal);
        }
        command.check_rights(&rights).map_err(DecodeError::Chat)?;
        if seen.is_some() && !matches!(command.action, ChatAction::Answer { .. }) {
            return Err(ApiError::invalid("seen").into());
        }
        Ok(PhoneCommand { command, seen })
    }
}

impl PhoneRequest for MarkChatSeen {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        parse_chat(body)
    }
}

/// A new conversation's worktree, which only a session given `worktreeStart` may ask for.
pub(crate) fn check_start_worktree(
    worktree: Option<&super::chat::NewWorktree>,
    granted: &Granted,
) -> Result<(), ApiError> {
    let Some(worktree) = worktree else {
        return Ok(());
    };
    require(granted, Capability::WorktreeStart, "worktreeStart")?;
    check_new_worktree(worktree)
}

impl PhoneRequest for StartConversation {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let start: Self = parse(body)?;
        check_key("folder", &start.folder)?;
        if start.mode == Some(PermissionModeId::Bypass) && !start.confirm_dangerous {
            return Err(ApiError::invalid("confirmDangerous").into());
        }
        check_start_worktree(start.worktree.as_ref(), granted)?;
        check_provider(start.provider, granted)?;
        // The chat contract checks the rest.
        let probe: StartChat = start.clone().into_start_chat(start.folder.clone());
        probe.validate().map_err(DecodeError::Chat)?;
        probe
            .check_rights(&granted.chat_rights())
            .map_err(DecodeError::Chat)?;
        Ok(start)
    }
}

impl PhoneRequest for ResumeConversation {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let resume: Self = parse(body)?;
        // The message is read as the chat contract reads one sent to a live conversation, the
        // conversation as any of its references; slash commands stay the desktop's.
        let probe = resume.clone().into_command(resume.chat.clone());
        let probe = serde_json::to_vec(&probe).map_err(DecodeError::Malformed)?;
        let probe: ChatCommand = parse_chat(&probe)?;
        probe
            .check_rights(&granted.chat_rights())
            .map_err(DecodeError::Chat)?;
        Ok(resume)
    }
}

impl PhoneRequest for BeginImage {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let begin: Self = parse(body)?;
        if begin.media_type == ImageType::Unknown {
            return Err(ApiError::unsupported("mediaType").into());
        }
        let bytes = usize::try_from(begin.bytes).unwrap_or(usize::MAX);
        if bytes > MAX_IMAGE_BYTES {
            return Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES).into());
        }
        if bytes == 0 {
            return Err(ApiError::invalid("bytes").into());
        }
        Ok(begin)
    }
}

impl PhoneRequest for ImagePart {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let part: Self = parse(body)?;
        check_key("upload", &part.upload)?;
        if part.data.len() > base64_len(IMAGE_PART_BYTES) {
            return Err(ApiError::too_large("data", IMAGE_PART_BYTES).into());
        }
        let is_hash = part.sha256.len() == HASH_LEN
            && part
                .sha256
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if !is_hash {
            return Err(ApiError::invalid("sha256").into());
        }
        Ok(part)
    }
}

impl PhoneRequest for FinishImage {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let finish: Self = parse(body)?;
        check_key("upload", &finish.upload)?;
        Ok(finish)
    }
}

impl PhoneRequest for CancelImage {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let cancel: Self = parse(body)?;
        check_key("upload", &cancel.upload)?;
        Ok(cancel)
    }
}

impl PhoneRequest for Visible {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let value: Value = parse(body)?;
        check_chat_shape(&value)?;
        let visible: Self = serde_json::from_value(value).map_err(DecodeError::Malformed)?;
        if let Some(chat) = &visible.chat {
            check_chat(chat)?;
        }
        visible.goal.as_deref().map_or(Ok(()), crew::check_goal)?;
        visible.task.as_deref().map_or(Ok(()), crew::check_task)?;
        Ok(visible)
    }
}

impl PhoneRequest for NotificationPrefs {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        let prefs: Self = parse(body)?;
        let is_tag = (1..=MAX_LANGUAGE_LEN).contains(&prefs.language.len())
            && prefs
                .language
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if !is_tag {
            return Err(ApiError::invalid("language").into());
        }
        let is_repeated = prefs
            .kinds
            .iter()
            .enumerate()
            .any(|(index, kind)| prefs.kinds[..index].contains(kind));
        if prefs.kinds.len() > NotificationKind::ALL.len() + NotificationKind::QUOTA.len()
            || is_repeated
        {
            return Err(ApiError::invalid("kinds").into());
        }
        Ok(prefs)
    }
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
