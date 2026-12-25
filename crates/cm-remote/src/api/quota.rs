//! An account's usage as the computer last heard it from the account's own Claude Code, or, for
//! its Codex, from OpenAI: each window's share used and when it resets, and what that comes to.
//! Nothing here is a guess: a window nobody reported is left out, and one none of whose windows
//! is known says so.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

/// From this share of the 5-hour window used, an account counts as nearly full. The same as the
/// computer's scheduler of delegated tasks.
pub const NEARLY_FULL_FIVE_HOUR_PERCENT: u8 = 90;
/// From this share of a weekly window used, an account counts as nearly full.
pub const NEARLY_FULL_WEEKLY_PERCENT: u8 = 95;
/// Longest window name Claude Code gives, such as `seven_day_opus`.
pub const MAX_QUOTA_KIND_LEN: usize = 48;
/// Windows one account reports at most.
pub const MAX_QUOTA_WINDOWS: usize = 8;

/// Codex's windows, as this contract names them: of up to a day, of up to a week, and of any
/// other length, or of none that was said.
pub const CODEX_FIVE_HOUR: &str = "codex_five_hour";
pub const CODEX_WEEKLY: &str = "codex_weekly";
pub const CODEX_OTHER: &str = "codex_other";
/// The limit a company or a workspace set for the one signed in to Codex: only ever `limited`,
/// with no share and nobody to say when it ends.
pub const CODEX_WORKSPACE: &str = "codex_workspace";

/// What an account's usage amounts to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuota {
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub state: QuotaState,
    /// The 5-hour window first, then the weekly one, then each model's weekly one. A window that
    /// was never reported, or reset since it was, is not here: show 「還沒讀到」 for it.
    #[serde(default)]
    pub windows: Vec<QuotaWindow>,
    /// With `nearlyFull` or `limited`: the window that decides it, by its `kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// With `limited`: when the account may work again, but for [`CODEX_WORKSPACE`]. With
    /// `nearlyFull`: when that window resets, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}

/// The whole of an account's usage, for the colour and the words beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaState {
    /// Room in every window that is known.
    Available,
    /// A window is past [`NEARLY_FULL_FIVE_HOUR_PERCENT`] or [`NEARLY_FULL_WEEKLY_PERCENT`].
    NearlyFull,
    /// A window's limit is reached: Claude refuses until `until`.
    Limited,
    /// No window is known: the account has not run since, or its Claude Code never said; or a
    /// state this version cannot name.
    #[default]
    #[serde(other)]
    Unknown,
}

/// One usage window as the account's Claude Code last reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    /// Claude Code's own name for it: `five_hour`, `seven_day`, `seven_day_opus`…; Codex's are
    /// [`CODEX_FIVE_HOUR`], [`CODEX_WEEKLY`], [`CODEX_OTHER`] and [`CODEX_WORKSPACE`]. 1 to
    /// [`MAX_QUOTA_KIND_LEN`] of `[a-z0-9_]`.
    pub kind: String,
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub span: QuotaSpan,
    /// With a model's weekly window, the model as Claude Code names it in `kind`, such as
    /// `opus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Share used, 0–100; absent when only "reached" or "not reached" was said. The share left
    /// is 100 less it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Timestamp>,
    /// The limit is reached: Claude, or Codex, refuses until it resets.
    #[serde(default)]
    pub is_limited: bool,
    /// When the computer heard it.
    pub observed_at: Timestamp,
}

/// How long a window lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaSpan {
    FiveHour,
    /// Every model's, or one model's when the window names one.
    Weekly,
    #[default]
    #[serde(other)]
    Unknown,
}

impl QuotaSpan {
    /// The span of the window `kind`; [`QuotaSpan::Unknown`] for what is not a subscription
    /// window, such as extra usage, and for a length of Codex's that is neither.
    pub fn of_kind(kind: &str) -> Self {
        if kind.starts_with("five_hour") || kind == CODEX_FIVE_HOUR {
            Self::FiveHour
        } else if kind.starts_with("seven_day") || kind == CODEX_WEEKLY {
            Self::Weekly
        } else {
            Self::Unknown
        }
    }

    /// The share used from which a window of this span counts as nearly full.
    pub fn nearly_full_percent(self) -> Option<u8> {
        match self {
            Self::FiveHour => Some(NEARLY_FULL_FIVE_HOUR_PERCENT),
            Self::Weekly => Some(NEARLY_FULL_WEEKLY_PERCENT),
            Self::Unknown => None,
        }
    }
}

/// The model a weekly window `kind` is for, such as `opus` in `seven_day_opus`.
pub fn quota_model(kind: &str) -> Option<String> {
    kind.strip_prefix("seven_day_")
        .filter(|model| !model.is_empty())
        .map(str::to_owned)
}

/// Whether `kind` is a window name this contract carries.
pub fn is_quota_kind(kind: &str) -> bool {
    (1..=MAX_QUOTA_KIND_LEN).contains(&kind.len())
        && kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}
