//! What the project's queue decided. Merged: the commit is looked for here, the work branch
//! brought into the goal's, and only then is the task closed, which lets what depends on it
//! start. Rejected: the task is done again and goes back to its member (`back`), or the lead
//! hears why.

use std::sync::Arc;

use cm_proto::{CrewClosedHow, CrewEventKind, CrewHandInState, CrewTaskState};
use jiff::Timestamp;

use super::back::Rejecter;
use super::output;
use crate::crew::Crew;
use crate::crew::actions::Ended;
use crate::crew::git::{Confirmed, TaskGit};
use crate::crew::news::News;
use crate::team::stream;

const MAX_FILES_SAID: usize = 10;
const MAX_SHOWN_COMMIT: usize = 12;

/// How taking in a merged hand-in went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Settled {
    Closed,
    /// A message came for it meanwhile: the task goes on, and the hand-in is over.
    GoesOn,
    /// It could not be yet: why, which the task says too.
    Waits(String),
}

fn short(commit: &str) -> String {
    commit.chars().take(MAX_SHOWN_COMMIT).collect()
}

fn not_there(commit: &str, into: &str) -> String {
    format!(
        "{into} does not have commit {} here yet: bring it in (git pull), or mark it merged with the commit it became",
        short(commit)
    )
}

fn conflicting(into: &str, files: &[String]) -> String {
    let shown: Vec<String> = files
        .iter()
        .take(MAX_FILES_SAID)
        .map(|file| stream::clean(file, 200))
        .collect();
    format!(
        "the goal's branch cannot take {into}: conflicts in {}. Have a task that works in the goal's folder (workspace goal) merge {into} and solve them",
        shown.join(", ")
    )
}

impl Crew {
    /// Takes in the merged hand-in of `id`; `tells_lead`: it hears that it merged.
    pub(super) async fn settle_merged(self: &Arc<Self>, id: &str, tells_lead: bool) -> Settled {
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Settled::Waits("the task is not open".into());
        };
        let Some(hand_in) = task
            .hand_in
            .clone()
            .filter(|hand_in| hand_in.state == CrewHandInState::Merged)
        else {
            return Settled::Waits("it is not merged".into());
        };
        let settled = self.take_in(id, hand_in.at).await;
        match &settled {
            Settled::Waits(why) => {
                let why = output::reason(why);
                self.change_pending(id, hand_in.at, |found| {
                    if found.state == CrewHandInState::Merged {
                        found.reason = Some(why);
                        found.checked_at = Some(Timestamp::now());
                    }
                })
                .await;
            }
            Settled::GoesOn => {
                self.edit(id, |task| task.hand_in = None);
                self.keep(id).await;
            }
            Settled::Closed if tells_lead => {
                let commit = self
                    .closed_task(id)
                    .await
                    .ok()
                    .and_then(|task| task.closed.and_then(|closed| closed.commit));
                let news = News::HandIn {
                    task: task.id.clone(),
                    title: task.title.clone(),
                    merged: true,
                    reason: None,
                    commit,
                };
                self.tell(&task.goal, news, true).await;
            }
            Settled::Closed => {}
        }
        settled
    }

    async fn take_in(self: &Arc<Self>, id: &str, at: Timestamp) -> Settled {
        let states = [CrewTaskState::Done, CrewTaskState::Stopped];
        let claim = match self.claim(id, &states).await {
            Ok(claim) => claim,
            Err(error) => {
                return Settled::Waits(format!("it could not be closed yet: {}", error.message));
            }
        };
        // Looked at again now that nothing else moves it.
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Settled::Waits("the task is not open".into());
        };
        let Some(hand_in) = task
            .hand_in
            .as_ref()
            .filter(|found| found.at == at && found.state == CrewHandInState::Merged)
        else {
            return Settled::Waits("the hand-in changed meanwhile".into());
        };
        let Some(commit) = hand_in.merged_commit.clone().or(hand_in.commit.clone()) else {
            return Settled::Waits("what was handed in is not known".into());
        };
        let goal = match self.goal_git(&task.goal) {
            Ok(goal) => goal,
            Err(error) => return Settled::Waits(error.message),
        };
        let keeps_merged = goal.keeps_merged;
        // Nothing of its own writes into what is taken in and removed.
        self.stop_task_jobs(id).await;
        let confirmed = self
            .repos
            .confirm(goal, TaskGit::of(&task), commit.clone())
            .await;
        let (found, cleaned) = match confirmed {
            Ok(Confirmed::Done { commit, cleaned }) => (commit, cleaned),
            Ok(Confirmed::NotThere { into }) => return Settled::Waits(not_there(&commit, &into)),
            Ok(Confirmed::Conflict { into, files }) => {
                return Settled::Waits(conflicting(&into, &files));
            }
            Err(problem) => {
                return Settled::Waits(format!("it could not be taken in here: {problem}"));
            }
        };
        self.goal_changed(&task.goal).await;
        self.edit(id, |task| {
            if let Some(hand_in) = &mut task.hand_in {
                hand_in.merged_commit = Some(found.clone());
                hand_in.reason = None;
                hand_in.checked_at = Some(Timestamp::now());
            }
        });
        let by = self.hand_ins.handed_by(id);
        let keeps_worktree = keeps_merged && !cleaned.is_gone;
        let closed = self
            .close_as(
                &claim,
                CrewClosedHow::Merged,
                Some(found),
                by,
                cleaned,
                keeps_worktree,
            )
            .await;
        match closed {
            Ok(Ended::Closed) => {
                self.hand_ins.forget(id);
                Settled::Closed
            }
            Ok(Ended::GoesOn) => Settled::GoesOn,
            Err(error) => Settled::Waits(error.message),
        }
    }

    /// The queue, or someone for it, rejected the hand-in made at `at`; `said`: the reason
    /// that came, if any.
    pub(super) async fn reject_hand_in(
        self: &Arc<Self>,
        id: &str,
        at: Timestamp,
        said: Option<&str>,
        by: Rejecter,
    ) {
        let said = said.map(output::reason);
        let reason = said.clone().unwrap_or_else(|| by.kept().to_owned());
        let shown = reason.clone();
        let is_rejected = self
            .change_pending(id, at, move |hand_in| {
                hand_in.state = CrewHandInState::Rejected;
                // What depends on it waits for the rework.
                hand_in.is_released = false;
                hand_in.reason = Some(shown);
                hand_in.position = None;
                hand_in.checked_at = Some(Timestamp::now());
            })
            .await;
        if !is_rejected {
            return;
        }
        self.note(id, CrewEventKind::Returned, None, Some(reason.clone()))
            .await;
        self.kick();
        tracing::info!(task = id, "a hand-in was rejected");
        if by != Rejecter::Command {
            self.return_rejected(id, said.as_deref(), by).await;
            return;
        }
        let Some((goal, title)) = self
            .state()
            .tasks
            .get(id)
            .map(|task| (task.goal.clone(), task.title.clone()))
        else {
            return;
        };
        let news = News::HandIn {
            task: id.to_owned(),
            title,
            merged: false,
            reason: Some(reason),
            commit: None,
        };
        self.tell(&goal, news, true).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_in_the_way_is_said() {
        let said = not_there("0123456789abcdef0123", "main");
        assert!(said.starts_with("main does not have commit 0123456789ab here yet"));
        let files: Vec<String> = (0..12).map(|n| format!("f{n}\n")).collect();
        let said = conflicting("main", &files);
        assert!(said.contains("conflicts in f0, f1,"), "{said}");
        assert!(!said.contains('\n') && !said.contains("f10"), "{said}");
    }
}
