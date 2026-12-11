//! Merging and closing a task, claimed so that nothing else moves it on meanwhile.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewClosed, CrewClosedHow, CrewEventKind, CrewMerge, CrewMergeResult, CrewTask,
    CrewTaskState, CrewWorkspace,
};
use jiff::Timestamp;

use super::{By, Claim};
use crate::crew::Crew;
use crate::crew::board::Stage;
use crate::crew::board::state::Event;
use crate::crew::git::{Cleaned, Keeping, Merged, Ready, TaskGit};
use crate::crew::handin::ASKS_FIRST;
use crate::crew::persist::{refused, task_not_found};
use crate::crew::review::VERIFYING;

// The app and the phones read it (`mergeNotes.json`).
const GOES_ON: &str = "a message came for it meanwhile: it goes on with that";
const KEPT_ASKED: &str = "its worktree is kept, as asked";
const HANDED_ALREADY: &str =
    "it is handed in to the project's queue already; wait for the queue, or withdraw it";
const CLOSING: &str = "Claude Manager is closing; nothing merges now";
const PAUSED: &str = "all work is paused; nothing merges until it is resumed";

/// How a closing ended.
pub(in crate::crew) enum Ended {
    Closed,
    /// Not closed: a message came for it.
    GoesOn,
}

impl Crew {
    /// Takes tasks' work into their goals' branches, one by one in the order given.
    pub(in crate::crew) async fn merge_tasks_by(
        self: &Arc<Self>,
        ids: &[String],
        by: By,
    ) -> Result<Vec<CrewMerge>, ApiError> {
        let mut merges = Vec::with_capacity(ids.len());
        for id in ids {
            merges.push(self.merge_task(id, by).await?);
        }
        Ok(merges)
    }

