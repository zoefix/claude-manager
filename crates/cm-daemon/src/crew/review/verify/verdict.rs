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
        // A verifier that comes back after 駕駛員 was left to judge still has its say.
        let looked_at = self
            .state()
            .tasks
            .get(&author)
            .and_then(|task| task.verification.as_ref())
            .filter(|verify| verify.holds_merge() || verify.state == CrewVerifyState::WithLead)
            .map(|verify| verify.commit.clone());
        let Some(looked_at) = looked_at else {
            return;
        };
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
        if verdict.is_some() && !self.is_still(&author, looked_at.as_deref()).await {
            return;
        }
        match verdict {
            Some(CrewVerdict::Ready) => self.verify_passed(&author, review).await,
            Some(CrewVerdict::FixThenMerge) => {
                self.verify_sent_back(&author, review, &comments).await;
            }
            None => self.verify_to_lead(&author).await,
        }
    }

    /// Whether the author's work is still the commit its verifier looked at. When it is not,
    /// the verdict goes for nothing: the review looks again once the author is done, and 駕駛員
    /// judges a work git cannot read.
    async fn is_still(self: &Arc<Self>, author: &str, looked_at: Option<&str>) -> bool {
        let Some(task) = self.state().tasks.get(author).cloned() else {
            return false;
        };
        match self.tip_of(&task).await {
            Ok(Some(tip)) if Some(tip.as_str()) == looked_at => true,
            Ok(_) => {
                let text =
                    "its work changed after the commit its verifier looked at: it looks again";
                self.note(
                    author,
                    cm_proto::CrewEventKind::Note,
                    None,
                    Some(text.to_owned()),
                )
                .await;
                self.set_verify(author, |verify| verify.state = CrewVerifyState::Pending)
                    .await;
                self.verify_later(author);
                false
            }
            Err(problem) => {
                tracing::info!(task = author, "a verified task's work could not be read");
                let text = format!("its work could not be read to take its verdict: {problem}");
                self.note(author, cm_proto::CrewEventKind::Note, None, Some(text))
                    .await;
                self.verify_to_lead(author).await;
                false
            }
        }
    }

    async fn verify_passed(self: &Arc<Self>, author: &str, review: &str) {
        self.set_verify(author, |verify| {
            verify.state = CrewVerifyState::Passed;
            verify.since = Some(Timestamp::now());
        })
        .await;
        self.tell_verify(author, VerifyStep::Passed).await;
        // Nothing comes back to it any more; its branch holds nothing of its own.
        let (crew, review) = (Arc::clone(self), review.to_owned());
        self.spawn(async move {
            let closed = crew
                .close_task_by(&review, CrewClosedHow::Discarded, false, By::Lead)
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
