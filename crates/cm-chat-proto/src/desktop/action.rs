//! What the desktop asks of a conversation beyond `chat.command`, and what Claude asks of the
//! app itself.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::engine::ClaudeEngine;
use crate::id::ChatRef;
use crate::limits;
use crate::request::{RequestError, ViewerRequest};
use crate::shape;
use crate::validate::{MAX_ID_CHARS, check_chat, check_key, check_line, check_text};
use crate::version::Capability;

const MAX_STYLE_CHARS: usize = 100;
const MAX_TIER_CHARS: usize = 32;
const MAX_SERVER_CHARS: usize = 200;

/// `chat.desktopCommand`: like a [`crate::ChatCommand`], once per `key`; answered with nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatDesktopCommand {
    pub chat: ChatRef,
    pub key: String,
    pub action: DesktopAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DesktopAction {
    SetUltracode {
        is_on: bool,
    },
    SetFast {
        is_on: bool,
    },
    /// The speed the next message goes at: one of `DesktopModes::tiers`, or
    /// [`crate::STANDARD_TIER`].
    SetTier {
        tier: String,
    },
    SetOutputStyle {
        name: String,
    },
    /// Stops a background task, by its `id` in the task panel.
    StopTask {
        task: String,
    },
    /// What waits in the queue goes as [`crate::SendWhen::NextStep`] has it, where the CLI can.
    TellNow,
    /// Runs the CLI's own `/mcp reconnect` for a server the session knows, or `all`.
    ReconnectMcp {
        server: String,
    },
    /// Closes the CLI's own menu that holds the terminal's keys (`ChatNeed::Terminal` with
    /// reason `menu`) with Esc, and sends again the message it turned away. Refused while a
    /// card, a question or a confirmation waits there, where Esc would deny or cancel it.
    CloseMenu,
    /// Goes on with another sign-in: `claude` starts again in the same session once the turn
    /// that runs is over. Without an engine it follows the account's setting again. Refused
    /// with the start's own codes (`engine_not_authorized`, …), changing nothing.
    SetEngine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        engine: Option<ClaudeEngine>,
    },
    /// Asks the session again for one part of [`super::ChatDesktop`].
    Refresh {
        what: DesktopRefresh,
    },
    /// The app's answer to a [`ChatAppRequest`], as its sub-session rules made it.
    AnswerAppRequest {
        request: String,
        decision: AppRequestDecision,
        /// What the app says, for Claude to read: the sub-sessions, a started one's id.
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))]
        answers: Map<String, Value>,
        /// Words for Claude to read, such as why not.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        message: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopRefresh {
    Usage,
    Context,
    Mcp,
    Commands,
    Modes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AppRequestDecision {
    Allow,
    Deny,
}

/// Something Claude asks the app rather than the person: about its sub-sessions, or to start
/// one (whose card the desktop draws itself). The daemon keeps every one not yet answered and
/// gives them all to a desktop that starts watching; none is a card in the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatAppRequest {
    pub id: String,
    pub kind: AppRequestKind,
    /// What the plugin was given, as the bridge checked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub input: Option<Value>,
    /// The CLI took it back, as when its turn was stopped: drop it and answer nothing. The same
    /// `id` comes again with this set.
    #[serde(default)]
    pub is_withdrawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AppRequestKind {
    /// The conversation's sub-sessions, and its group's notes folder.
    Sessions,
    /// A message for one of its sub-sessions.
    SessionMessage,
    /// The model, the effort or both that its sub-sessions go on with.
    SessionModel,
    /// Claude wants to start a sub-session.
    StartSession,
    #[serde(other)]
    Unknown,
}

fn require(granted: &[Capability], capability: Capability) -> Result<(), RequestError> {
    if granted.contains(&capability) {
        Ok(())
    } else {
        Err(RequestError::Unsupported("desktop"))
    }
}

impl ChatDesktopCommand {
    /// Only the desktop gets the capabilities these need.
    pub fn check_rights(&self, granted: &[Capability]) -> Result<(), RequestError> {
        match self.action {
            DesktopAction::StopTask { .. } => require(granted, Capability::Tasks),
            DesktopAction::AnswerAppRequest { .. } => require(granted, Capability::SubSessions),
            _ => require(granted, Capability::DesktopControls),
        }
    }
}

fn check_action(action: &DesktopAction) -> Result<(), RequestError> {
    match action {
        DesktopAction::SetUltracode { .. }
        | DesktopAction::SetFast { .. }
        | DesktopAction::Refresh { .. }
        | DesktopAction::SetEngine { .. }
        | DesktopAction::TellNow
        | DesktopAction::CloseMenu => Ok(()),
        DesktopAction::SetTier { tier } => check_line("tier", tier, MAX_TIER_CHARS),
        DesktopAction::SetOutputStyle { name } => check_line("name", name, MAX_STYLE_CHARS),
        DesktopAction::StopTask { task } => check_line("task", task, MAX_ID_CHARS),
        DesktopAction::ReconnectMcp { server } => check_line("server", server, MAX_SERVER_CHARS),
        DesktopAction::AnswerAppRequest {
            request,
            answers,
            message,
            ..
        } => {
            check_line("request", request, MAX_ID_CHARS)?;
            let size = limits::encoded_len(answers).map_err(RequestError::Malformed)?;
            if size > limits::MAX_APP_ANSWER_BYTES {
                return Err(RequestError::TooLong {
                    field: "answers",
                    limit: limits::MAX_APP_ANSWER_BYTES,
                });
            }
            message.as_deref().map_or(Ok(()), |message| {
                check_text("message", message, limits::MAX_APP_MESSAGE_CHARS)
            })
        }
    }
}

impl ViewerRequest for ChatDesktopCommand {
    fn check_shape(value: &Value) -> Result<(), serde_json::Error> {
        shape::chat_ref(value)
    }
    fn validate(&self) -> Result<(), RequestError> {
        check_chat(&self.chat)?;
        check_key(&self.key)?;
        check_action(&self.action)
    }
}
