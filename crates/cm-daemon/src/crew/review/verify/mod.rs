//! Verifiers (`docs/crew-board.md`〈驗證員〉): a card marked as one reviews a task's work once it
//! reports done, in a worktree of its own at the author's latest commit. Who verifies a task is
//! settled as it starts (named in `start{verify}`, else the project's default verifier); the
//! verdict goes to 駕駛員 (`ready`) or straight back to the author (`fix_then_merge`), for at most
//! [`cm_proto::MAX_CREW_REVIEW_ROUNDS`] rounds.

mod choose;
mod dispatch;
mod draft;
mod family;
mod follow;
mod rounds;
#[cfg(test)]
mod tests;
mod verdict;
mod words;

use cm_proto::{CrewVerification, CrewVerifyChoice, CrewVerifySkip, CrewVerifyState};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub(in crate::crew) use self::choose::VerifyArg;

/// Who verifies a task and how far that got, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::crew) struct Verify {
    pub(in crate::crew) state: CrewVerifyState,
    /// The verifier card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) member_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) chosen: Option<CrewVerifyChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) skip: Option<CrewVerifySkip>,
    /// The verification review under way, or the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) review: Option<String>,
    #[serde(default)]
    pub(in crate::crew) round: u32,
    #[serde(default)]
    pub(in crate::crew) is_same_family: bool,
    /// The author's commit its verifier was given first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) commit: Option<String>,
    /// When its comments went back to the author, or it passed: a report after this is new
    /// work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::crew) since: Option<Timestamp>,
}

impl Verify {
    pub(in crate::crew) fn skipped(skip: CrewVerifySkip) -> Self {
        Self {
            state: CrewVerifyState::Skipped,
            member: None,
            member_name: None,
            chosen: None,
            skip: Some(skip),
            review: None,
            round: 0,
            is_same_family: false,
            commit: None,
            since: None,
        }
    }

    fn by(card: &cm_proto::CrewMember, chosen: CrewVerifyChoice, is_same_family: bool) -> Self {
        Self {
            state: CrewVerifyState::Pending,
            member: Some(card.id.clone()),
            member_name: Some(card.name.clone()),
            chosen: Some(chosen),
            skip: None,
            review: None,
            round: 0,
            is_same_family,
            commit: None,
            since: None,
        }
    }

    /// Its verifier has not given its last word yet: the task does not merge meanwhile.
    pub(in crate::crew) fn holds_merge(&self) -> bool {
        matches!(
            self.state,
            CrewVerifyState::Waiting | CrewVerifyState::Verifying | CrewVerifyState::SentBack
        )
    }

    /// As the store keeps it. One that cannot be read waits for a verifier there is none of:
    /// the task does not merge unverified unnoticed, and 駕駛員 hears of it once it is done.
    pub(in crate::crew) fn read(task: &str, text: &str) -> Self {
        crate::crew::board::record::from_json(text).unwrap_or_else(|| {
            tracing::warn!(task, "a task's verification could not be read");
            Self {
                state: CrewVerifyState::Pending,
                skip: None,
                ..Self::skipped(CrewVerifySkip::NoVerifier)
            }
        })
    }

    pub(in crate::crew) fn view(&self) -> CrewVerification {
        CrewVerification {
            state: self.state,
            member: self.member.clone(),
            member_name: self.member_name.clone(),
            chosen: self.chosen,
            skip: self.skip,
            review: self.review.clone(),
            round: self.round,
            is_same_family: self.is_same_family,
        }
    }
}

/// What a merge says while a task's verifier has not given its last word. The app and the phones
/// read it (`mergeNotes.json`).
pub(in crate::crew) const VERIFYING: &str = "its verifier has not given its verdict yet: wait \
     for it, or close the verification review to merge without it";
