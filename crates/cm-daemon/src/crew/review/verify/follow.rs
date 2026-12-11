//! A task's verification follows its review: waiting for the verifier's seat or under way as the
//! review is, given up when 駕駛員 or the person closes the review first, and ended with the
//! author.

use std::sync::Arc;

use cm_proto::{CrewClosedHow, CrewTaskState, CrewVerifySkip, CrewVerifyState};

use crate::crew::Crew;
use crate::crew::actions::By;
use crate::crew::news::VerifyStep;

impl Crew {
    /// Its verifier has not given its last word: merging and handing in wait.
    pub(in crate::crew) fn verification_holds(&self, id: &str) -> bool {
        self.state()
            .tasks
            .get(id)
            .and_then(|task| task.verification.as_ref())
            .is_some_and(super::Verify::holds_merge)
    }

    /// A task moved on: when it is a verification under way, its author says how far it is.
    pub(in crate::crew) async fn verify_follows(&self, review: &str) {
        let Some(author) = self.verified_by(review) else {
            return;
        };
        let change = {
            let state = self.state();
            let review_state = state.tasks.get(review).map(|task| task.state);
            let verify = state
                .tasks
                .get(&author)
                .and_then(|task| task.verification.as_ref());
            match (verify, review_state) {
                (Some(verify), Some(review_state))
                    if matches!(
                        verify.state,
                        CrewVerifyState::Waiting | CrewVerifyState::Verifying
                    ) =>
                {
                    let now = match review_state {
                        CrewTaskState::Waiting => CrewVerifyState::Waiting,
                        _ => CrewVerifyState::Verifying,
                    };
                    (now != verify.state).then_some((now, verify.round))
                }
                _ => None,
            }
        };
        let Some((now, round)) = change else {
            return;
        };
        self.set_verify(&author, |verify| verify.state = now).await;
        if now == CrewVerifyState::Verifying && round <= 1 {
            self.tell_verify(&author, VerifyStep::Started).await;
        }
    }

    /// A task closed: a verification review closed before its last word leaves its author
    /// unverified; an author closed takes its verification review (`review`) with it.
    pub(in crate::crew) async fn verify_closed(self: &Arc<Self>, id: &str, review: Option<String>) {
        let author = {
            let state = self.state();
            state
                .tasks
                .values()
                .find(|task| {
                    task.verification.as_ref().is_some_and(|verify| {
                        verify.holds_merge() && verify.review.as_deref() == Some(id)
                    })
                })
                .map(|task| task.id.clone())
        };
        if let Some(author) = author {
            self.set_verify(&author, |verify| {
                verify.state = CrewVerifyState::Skipped;
                verify.skip = Some(CrewVerifySkip::Declined);
            })
            .await;
            let text = format!("not verified: its verification review {id} was closed first");
            self.note(&author, cm_proto::CrewEventKind::Note, None, Some(text))
                .await;
        }
        let is_open = review
            .as_deref()
            .is_some_and(|review| self.state().tasks.contains_key(review));
        if let Some(review) = review.filter(|_| is_open) {
            self.end_verification_of(review);
        }
    }

    /// The author is closed: its verification review goes too, stopped first when it works.
    fn end_verification_of(self: &Arc<Self>, review: String) {
        let crew = Arc::clone(self);
        self.spawn(async move {
            let state = crew.state().tasks.get(&review).map(|task| task.state);
            let Some(state) = state else { return };
            if matches!(state, CrewTaskState::Working | CrewTaskState::Asking) {
                let _ = crew.stop_task_by(&review, By::Lead).await;
            }
            let how = match state {
                CrewTaskState::Done => CrewClosedHow::Accepted,
                _ => CrewClosedHow::Discarded,
            };
            if let Err(error) = crew.close_task_by(&review, how, false, By::Lead).await {
                tracing::info!(task = review, code = %error.code, "a verification outlived its author");
            }
        });
    }
}
