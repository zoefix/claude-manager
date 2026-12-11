//! A task's board mark and its verification as a phone reads them (`crew4`,
//! `docs/crew-board.md`〈驗證員〉): only a session given `crew4` is sent either.

use serde::{Deserialize, Serialize};

use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    /// How far a task's verification is (`docs/crew-board.md`〈驗證員〉).
    CrewVerifyState {
        /// To be verified once it reports done.
        Pending,
        /// Done; its verifier card has no free seat yet.
        Waiting,
        Verifying,
        Passed,
        /// Its comments went back to its author: `round` of 3.
        SentBack,
        /// Three rounds went by: 駕駛員 judges it.
        WithLead,
        /// Nobody verifies it: `skip` says why.
        Skipped,
    }

    /// How a task's verifier was chosen.
    CrewVerifyChoice {
        Named,
        Default,
    }

    /// Why nobody verifies a task.
    CrewVerifySkip {
        Declined,
        Review,
        NoBranch,
        NoVerifier,
    }
}

/// A task's board mark on its row; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskBoard {
    /// Questions asked of it, not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub owed: u32,
    /// Warnings for it, not read yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub warnings: u32,
    /// Its own questions not answered yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub asked: u32,
}

/// Who verifies a task's work and how far that is; `crew4`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewVerification {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewVerifyState,
    /// The verifier card, while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<CrewVerifyChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<CrewVerifySkip>,
    /// The verification review under way, or the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// The round under way or last, from 1; 0 before the first.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub round: u32,
    /// Rounds before it goes to 駕駛員 to judge; absent for a task nobody verifies.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub round_limit: u32,
    /// Its verifier works with the same family of models as its author.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_same_family: bool,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}
