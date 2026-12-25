use cm_chat_proto::{InstanceId, ModelChoice, PermissionModeId, Provider};
use serde::{Deserialize, Serialize};

use super::capability::PhoneCapabilities;
use super::needs::{mode_capabilities, mode_needs_full_access};

/// `account.options`: what a new conversation of `account` may be started with, before any of
/// its conversations has been opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountOptionsQuery {
    pub account: InstanceId,
    /// Whom the conversation would be with; absent as in `chat.start`. Only to a computer that
    /// gave `codex`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
}

/// The models and modes a new conversation of the account offers, in the order to show them.
/// What a conversation offers once it runs is in its own controls.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountOptions {
    #[serde(default)]
    pub models: Vec<ModelChoice>,
    /// The model a conversation starts with when `chat.start` names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub modes: Vec<ModeChoice>,
    /// The mode a conversation starts in when `chat.start` names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionModeId>,
}

/// A permission mode to offer. The dispatcher sets `is_dangerous` and `is_allowed` itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeChoice {
    pub id: PermissionModeId,
    /// Its name, in the phone's language when the computer knows it.
    pub label: String,
    /// Claude runs commands without asking in it, so only a phone with full access may choose
    /// it ([`mode_needs_full_access`](super::mode_needs_full_access)). `acceptEdits` is not.
    #[serde(default)]
    pub is_dangerous: bool,
    /// This phone's switches let it start in it or switch to it; show it as not selectable when
    /// not.
    #[serde(default)]
    pub is_allowed: bool,
}

impl ModeChoice {
    pub fn new(id: PermissionModeId, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            is_dangerous: mode_needs_full_access(id),
            is_allowed: false,
        }
    }
}

impl AccountOptions {
    /// As this phone is told of them: modes this version cannot name are left out, and each
    /// other one says whether it is dangerous and whether this phone may choose it, whatever the
    /// computer said.
    pub(crate) fn for_phone(mut self, granted: &PhoneCapabilities) -> Self {
        self.modes
            .retain(|mode| mode.id != PermissionModeId::Unknown);
        for mode in &mut self.modes {
            mode.is_dangerous = mode_needs_full_access(mode.id);
            mode.is_allowed = granted.missing(mode_capabilities(Some(mode.id))).is_none();
        }
        if self.mode == Some(PermissionModeId::Unknown) {
            self.mode = None;
        }
        self
    }
}
