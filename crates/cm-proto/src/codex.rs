//! An account's Codex: whether it is installed, who is signed in, its models and its quota. All of
//! it is read from the official program itself. No message here carries a token, and a sign-in
//! page's address does not go into logs.

use cm_chat_proto::ModelChoice;
use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// An account's Codex as last seen; part of `InstanceStatus`, and kept while Linux is stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexStatus {
    pub setup: CodexSetup,
    /// The release in the account's Linux; absent until it was first read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    pub sign_in: CodexSignIn,
    /// A sign-in under way, or the last one that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub signing_in: Option<CodexSigningIn>,
}

/// How far Codex is in the account's Linux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CodexSetup {
    /// It is installed at the next start of Linux, or once what comes before it is done.
    Waiting,
    Installing {
        /// Of the download; absent while it is not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        percent: Option<u8>,
    },
    Ready,
    Failed {
        error: ApiError,
    },
    #[serde(other)]
    Unknown,
}

/// Who is signed in to Codex, as it said itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CodexSignIn {
    /// Not read yet.
    Unread,
    SignedOut,
    SignedIn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        email: Option<String>,
        /// The plan in OpenAI's own word, such as `plus`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        plan: Option<String>,
        /// With an API key, which names nobody.
        is_key: bool,
    },
    /// The account came from a copy, which the sign-in is never part of: somebody has to sign in
    /// once more. Codex itself only says that nobody is signed in.
    LeftBehind,
    /// OpenAI would not renew the sign-in: nothing works until someone signs in again.
    Ended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        email: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

/// A sign-in to Codex under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexSigningIn {
    pub way: CodexSignInWay,
    pub step: CodexSignInStep,
    pub started_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CodexSignInWay {
    /// On ChatGPT's page in the account's own browser, which goes back to Codex by itself.
    Browser,
    /// With a code typed on OpenAI's page, in any browser.
    DeviceCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CodexSignInStep {
    /// Linux starts, Codex starts, or the account's browser is installed first.
    Starting {
        is_preparing_browser: bool,
    },
    /// The page is open in the account's own browser.
    Waiting {
        /// What the person types there; for [`CodexSignInWay::DeviceCode`] alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        user_code: Option<String>,
        /// Where that code goes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        page: Option<String>,
    },
    Failed {
        error: ApiError,
    },
    #[serde(other)]
    Unknown,
}

/// `codex.models`: what the account's Codex offers, as last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexModels {
    pub instance: InstanceId,
    /// In Codex's order; empty before the first reading.
    pub models: Vec<ModelChoice>,
    /// The model Codex picks when a conversation names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_model: Option<String>,
    /// When Codex last said so; absent before the first reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
}

/// The usage windows of the ChatGPT account Codex is signed in with, as OpenAI last said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexQuota {
    pub windows: Vec<CodexQuotaWindow>,
    /// Nothing more goes until a window starts afresh.
    pub is_reached: bool,
    /// What is reached is what the company or the workspace allows, none of the windows: nobody
    /// says when that is over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_workspace_limit: bool,
    /// The plan in OpenAI's own word, such as `plus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexQuotaWindow {
    pub kind: CodexWindowKind,
    /// Share used, 0–100; a reached limit reads as 100.
    pub percent: u8,
    /// When the window starts afresh, if the reading said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<Timestamp>,
    /// How long the window is, if the reading said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub minutes: Option<u32>,
}

/// By its length: up to a day, up to a week, anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CodexWindowKind {
    FiveHour,
    Weekly,
    #[serde(other)]
    Other,
}

const DAY_MINUTES: u32 = 24 * 60;
const WEEK_MINUTES: u32 = 7 * DAY_MINUTES;

impl CodexWindowKind {
    /// What a window of `minutes` is; one whose length nobody said is neither.
    pub fn of(minutes: Option<u32>) -> Self {
        match minutes {
            Some(minutes) if minutes <= DAY_MINUTES => Self::FiveHour,
            Some(minutes) if minutes <= WEEK_MINUTES => Self::Weekly,
            _ => Self::Other,
        }
    }
}

/// `instance.addProvider`: one the account already has changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddProvider {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
}

/// `instance.removeProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveProvider {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
    /// Its conversations and settings in the account's Linux go too; else they stay there for
    /// when it is added again.
    #[serde(default)]
    pub deletes_records: bool,
}

