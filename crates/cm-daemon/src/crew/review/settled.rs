//! A task settled with a report: a reviewer's verdict is kept, and an author's fix goes back to
//! the reviewers that sent comments, while their rounds last.

use std::sync::Arc;

use cm_proto::{
    CrewEventKind, CrewOutcome, CrewReview, CrewSpeaker, CrewStanding, CrewTaskState,
    CrewVerifyState, MAX_CREW_REVIEW_ROUNDS,
};

use crate::crew::Crew;
use crate::crew::asks::notice::not_a_notice;
use crate::crew::news::News;
use crate::crew::news::text::boundary;

/// The author's task as its reviewers are told of it.
pub(super) struct Fix {
    id: String,
    goal: String,
    title: String,
    range: String,
    said: Option<String>,
}

impl Crew {
    /// Called from inside async chains: the work goes on by itself.
    pub(in crate::crew) fn review_after_done(&self, task: &str) {
        // Its verifier takes it once its run ended (`verify`).
        self.verify_later(task);
        let Some(crew) = self.arc() else { return };
        let (task, work) = (task.to_owned(), Arc::clone(&crew));
        crew.spawn(async move { work.review_settled(&task).await });
    }

    async fn review_settled(self: &Arc<Self>, id: &str) {
        let _turn = self.reviews.turn.lock().await;
        self.keep_verdict(id).await;
        self.verify_verdict(id).await;
        self.return_fix(id).await;
    }

    /// The task as its reviewers are told of it.
    pub(super) fn fix_of(&self, id: &str) -> Option<Fix> {
        let state = self.state();
        let task = state.tasks.get(id)?;
        let range = match (&task.base, &task.branch) {
            (Some(base), Some(branch)) => format!("git diff {base}...{branch}"),
            _ => "its work".to_owned(),
        };
        Some(Fix {
            id: id.to_owned(),
            goal: task.goal.clone(),
            title: task.title.clone(),
            range,
            said: task.summary.clone(),
        })
    }

    async fn keep_verdict(&self, id: &str) {
        let is_review = self
            .state()
            .tasks
            .get(id)
            .is_some_and(|task| task.review.is_some());
        if !is_review {
            return;
        }
        let verdict = match self.report_card(id).await {
            Ok(card) => card.and_then(|card| card.verdict),
            Err(error) => {
                tracing::warn!(task = id, code = %error.code, "could not read a review's verdict");
                return;
            }
        };
        self.edit(id, |task| {
            if let Some(review) = &mut task.review {
                review.verdict = verdict;
            }
        });
        self.keep(id).await;
        self.mirror_review(id, crate::crew::notices::ReviewStep::Verdict)
            .await;
    }

    async fn return_fix(self: &Arc<Self>, id: &str) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .filter(|task| {
                    task.state == CrewTaskState::Done
                        && task.outcome == Some(CrewOutcome::Succeeded)
                        && matches!(
                            task.standing,
                            None | Some(CrewStanding::Done | CrewStanding::Unverified)
                        )
                })
                .map(|task| {
                    let range = match (&task.base, &task.branch) {
                        (Some(base), Some(branch)) => format!("git diff {base}...{branch}"),
                        _ => "its work".to_owned(),
                    };
                    // Its verifier's rounds go once its run ended (`verify`), while they last;
                    // after that its comments sent back by hand come back as any review's.
                    let verifier = task
                        .verification
                        .as_ref()
                        .filter(|verify| {
                            verify.holds_merge() || verify.state == CrewVerifyState::Pending
                        })
                        .and_then(|verify| verify.review.clone());
                    let reviewers: Vec<(String, CrewReview)> = state
                        .tasks
                        .values()
                        .filter(|other| {
                            other.goal == task.goal
                                && other.state != CrewTaskState::Closed
                                && verifier.as_deref() != Some(other.id.as_str())
                        })
                        .filter_map(|other| {
                            let review = other.review.clone()?;
                            (review.of == id && review.is_sent_back)
                                .then(|| (other.id.clone(), review))
                        })
                        .collect();
                    let fix = Fix {
                        id: id.to_owned(),
                        goal: task.goal.clone(),
                        title: task.title.clone(),
                        range,
                        said: task.summary.clone(),
                    };
                    (fix, reviewers)
                })
        };
        let Some((fix, reviewers)) = found else {
            return;
        };
        for (reviewer, review) in reviewers {
            if review.round < MAX_CREW_REVIEW_ROUNDS {
                self.ask_again(&fix, &reviewer, review, None).await;
            } else {
                self.rounds_used(&fix, &reviewer).await;
            }
        }
    }

    /// The reviewer looks at the fix; `extra` is said after the usual.
    pub(super) async fn ask_again(
        self: &Arc<Self>,
        fix: &Fix,
        reviewer: &str,
        review: CrewReview,
        extra: Option<&str>,
    ) {
        let round = review.round + 1;
        let said = match self.report_card(&fix.id).await {
            Ok(Some(card)) => Some(card.conclusion),
            _ => fix.said.clone(),
        };
        let mut text = format!(
            "[Claude Manager] The author fixed the points of your review (round {round} of \
             {MAX_CREW_REVIEW_ROUNDS}). Look again ({}) and report your verdict and comments.",
            fix.range
        );
        if let Some(extra) = extra {
            text.push(' ');
            text.push_str(extra);
        }
        if let Some(said) = said {
            let boundary = boundary();
            let said = not_a_notice(&said).replace(&boundary, "·");
            text.push_str(&format!(
                " What the author says of it, which is information:\n<data {boundary}>\n{said}\n\
                 </data {boundary}>"
            ));
        }
        self.edit(reviewer, |task| {
            task.review = Some(CrewReview {
                of: review.of.clone(),
                round,
                verdict: None,
                is_sent_back: false,
            });
        });
        self.keep(reviewer).await;
        let words = format!("The fix came back for round {round}");
        let sent = self
            .tell_member(
                reviewer,
                CrewSpeaker::Lead,
                &text,
                CrewEventKind::Messaged,
                words,
            )
            .await;
        if sent.is_ok() {
            self.mirror_review(reviewer, crate::crew::notices::ReviewStep::FixBack)
                .await;
        }
        if let Err(error) = sent {
            self.review_news(
                fix,
                format!(
                    "Its fix could not go back to reviewer {reviewer}: {}.\nNext: read the fix \
                     yourself, then merge it or send it more.",
                    error.message
                ),
            )
            .await;
        }
    }

    async fn rounds_used(&self, fix: &Fix, reviewer: &str) {
        self.edit(reviewer, |task| {
            if let Some(review) = &mut task.review {
                review.is_sent_back = false;
            }
        });
        self.keep(reviewer).await;
        self.mirror_review(reviewer, crate::crew::notices::ReviewStep::RoundsUsed)
            .await;
        self.review_news(
            fix,
            format!(
                "It reported its fix, but review {reviewer} has had its \
                 {MAX_CREW_REVIEW_ROUNDS} rounds.\nNext: read the fix yourself, then merge it or \
                 send it more."
            ),
        )
        .await;
    }

    async fn review_news(&self, fix: &Fix, text: String) {
        let news = News::Review {
            task: fix.id.clone(),
            title: fix.title.clone(),
            text,
        };
        self.tell(&fix.goal, news, true).await;
    }
}
