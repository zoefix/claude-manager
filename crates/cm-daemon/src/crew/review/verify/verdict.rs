//! A verifier's verdict: `ready` tells 駕駛員 the task passed; `fix_then_merge` sends the comments
//! it showed with evidence straight back to the author; anything else is 駕駛員's to judge.

use std::sync::Arc;

use cm_proto::{
    CrewClosedHow, CrewOutcome, CrewReviewComment, CrewSpeaker, CrewTaskState, CrewVerdict,
    CrewVerifyState, SendBackCrewReview,
};
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::actions::By;
use crate::crew::news::VerifyStep;

impl Crew {
    /// The task `review` verifies, when it is the verification under way of one.
    pub(in crate::crew) fn verified_by(&self, review: &str) -> Option<String> {
        let state = self.state();
        let of = state.tasks.get(review)?.review.as_ref()?.of.clone();
        let author = state.tasks.get(&of)?;
        let verify = author.verification.as_ref()?;
        (verify.review.as_deref() == Some(review)).then_some(of)
    }

    /// Called with the reviews' turn held, once the review's verdict is kept.
    pub(in crate::crew::review) async fn verify_verdict(self: &Arc<Self>, review: &str) {
        let Some(author) = self.verified_by(review) else {
            return;
        };
        let is_waited_for = self
            .state()
            .tasks
            .get(&author)
            .and_then(|task| task.verification.as_ref())
            .is_some_and(super::Verify::holds_merge);
        if !is_waited_for {
            return;
        }
        let reported = {
            let state = self.state();
            state.tasks.get(review).map(|task| {
                task.state == CrewTaskState::Done && task.outcome == Some(CrewOutcome::Succeeded)
            })
        };
        let card = match reported {
            Some(true) => self.report_card(review).await.ok().flatten(),
            _ => None,
        };
        let verdict = card.as_ref().and_then(|card| card.verdict);
        let comments = card.map(|card| card.comments).unwrap_or_default();
        match verdict {
            Some(CrewVerdict::Ready) => self.verify_passed(&author, review).await,
            Some(CrewVerdict::FixThenMerge) => {
                self.verify_sent_back(&author, review, &comments).await;
            }
            None => self.verify_to_lead(&author).await,
        }
    }

    async fn verify_passed(self: &Arc<Self>, author: &str, review: &str) {
        self.set_verify(author, |verify| {
            verify.state = CrewVerifyState::Passed;
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.tell_verify(author, VerifyStep::Passed).await;
        // Nothing comes back to it any more.
        let (crew, review) = (Arc::clone(self), review.to_owned());
        self.spawn(async move {
            let closed = crew
                .close_task_by(&review, CrewClosedHow::Accepted, false, By::Lead)
                .await;
            if let Err(error) = closed {
                tracing::info!(task = review, code = %error.code, "a passed verification stays open");
            }
        });
    }

    /// What the verifier showed goes back to the author; nothing shown is 駕駛員's to judge.
    async fn verify_sent_back(
        self: &Arc<Self>,
        author: &str,
        review: &str,
        comments: &[CrewReviewComment],
    ) {
        let shown: Vec<u32> = comments
            .iter()
            .enumerate()
            .filter(|(_, comment)| is_shown(comment))
            .filter_map(|(place, _)| u32::try_from(place).ok())
            .collect();
        if shown.is_empty() {
            self.verify_to_lead(author).await;
            return;
        }
        let params = SendBackCrewReview {
            task: review.to_owned(),
            comments: shown,
            note: None,
        };
        let sent = match self.hold(review).await {
            Ok(()) => self.send_review(&params, None, CrewSpeaker::Lead).await,
            Err(error) => Err(error),
        };
        self.drop_if_closed(review);
        if let Err(error) = sent {
            tracing::info!(task = author, code = %error.code, "a verifier's comments could not go back");
            self.verify_to_lead(author).await;
            return;
        }
        let round = self
            .state()
            .tasks
            .get(review)
            .and_then(|task| task.review.as_ref())
            .map_or(1, |review| review.round);
        self.set_verify(author, |verify| {
            verify.state = CrewVerifyState::SentBack;
            verify.round = round;
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.tell_verify(author, VerifyStep::SentBack).await;
    }

    pub(super) async fn verify_to_lead(&self, author: &str) {
        self.set_verify(author, |verify| {
            verify.state = CrewVerifyState::WithLead;
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.tell_verify(author, VerifyStep::ToLead).await;
    }
}

/// A comment the verifier showed: with a failing test or the output of what it ran, and not
/// marked unproven.
pub(super) fn is_shown(comment: &CrewReviewComment) -> bool {
    !comment.is_unproven
        && (comment
            .test
            .as_deref()
            .is_some_and(|test| !test.trim().is_empty())
            || comment
                .evidence
                .as_deref()
                .is_some_and(|evidence| !evidence.trim().is_empty()))
}
