//! A task's verification follows its review: waiting for the verifier's seat or under way as the
//! review is, 駕駛員's to judge once the review stopped, given up when 駕駛員 or the person
//! closes the review first, and ended with the author. Merging waits for it.

use std::sync::Arc;

use cm_proto::{CrewClosedHow, CrewTaskState, CrewVerifySkip, CrewVerifyState};

use super::dispatch::wanted;
use crate::crew::Crew;
use crate::crew::actions::By;
use crate::crew::news::VerifyStep;

impl Crew {
    /// Its verifier has not given its last word, or is about to be given the task: merging and
    /// handing in wait.
    pub(in crate::crew) fn verification_holds(&self, id: &str) -> bool {
        let state = self.state();
        let Some(task) = state.tasks.get(id) else {
            return false;
        };
        let is_open = task
            .verification
            .as_ref()
            .is_some_and(super::Verify::holds_merge);
        is_open || wanted(task).is_some()
    }

    /// A task moved on: when it is a verification, its author says how far it is.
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
                (Some(verify), Some(review_state)) => {
                    let now = match (verify.state, review_state) {
                        (
                            CrewVerifyState::Waiting | CrewVerifyState::Verifying,
                            CrewTaskState::Stopped,
                        ) => Some(CrewVerifyState::WithLead),
                        (
                            CrewVerifyState::Waiting
                            | CrewVerifyState::Verifying
                            | CrewVerifyState::WithLead,
                            CrewTaskState::Waiting,
                        ) => Some(CrewVerifyState::Waiting),
                        (
                            CrewVerifyState::Waiting
                            | CrewVerifyState::Verifying
                            | CrewVerifyState::WithLead,
                            CrewTaskState::Working | CrewTaskState::Asking,
                        ) => Some(CrewVerifyState::Verifying),
                        _ => None,
                    };
                    now.filter(|now| *now != verify.state)
                        .map(|now| (now, verify.state, verify.round))
                }
                _ => None,
            }
        };
        let Some((now, was, round)) = change else {
            return;
        };
        self.set_verify(&author, |verify| verify.state = now).await;
        match now {
            CrewVerifyState::Verifying if was == CrewVerifyState::Waiting && round <= 1 => {
                self.tell_verify(&author, VerifyStep::Started).await;
            }
            // Its verifier stopped before its verdict: 駕駛員 goes on with it or closes it.
            CrewVerifyState::WithLead => {
                let text = format!("its verification review {review} stopped before its verdict");
                self.note(&author, cm_proto::CrewEventKind::Note, None, Some(text))
                    .await;
                self.tell_verify(&author, VerifyStep::ToLead).await;
            }
            _ => {}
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
                        let is_awaited =
                            verify.holds_merge() || verify.state == CrewVerifyState::Pending;
                        is_awaited && verify.review.as_deref() == Some(id)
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

    /// The author is closed: its verification review goes too, stopped first when it works, and
    /// with its branch, which holds nothing of its own.
    fn end_verification_of(self: &Arc<Self>, review: String) {
        let crew = Arc::clone(self);
        self.spawn(async move {
            let state = crew.state().tasks.get(&review).map(|task| task.state);
            let Some(state) = state else { return };
            if matches!(state, CrewTaskState::Working | CrewTaskState::Asking) {
                let _ = crew.stop_task_by(&review, By::Lead).await;
            }
            let closed = crew
                .close_task_by(&review, CrewClosedHow::Discarded, false, By::Lead)
                .await;
            if let Err(error) = closed {
                tracing::info!(task = review, code = %error.code, "a verification outlived its author");
            }
        });
    }
}