/// `codex.signIn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignInToCodex {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub way: CodexSignInWay,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::error::ErrorCode;

    fn pins<T>(value: &T, wire: Value)
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        assert_eq!(serde_json::to_value(value).unwrap(), wire);
        assert_eq!(&serde_json::from_value::<T>(wire).unwrap(), value);
    }

    #[test]
    fn an_account_signing_in_says_what_the_page_asks_for() {
        pins(
            &CodexStatus {
                setup: CodexSetup::Ready,
                version: Some("0.189.0".into()),
                sign_in: CodexSignIn::SignedOut,
                signing_in: Some(CodexSigningIn {
                    way: CodexSignInWay::DeviceCode,
                    step: CodexSignInStep::Waiting {
                        user_code: Some("ABCD-EFGH".into()),
                        page: Some("https://auth.example.com/device".into()),
                    },
                    started_at: Timestamp::UNIX_EPOCH,
                }),
            },
            json!({
                "setup": {"kind": "ready"},
                "version": "0.189.0",
                "signIn": {"kind": "signedOut"},
                "signingIn": {
                    "way": "deviceCode",
                    "step": {
                        "kind": "waiting",
                        "userCode": "ABCD-EFGH",
                        "page": "https://auth.example.com/device",
                    },
                    "startedAt": "1970-01-01T00:00:00Z",
                },
            }),
        );
    }

    #[test]
    fn what_was_not_said_is_left_out() {
        pins(
            &CodexStatus {
                setup: CodexSetup::Installing { percent: None },
                version: None,
                sign_in: CodexSignIn::Unread,
                signing_in: None,
            },
            json!({"setup": {"kind": "installing"}, "signIn": {"kind": "unread"}}),
        );
        pins(
            &CodexSignIn::SignedIn {
                email: Some("zoe@example.com".into()),
                plan: Some("plus".into()),
                is_key: false,
            },
            json!({
                "kind": "signedIn", "email": "zoe@example.com", "plan": "plus", "isKey": false,
            }),
        );
        pins(
            &CodexSignIn::SignedIn {
                email: None,
                plan: None,
                is_key: true,
            },
            json!({"kind": "signedIn", "isKey": true}),
        );
        pins(
            &CodexSignIn::Ended { email: None },
            json!({"kind": "ended"}),
        );
        pins(&CodexSignIn::LeftBehind, json!({"kind": "leftBehind"}));
        pins(
            &CodexSignInStep::Starting {
                is_preparing_browser: true,
            },
            json!({"kind": "starting", "isPreparingBrowser": true}),
        );
        let error = ApiError::new(ErrorCode::CodexNotInstalled, "no room");
        pins(
            &CodexSetup::Failed {
                error: error.clone(),
            },
            json!({"kind": "failed", "error": error}),
        );
    }

    #[test]
    fn a_step_a_newer_daemon_added_is_unknown_rather_than_an_error() {
        let newer = json!({"kind": "later", "more": 1});
        assert_eq!(
            serde_json::from_value::<CodexSetup>(newer.clone()).unwrap(),
            CodexSetup::Unknown
        );
        assert_eq!(
            serde_json::from_value::<CodexSignIn>(newer.clone()).unwrap(),
            CodexSignIn::Unknown
        );
        assert_eq!(
            serde_json::from_value::<CodexSignInStep>(newer).unwrap(),
            CodexSignInStep::Unknown
        );
        assert_eq!(
            serde_json::from_value::<CodexWindowKind>(json!("monthly")).unwrap(),
            CodexWindowKind::Other
        );
    }

    #[test]
    fn a_window_is_what_its_length_says() {
        for (minutes, kind) in [
            (Some(300), CodexWindowKind::FiveHour),
            (Some(1440), CodexWindowKind::FiveHour),
            (Some(1441), CodexWindowKind::Weekly),
            (Some(10_080), CodexWindowKind::Weekly),
            (Some(43_200), CodexWindowKind::Other),
            (None, CodexWindowKind::Other),
        ] {
            assert_eq!(CodexWindowKind::of(minutes), kind, "{minutes:?}");
        }
        pins(
            &CodexQuota {
                windows: vec![CodexQuotaWindow {
                    kind: CodexWindowKind::Weekly,
                    percent: 42,
                    resets_at: Some(Timestamp::UNIX_EPOCH),
                    minutes: Some(10_080),
                }],
                is_reached: false,
                is_workspace_limit: false,
                plan: Some("plus".into()),
                read_at: None,
            },
            json!({
                "windows": [{
                    "kind": "weekly", "percent": 42, "resetsAt": "1970-01-01T00:00:00Z",
                    "minutes": 10080,
                }],
                "isReached": false,
                "plan": "plus",
            }),
        );
        pins(
            &CodexQuota {
                windows: Vec::new(),
                is_reached: true,
                is_workspace_limit: true,
                plan: None,
                read_at: None,
            },
            json!({"windows": [], "isReached": true, "isWorkspaceLimit": true}),
        );
    }

    #[test]
    fn requests_take_nothing_they_do_not_know() {
        pins(
            &RemoveProvider {
                instance: "claude2".into(),
                provider: Provider::Codex,
                deletes_records: true,
            },
            json!({"instance": "claude2", "provider": "codex", "deletesRecords": true}),
        );
        let kept: RemoveProvider =
            serde_json::from_value(json!({"instance": "claude2", "provider": "claude"})).unwrap();
        assert!(!kept.deletes_records, "records stay unless asked");
        for refused in [
            json!({"instance": "claude2", "provider": "later"}),
            json!({"instance": "claude2", "provider": "codex", "force": true}),
        ] {
            assert!(serde_json::from_value::<AddProvider>(refused).is_err());
        }
        pins(
            &SignInToCodex {
                instance: "claude2".into(),
                way: CodexSignInWay::Browser,
            },
            json!({"instance": "claude2", "way": "browser"}),
        );
    }
}
