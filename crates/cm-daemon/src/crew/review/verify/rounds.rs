//! Another round: the author's fix, or work it changed after the commit its verifier looked at,
//! goes back to the same review, its worktree put at the author's commit first; past the last
//! round 駕駛員 judges it.

use std::sync::Arc;

use cm_proto::{CrewTaskState, CrewVerifyState, MAX_CREW_REVIEW_ROUNDS};
use jiff::Timestamp;

use super::words;
use crate::crew::Crew;
use crate::crew::git::TaskGit;
use crate::crew::news::VerifyStep;

impl Crew {
    pub(super) async fn verify_again(self: &Arc<Self>, id: &str, review: &str) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(review)
                .filter(|task| task.state != CrewTaskState::Closed)
                .and_then(|task| Some((task.clone(), task.review.clone()?)))
        };
        let Some((reviewer, sent)) = found else {
            // Its review went: a new one looks.
            let is_pending = self
                .state()
                .tasks
                .get(id)
                .and_then(|task| task.verification.as_ref())
                .is_some_and(|verify| verify.state == CrewVerifyState::Pending);
            if is_pending {
                self.set_verify(id, |verify| verify.review = None).await;
                self.dispatch_review(id).await;
            } else {
                self.verify_to_lead(id).await;
            }
            return;
        };
        if sent.round >= MAX_CREW_REVIEW_ROUNDS {
            self.edit(review, |task| {
                if let Some(found) = &mut task.review {
                    found.is_sent_back = false;
                }
            });
            self.keep(review).await;
            self.mirror_review(review, crate::crew::notices::ReviewStep::RoundsUsed)
                .await;
            self.verify_to_lead(id).await;
            return;
        }
        let Some(author) = self.state().tasks.get(id).cloned() else {
            return;
        };
        let tip = match self.tip_of(&author).await {
            Ok(Some(tip)) => tip,
            Ok(None) => {
                self.verify_to_lead(id).await;
                return;
            }
            Err(problem) => {
                self.dispatch_failed(id, &problem).await;
                return;
            }
        };
        let pinned = match self.goal_git(&author.goal) {
            Ok(goal) => {
                let pinning = self.repos.pin(goal, TaskGit::of(&reviewer), tip.clone());
                pinning.await
            }
            Err(error) => Err(error.message),
        };
        let extra = match pinned {
            Ok(()) => words::fix_pinned(&tip),
            Err(problem) => {
                tracing::info!(
                    task = review,
                    "a verifier's worktree could not be put at the fix"
                );
                let text = format!("its worktree could not be put at the author's work: {problem}");
                self.note(review, cm_proto::CrewEventKind::Note, None, Some(text))
                    .await;
                words::fix_came(&tip)
            }
        };
        let Some(fix) = self.fix_of(id) else { return };
        let round = sent.round + 1;
        self.set_verify(id, |verify| {
            verify.state = CrewVerifyState::Waiting;
            verify.round = round;
            verify.commit = Some(tip.clone());
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.ask_again(&fix, review, sent, Some(extra.as_str()))
            .await;
        self.verify_follows(review).await;
    }
}

impl Crew {
    /// It is not given to its verifier again for now: 駕駛員 judges it.
    pub(super) async fn verify_to_lead(&self, id: &str) {
        self.set_verify(id, |verify| {
            verify.state = CrewVerifyState::WithLead;
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.tell_verify(id, VerifyStep::ToLead).await;
    }
}
