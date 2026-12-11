//! A review's rounds as one thread on the board (〈系統主動提醒〉 4): its verdicts, the comments
//! sent back to the author, the fix that went back to the reviewer. The board only shows them:
//! they reach nobody, and the review's own messages go as before.

use cm_proto::{CrewBoardFact, CrewReviewComment};

use super::{fact, words};
use crate::crew::Crew;
use crate::crew::threads::SystemPost;

/// Where the thread of a review is kept, under the review's id.
const THREAD_MARK: &str = "board-review:";

/// A step of a review's rounds.
#[derive(Debug, Clone, Copy)]
pub(in crate::crew) enum ReviewStep<'a> {
    /// The reviewer reported: its verdict as kept.
    Verdict,
    /// Comments, or a note alone, went back to the author.
    SentBack {
        comments: &'a [&'a CrewReviewComment],
    },
    /// The author's fix went back to the reviewer, for the round the review is in now.
    FixBack,
    /// The author's fix came after the review's last round.
    RoundsUsed,
}

/// What a review's post needs of the review and its author.
struct Rounds {
    goal: String,
    project: String,
    reviewer: String,
    round: u32,
    verdict: Option<cm_proto::CrewVerdict>,
    of: String,
}

impl Crew {
    /// Shows a step of the review's rounds in its thread on the board.
    pub(in crate::crew) async fn mirror_review(&self, review: &str, step: ReviewStep<'_>) {
        let Some(post) = self.plan_review(review, step).await else {
            return;
        };
        let posted = self.post_notices(vec![post]).await;
        let Some(posted) = posted.into_iter().next() else {
            return;
        };
        let (key, thread) = (format!("{THREAD_MARK}{review}"), posted.thread.id);
        let kept = self
            .store
            .call(move |store| {
                if store.crew_mark(&key)?.as_deref() != Some(thread.as_str()) {
                    store.set_crew_mark(&key, &thread)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            tracing::info!(review, code = %error.code, "could not keep a review's thread");
        }
    }

    pub(super) async fn plan_review(
        &self,
        review: &str,
        step: ReviewStep<'_>,
    ) -> Option<SystemPost> {
        let rounds = {
            let state = self.state();
            let task = state.tasks.get(review)?;
            let found = task.review.as_ref()?;
            Rounds {
                goal: task.goal.clone(),
                project: task.project.clone(),
                reviewer: task.member_name.clone(),
                round: found.round,
                verdict: found.verdict,
                of: found.of.clone(),
            }
        };
        if self.is_board_off(&rounds.project) {
            return None;
        }
        let (of, key) = (rounds.of.clone(), format!("{THREAD_MARK}{review}"));
        let (title, thread) = self
            .store
            .call(move |store| {
                let title = store.crew_task(&of)?.map(|task| task.title);
                Ok((title, store.crew_mark(&key)?))
            })
            .await
            .ok()?;
        let title = title.unwrap_or_default();
        let author = words::task(&rounds.of, &title);
        let (reviewer, round) = (rounds.reviewer.as_str(), rounds.round);
        let (text, paths, once) = match step {
            ReviewStep::Verdict => (
                words::verdict(&author, review, reviewer, round, rounds.verdict),
                Vec::new(),
                Some(format!("review:{review}:{round}:verdict")),
            ),
            ReviewStep::SentBack { comments } => {
                let said: Vec<words::Comment<'_>> = comments
                    .iter()
                    .map(|comment| words::Comment {
                        file: &comment.file,
                        line: comment.line,
                        text: &comment.text,
                    })
                    .collect();
                let mut paths: Vec<String> = comments
                    .iter()
                    .map(|comment| comment.file.clone())
                    .collect();
                paths.sort();
                paths.dedup();
                paths.truncate(cm_proto::MAX_CREW_POST_PATHS);
                // The lead may send more of the same round's comments: each is said.
                let text = words::sent_back(&author, review, reviewer, round, &said);
                (text, paths, None)
            }
            ReviewStep::FixBack => (
                words::fix_back(&author, review, reviewer, round),
                Vec::new(),
                Some(format!("review:{review}:{round}:fix")),
            ),
            ReviewStep::RoundsUsed => (
                words::rounds_used(&author, review, reviewer),
                Vec::new(),
                Some(format!("review:{review}:{round}:rounds_used")),
            ),
        };
        Some(SystemPost {
            goal: rounds.goal,
            to: Vec::new(),
            paths,
            text,
            fact: fact(CrewBoardFact::Review, Some(rounds.of.as_str()), &title),
            once,
            thread,
            for_lead: None,
        })
    }
}