    async fn merge_task(self: &Arc<Self>, id: &str, by: By) -> Result<CrewMerge, ApiError> {
        self.must_be_open(id).await?;
        let stopped = if self.is_closing() {
            Some(CLOSING)
        } else if self.state().paused.is_some() {
            Some(PAUSED)
        } else {
            None
        };
        if let Some(reason) = stopped {
            return self.merge_refused(id, reason.to_owned()).await;
        }
        if self.is_handed_in(id) {
            return self.merge_refused(id, HANDED_ALREADY.to_owned()).await;
        }
        if self.verification_holds(id) {
            return self.merge_refused(id, VERIFYING.to_owned()).await;
        }
        // As 駕駛員's landing does, its hand-in waits for the person's yes; theirs goes at once.
        if self.asks_before_hand_in(id, by) {
            self.ask_hand_in(id).await;
            return self.merge_refused(id, ASKS_FIRST.to_owned()).await;
        }
        let claim = match self
            .claim(id, &[CrewTaskState::Done, CrewTaskState::Stopped])
            .await
        {
            Ok(claim) => claim,
            Err(error) => return self.merge_refused(id, error.message).await,
        };
        // Another merge may have handed it in while this one waited.
        if self.is_handed_in(id) {
            drop(claim);
            return self.merge_refused(id, HANDED_ALREADY.to_owned()).await;
        }
        self.record_paths(id).await;
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Err(task_not_found(id));
        };
        let goal = self.goal_git(&task.goal)?;
        let keeps_merged = goal.keeps_merged;
        if self.hands_in(id) {
            match self.repos.ready(goal.clone(), TaskGit::of(&task)).await {
                Ok(Ready::Branch { commit }) => {
                    let is_handed_in = self.hand_in(&claim, id, commit, by).await;
                    drop(claim);
                    self.publish_task(id);
                    if !is_handed_in {
                        return self.merge_refused(id, GOES_ON.to_owned()).await;
                    }
                    return self
                        .merged(id, CrewMergeResult::HandedIn, Vec::new(), None)
                        .await;
                }
                // Nothing to hand in: it closes as accepted, as a merge would.
                Ok(Ready::Nothing) => {}
                Err(problem) => {
                    drop(claim);
                    return self.merge_refused(id, problem).await;
                }
            }
        }
        // Nothing of its own writes into what is merged and removed.
        self.stop_task_jobs(id).await;
        let merged = self.repos.merge(goal, TaskGit::of(&task)).await;
        self.goal_changed(&task.goal).await;
        let (how, result, commit, cleaned) = match merged {
            Ok(Merged::Done { commit, cleaned }) => (
                CrewClosedHow::Merged,
                CrewMergeResult::Merged,
                Some(commit),
                cleaned,
            ),
            Ok(Merged::Nothing(cleaned)) => (
                CrewClosedHow::Accepted,
                CrewMergeResult::Nothing,
                None,
                cleaned,
            ),
            Ok(Merged::Conflict(files)) => {
                self.note(
                    id,
                    CrewEventKind::MergeConflict,
                    Some(by.speaker()),
                    Some(files.join(", ")),
                )
                .await;
                drop(claim);
                return self
                    .merged(id, CrewMergeResult::Conflict, files, None)
                    .await;
            }
            Err(problem) => {
                drop(claim);
                return self.merge_refused(id, problem).await;
            }
        };
        let kept = cleaned.kept.clone();
        let keeps_worktree = how == CrewClosedHow::Merged && keeps_merged && !cleaned.is_gone;
        let ended = self
            .close_as(&claim, how, commit, by, cleaned, keeps_worktree)
            .await?;
        drop(claim);
        let reason = match ended {
            Ended::Closed => kept,
            Ended::GoesOn => Some(GOES_ON.to_owned()),
        };
        self.merged(id, result, Vec::new(), reason).await
    }

    async fn merged(
        &self,
        id: &str,
        result: CrewMergeResult,
        files: Vec<String>,
        reason: Option<String>,
    ) -> Result<CrewMerge, ApiError> {
        Ok(CrewMerge {
            task: self.task_view(id).await?,
            result,
            files,
            reason,
        })
    }

    async fn merge_refused(&self, id: &str, reason: String) -> Result<CrewMerge, ApiError> {
        self.merged(id, CrewMergeResult::Refused, Vec::new(), Some(reason))
            .await
    }

    /// Ends a task without merging it; its worktree goes, with its branch when discarded,
    /// unless it is kept.
    pub(in crate::crew) async fn close_task_by(
        self: &Arc<Self>,
        id: &str,
        how: CrewClosedHow,
        keeps_worktree: bool,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        if how == CrewClosedHow::Merged {
            return Err(crate::crew::directory::validate::invalid(
                "how",
                "invalid",
                "merge the task instead; close it as accepted, kept or discarded",
            ));
        }
        if keeps_worktree && how == CrewClosedHow::Discarded {
            return Err(crate::crew::directory::validate::invalid(
                "keepWorktree",
                "invalid",
                "a discarded task's worktree goes with its branch; close it as accepted or kept",
            ));
        }
        self.check_not_pending(id)?;
        let states = [
            CrewTaskState::Done,
            CrewTaskState::Stopped,
            CrewTaskState::Waiting,
        ];
        let claim = self.claim(id, &states).await?;
        // A merge may have handed it in while this waited.
        self.check_not_pending(id)?;
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Err(task_not_found(id));
        };
        self.stop_task_jobs(id).await;
        let has_worktree = task.branch.is_some() && task.workspace == CrewWorkspace::Own;
        let keeps_worktree = keeps_worktree && has_worktree && task.worktree.is_some();
        let cleaned = if keeps_worktree {
            Cleaned {
                is_gone: false,
                kept: Some(KEPT_ASKED.to_owned()),
            }
        } else if has_worktree {
            let keeping = if how == CrewClosedHow::Discarded {
                Keeping::Nothing
            } else {
                Keeping::Branch
            };
            let goal = self.goal_git(&task.goal)?;
            match self.repos.clean(goal, TaskGit::of(&task), keeping).await {
                Ok(cleaned) => cleaned,
                Err(problem) => {
                    // The task is closed either way; what is left is said, and tried again.
                    tracing::warn!(task = id, "could not clean up a closed task");
                    Cleaned {
                        is_gone: false,
                        kept: Some(problem),
                    }
                }
            }
        } else {
            Cleaned::GONE
        };
        self.close_as(&claim, how, None, by, cleaned, keeps_worktree)
            .await?;
        drop(claim);
        self.task_view(id).await
    }

    /// The tasks that wait for `id`, which its lead discarded: its answer says so.
    pub(in crate::crew) fn left_waiting(&self, id: &str) -> Vec<String> {
        self.knows_stuck(Some(id))
    }

    /// Closes the claimed task, unless a message came for it since.
    pub(in crate::crew) async fn close_as(
        self: &Arc<Self>,
        claim: &Claim<'_>,
        how: CrewClosedHow,
        commit: Option<String>,
        by: By,
        Cleaned { is_gone, kept }: Cleaned,
        keeps_worktree: bool,
    ) -> Result<Ended, ApiError> {
        let id = claim.id;
        let is_variant = self.edit(id, |task| task.variant.is_some()) == Some(true);
        let verifying = self
            .edit(id, |task| {
                task.verification
                    .as_ref()
                    .and_then(|verify| verify.review.clone())
            })
            .flatten();
        let mut closed = CrewClosed {
            how,
            commit: commit.clone(),
            by: by.actor(),
            at: Timestamp::now(),
            keeps_worktree,
            landed_at: None,
        };
        let (is_closed, later) = self
            .edit(id, |task| {
                if is_gone {
                    task.worktree = None;
                }
                // What the project's queue took in was found in the work branch.
                let is_taken_in = task
                    .hand_in
                    .as_ref()
                    .is_some_and(|hand_in| hand_in.state == cm_proto::CrewHandInState::Merged);
                if how == CrewClosedHow::Merged && is_taken_in {
                    closed.landed_at = Some(closed.at);
                }
                let goes_on = claim.heard(task);
                let next = if goes_on {
                    Event::Wait
                } else {
                    Event::Close(closed)
                };
                // What was left for when it goes on stays for that, closed or not.
                let later: Vec<String> = task
                    .live
                    .unread
                    .iter()
                    .filter(|message| message.stage == Stage::Later)
                    .map(|message| message.id.clone())
                    .collect();
                task.apply(next, Timestamp::now())
                    .map(|()| (!goes_on, later))
            })
            .ok_or_else(|| task_not_found(id))?
            .map_err(|error| refused(&error))?;
        // Before anyone looks for what waits for it.
        let passed_on = self.pass_on_dependents(id);
        if by == By::Lead {
            // Its answer names them.
            self.knows_stuck(Some(id));
        }
        self.keep(id).await;
        for waiting in passed_on {
            self.keep(&waiting).await;
        }
        self.publish_dependents(id);
        let what = if how == CrewClosedHow::Merged {
            CrewEventKind::Merged
        } else {
            CrewEventKind::Closed
        };
        if is_closed || how == CrewClosedHow::Merged {
            let text = kept.clone().or(commit);
            self.note(id, what, Some(by.speaker()), text).await;
        }
        if how == CrewClosedHow::Merged {
            self.notice_merged(id);
        }
        if !is_gone {
            if let Some(kept) = kept {
                self.note(id, CrewEventKind::Kept, None, Some(kept)).await;
            }
            self.sweeps.wake.notify_one();
        }
        if is_variant {
            self.variant_changed(id);
        }
        if !is_closed {
            return Ok(Ended::GoesOn);
        }
        for message in claim.known.iter().filter(|known| !later.contains(known)) {
            self.forget_message(message).await;
        }
        // Questions it never answered go to the pilot (`threads`).
        self.board_withdraw(id).await;
        self.verify_closed(id, verifying).await;
        self.kick();
        Ok(Ended::Closed)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    #[test]
    fn that_a_task_goes_on_is_said_as_the_app_reads_it() {
        assert_eq!(super::GOES_ON, crate::crew::git::merge_notes()["goesOn"]);
    }

    #[test]
    fn why_a_merge_waits_or_a_worktree_stays_is_said_as_the_app_reads_it() {
        let notes = crate::crew::git::merge_notes();
        assert_eq!(super::KEPT_ASKED, notes["keptAsked"]);
        assert_eq!(super::HANDED_ALREADY, notes["handedAlready"]);
        assert_eq!(super::CLOSING, notes["closing"]);
        assert_eq!(super::PAUSED, notes["paused"]);
        assert_eq!(super::ASKS_FIRST, notes["asksFirst"]);
    }
}
