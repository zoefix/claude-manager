//! How large the record of a goal's conversation is (`chat::record_size`): read as a lead takes
//! it up, after each compaction and when it could not get ready; told on the goal once large,
//! when a new conversation is planned ahead (`live::planned`), and past the limit the goal goes on
//! in a new conversation at once.

use cm_model::InstanceId;
use cm_proto::CrewRecordSize;

use super::pending::{Anew, Measured};
use super::{Leads, prompt};
use crate::chat::record_size::{self, LIMIT_BYTES, WARN_BYTES};
use crate::crew::lead_port::{LeadGoal, LeadUpdate};
use crate::daemon::Daemon;

/// What the goal says of a record of `bytes`: nothing until it is large.
fn shown(bytes: u64) -> Option<CrewRecordSize> {
    (bytes >= WARN_BYTES).then_some(CrewRecordSize {
        bytes,
        limit: LIMIT_BYTES,
    })
}

pub(super) fn is_too_large(bytes: u64) -> bool {
    bytes >= LIMIT_BYTES
}

/// Whether a record of `bytes` is large enough for the goal to go on in a new conversation
/// ahead, as planned (`live::planned`).
pub(super) fn is_large(bytes: u64) -> bool {
    (WARN_BYTES..LIMIT_BYTES).contains(&bytes)
}

impl Leads {
    /// Keeps what was read of `session`'s record, and says so on the goal.
    pub(super) async fn note_record(&self, goal: &str, session: &str, bytes: u64) {
        let measured = (bytes >= WARN_BYTES).then(|| Measured {
            session: session.to_owned(),
            bytes,
        });
        self.change_pending(goal, move |pending| pending.record = measured)
            .await;
        let update = LeadUpdate {
            record: Some(shown(bytes)),
            ..LeadUpdate::default()
        };
        self.update(goal, update).await;
    }

    /// The size of `goal`'s record of `session` in `account`: read now, else as last read.
    pub(super) async fn record_bytes(
        &self,
        daemon: &Daemon,
        goal: &str,
        account: InstanceId,
        session: &str,
    ) -> Option<u64> {
        let bytes = match record_size::size(daemon, account, session).await {
            Some(bytes) => bytes,
            None => {
                let kept = self.pending(goal).await.record;
                kept.filter(|kept| kept.session == session)?.bytes
            }
        };
        self.note_record(goal, session, bytes).await;
        Some(bytes)
    }

    /// Whether `session`, which did not get ready, is too large to be taken up again: the goal
    /// then goes on in a new conversation.
    pub(super) async fn leave_too_large(
        &self,
        goal: &str,
        account: InstanceId,
        session: &str,
    ) -> bool {
        let Some(daemon) = self.daemon.upgrade() else {
            return false;
        };
        let bytes = self.record_bytes(&daemon, goal, account, session).await;
        if !bytes.is_some_and(is_too_large) {
            return false;
        }
        self.change_pending(goal, |pending| pending.anew = Some(Anew::TooLarge))
            .await;
        true
    }

    /// The brief of a new conversation in place of `session`, with what that one summarized last
    /// as far as it can be read.
    pub(super) async fn anew_brief(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        session: &str,
        to: InstanceId,
        why: Anew,
        given: prompt::Given<'_>,
    ) -> String {
        let summary = last_summary(daemon, goal, session, to).await;
        prompt::anew(&goal.title, why, summary.as_deref(), given)
    }
}

/// What `session` summarized last, as far as it can be read: where the lead before ran it, else
/// where `to` may.
pub(super) async fn last_summary(
    daemon: &Daemon,
    goal: &LeadGoal,
    session: &str,
    to: InstanceId,
) -> Option<String> {
    let before = goal.lead.filter(|before| *before != to);
    for account in before.into_iter().chain([to]) {
        let summary = record_size::last_summary(daemon, account, session).await;
        if summary.is_some() {
            return summary;
        }
    }
    tracing::info!(
        goal = goal.id,
        "no summary of a goal's conversation could be read"
    );
    None
}
