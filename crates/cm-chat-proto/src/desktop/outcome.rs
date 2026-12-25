//! What became of the desktop's commands that wait on the CLI's answer: `chat.desktopCommand`
//! answers at once, and the CLI's word comes later, here.

use serde::{Deserialize, Serialize};

/// One command's outcome, by the key it was sent with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopOutcome {
    pub key: String,
    pub action: DesktopOutcomeAction,
    pub result: DesktopOutcomeResult,
    /// The CLI's own sentence for why not, when it gave one: at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
}

/// Which kind of command it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopOutcomeAction {
    SetUltracode,
    SetFast,
    SetTier,
    SetOutputStyle,
    StopTask,
    ReconnectMcp,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DesktopOutcomeResult {
    Done,
    /// The CLI did not answer in time; it may still act on it once idle.
    Unconfirmed,
    Failed,
    #[serde(other)]
    Unknown,
}
