//! Reviews (`docs/crew.md`): a task that looks at a done one, its comments sent back to the
//! author, and the author's fix back to the same reviewer, at most a few rounds.

mod next;
mod send_back;
mod settled;
#[cfg(test)]
mod tests;
mod verify;

pub(super) use self::verify::{VERIFYING, Verify, VerifyArg};

use cm_proto::{ApiError, CrewReportCard, CrewReview, CrewTaskState};

use super::Crew;
use super::board::record::from_json;
use super::directory::validate::invalid;

#[derive(Default)]
pub(super) struct Reviews {
    /// One step of a review at a time, so that comments sent back and fixes returned never
    /// cross.
    turn: tokio::sync::Mutex<()>,
    /// Tries that failed of giving a task to its verifier, by task, while the daemon runs.
    tries: std::sync::Mutex<std::collections::HashMap<String, u32>>,
}

/// What a `start` with `review_of` begins with.
pub(super) struct ReviewStart {
    pub(super) review: CrewReview,
    /// Appended to the spec: what to look at, and how to report it.
    pub(super) instructions: String,
}

impl Crew {
    /// A new task of `goal` that reviews the done task `of`.
    pub(super) async fn review_of(&self, goal: &str, of: &str) -> Result<ReviewStart, ApiError> {
        let shown = crate::team::stream::clean(of, 20);
        let refused = |reason, words: String| Err(invalid("review_of", reason, words));
        let state = self.state();
        let Some(task) = state.tasks.get(of).filter(|task| task.goal == goal) else {
            return refused(
                "unknown",
                format!("{shown} is not a done task of this goal that can be reviewed"),
            );
        };
        if task.state != CrewTaskState::Done {
            return refused(
                "not_done",
                format!("{shown} is not done: review it once it is"),
            );
        }
        if task.review.is_some() {
            return refused("review", format!("{shown} is a review itself"));
        }
        let (Some(branch), Some(base)) = (&task.branch, &task.base) else {
            return refused(
                "no_branch",
                format!("{shown} has no branch of its own to review"),
            );
        };
        let work = Work {
            id: &task.id,
            title: &task.title,
            member: &task.member_name,
            branch,
            base,
            worktree: task.worktree.as_deref(),
        };
        Ok(ReviewStart {
            review: CrewReview {
                of: task.id.clone(),
                round: 1,
                verdict: None,
                is_sent_back: false,
            },
            instructions: work.instructions(),
        })
    }

    /// The task's latest structured report.
    pub(super) async fn report_card(&self, task: &str) -> Result<Option<CrewReportCard>, ApiError> {
        let wanted = task.to_owned();
        let card = self
            .store
            .call(move |store| store.crew_task_card(&wanted))
            .await?;
        Ok(card.as_deref().and_then(from_json))
    }
}

/// The work under review.
struct Work<'a> {
    id: &'a str,
    title: &'a str,
    member: &'a str,
    branch: &'a str,
    base: &'a str,
    worktree: Option<&'a str>,
}

impl Work<'_> {
    fn instructions(&self) -> String {
        let Self {
            id,
            title,
            member,
            branch,
            base,
            worktree,
        } = self;
        let uncommitted = worktree
            .map(|path| {
                format!(
                    "What it has not committed is in its worktree: look with `git -C \"{path}\" \
                     status` and `git -C \"{path}\" diff HEAD`, and change nothing there.\n"
                )
            })
            .unwrap_or_default();
        format!(
            "## Review\n\
             You review task {id} “{title}”, done by {member}. Its work is on the branch \
             {branch}, which started at {base}:\n\
             git log {base}..{branch}\n\
             git diff {base}...{branch}\n\
             {uncommitted}\
             Fix nothing yourself. Report with standing done, a verdict, ready (可放行) or \
             fix_then_merge (修了再放行), and comments: one for each problem, with its file, \
             line, what is wrong and, where one shows it, a failing test."
        )
    }
}
