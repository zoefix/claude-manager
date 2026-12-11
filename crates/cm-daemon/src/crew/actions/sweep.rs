//! Cleaning up in the background what closing left (`docs/crew.md`〈git〉): closed tasks'
//! worktrees and archived goals', one at a time and spread out, only while an account's Linux
//! runs already. What cannot go is said in the task and tried again, later each time. What is
//! from before the rewrite goes only once the person agreed, for its project.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{
    ApiError, CrewClosedHow, CrewEventKind, CrewGoalState, CrewOldWorktree, CrewOldWorktrees,
    CrewTaskState, CrewWorkspace, Event, MAX_CREW_TASK_PAGE,
};
use jiff::Timestamp;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::word;
use crate::crew::git::{Cleaned, GoalGit, Still, Swept, TaskGit};

/// After the daemon started: what goes on has gone on by then.
const AFTER_START: Duration = Duration::from_secs(2 * 60);
const EVERY: Duration = Duration::from_secs(10 * 60);
/// Between one and the next.
const BETWEEN: Duration = Duration::from_secs(15);
/// Waits before what stayed is tried again.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(60 * 60),
    Duration::from_secs(6 * 60 * 60),
    Duration::from_secs(24 * 60 * 60),
];
/// Tasks read at once.
const PAGE: u32 = 200;

#[derive(Default)]
pub(in crate::crew) struct Sweeps {
    pub(in crate::crew) wake: tokio::sync::Notify,
    /// What stayed, by task or goal, with how often it was tried and when it is again.
    stayed: Mutex<HashMap<String, (usize, Instant)>>,
}

impl Sweeps {
    fn is_due(&self, id: &str) -> bool {
        let stayed = self.stayed.lock().unwrap_or_else(PoisonError::into_inner);
        stayed.get(id).is_none_or(|(_, at)| *at <= Instant::now())
    }

    fn stays(&self, id: &str) {
        let mut stayed = self.stayed.lock().unwrap_or_else(PoisonError::into_inner);
        let (tries, at) = stayed.entry(id.to_owned()).or_insert((0, Instant::now()));
        *at = Instant::now() + AGAIN[(*tries).min(AGAIN.len() - 1)];
        *tries += 1;
    }

    /// All of it is tried again now.
    fn forgive(&self, ids: &[String]) {
        let mut stayed = self.stayed.lock().unwrap_or_else(PoisonError::into_inner);
        for id in ids {
            stayed.remove(id);
        }
    }

    pub(in crate::crew) fn goes(&self, id: &str) {
        self.stayed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
    }
}

impl Crew {
    pub(in crate::crew) fn start_sweeping(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            let mut wait = AFTER_START;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(wait) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.sweep() => {}
                }
                // A round soon after something was closed, and now and then.
                wait = BETWEEN;
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.sweeps.wake.notified() => {}
                    () = tokio::time::sleep(EVERY) => {}
                }
            }
        });
    }

    /// One round over everything that may go now.
    pub(in crate::crew) async fn sweep(self: &Arc<Self>) {
        // Goals nobody's Linux is up for: not asked again for each of their tasks.
        let mut later: HashSet<String> = HashSet::new();
        // Every one has its turn in a round, whatever stays.
        let mut after = 0;
        loop {
            let page = self
                .store
                .call(move |store| store.crew_tasks_with_worktrees(after, PAGE))
                .await;
            let Ok(page) = page else { return };
            let Some(last) = page.last() else { break };
            after = last.seq;
            for task in page.into_iter().filter_map(Task::from_record) {
                if !self.sweeps.is_due(&task.id) || later.contains(&task.goal) {
                    continue;
                }
                if self.may_not_sweep() {
                    return;
                }
                // A round cut short leaves no git half done.
                let (crew, goal) = (Arc::clone(self), task.goal.clone());
                match self
                    .finish(async move { crew.sweep_task(&task).await })
                    .await
                {
                    Some(Round::Looked) => tokio::time::sleep(BETWEEN).await,
                    Some(Round::Nothing) => {}
                    Some(Round::NotNow) | None => {
                        later.insert(goal);
                    }
                }
            }
        }
        let Ok(old) = self
            .store
            .call(|store| store.crew_old_goals_to_leave())
            .await
        else {
            return;
        };
        let archived: Vec<String> = {
            let state = self.state();
            state
                .goals
                .values()
                .filter(|goal| goal.is_archived && goal.worktree.is_some())
                .filter(|goal| !old.contains(&goal.id))
                .map(|goal| goal.id.clone())
                .collect()
        };
        for id in archived {
            if !self.sweeps.is_due(&id) || later.contains(&id) {
                continue;
            }
            if self.may_not_sweep() {
                return;
            }
            let (crew, goal) = (Arc::clone(self), id);
            let round = self
                .finish(async move { crew.sweep_goal(&goal).await })
                .await;
            if matches!(round, Some(Round::Looked)) {
                tokio::time::sleep(BETWEEN).await;
            }
        }
        self.forget_vanished().await;
    }

    pub(super) fn may_not_sweep(&self) -> bool {
        self.is_closing() || self.state().paused.is_some()
    }

    async fn sweep_task(self: &Arc<Self>, task: &Task) -> Round {
        let Some(path) = task.worktree.clone() else {
            return Round::Nothing;
        };
        if is_kept(task) || !self.is_nobodys(&task.id, &path) {
            return Round::Nothing;
        }
        if task.workspace == CrewWorkspace::Goal {
            // The goal's own folder, which goes with the goal.
            self.forget_worktree(task, &path).await;
            return Round::Nothing;
        }
        let Ok(goal) = self.goal_git(&task.goal) else {
            return Round::Nothing;
        };
        let still: Still = {
            let (crew, id, path) = (Arc::clone(self), task.id.clone(), path.clone());
            Arc::new(move || crew.is_nobodys(&id, &path))
        };
        let is_merged = is_merged(task);
        let swept = self
            .repos
            .sweep(goal, Some((TaskGit::of(task), is_merged)), still)
            .await;
        match swept {
            Ok(Swept::NotNow) => return Round::NotNow,
            Ok(Swept::Cleaned(Cleaned { is_gone: true, .. })) => {
                self.sweeps.goes(&task.id);
                self.forget_worktree(task, &path).await;
                tracing::info!(task = task.id, "removed a closed task's worktree");
            }
            Ok(Swept::Cleaned(Cleaned { kept, .. })) => {
                self.stays(task, kept.unwrap_or_default()).await;
            }
            Err(problem) => self.stays(task, problem).await,
        }
        Round::Looked
    }

    /// The task's worktree stays, for now: said once in its history.
    async fn stays(&self, task: &Task, why: String) {
        tracing::info!(task = task.id, "a closed task's worktree stays");
        self.sweeps.stays(&task.id);
        let why = crate::team::stream::clean(&why, 2000);
        let id = task.id.clone();
        let history = self
            .store
            .call(move |store| store.crew_history(&id))
            .await
            .unwrap_or_default();
        let kept = word(&CrewEventKind::Kept);
        let is_said = history
            .iter()
            .rev()
            .find(|entry| entry.what == kept)
            .is_some_and(|entry| entry.text.as_deref() == Some(why.as_str()));
        if !is_said {
            self.note(&task.id, CrewEventKind::Kept, None, Some(why))
                .await;
        }
    }

    /// Forgets a closed task's worktree that is gone.
    pub(in crate::crew) async fn forget_worktree(&self, task: &Task, path: &str) {
        self.edit(&task.id, |found| {
            if found.state == CrewTaskState::Closed && found.worktree.as_deref() == Some(path) {
                found.worktree = None;
            }
        });
        let (id, forgotten) = (task.id.clone(), path.to_owned());
        let saved = {
            let _saving = self.saving.lock().await;
            self.store
                .call(move |store| store.forget_crew_worktree(&id, &forgotten))
                .await
        };
        if let Err(error) = saved {
            tracing::warn!(task = task.id, code = %error.code, "could not keep that a worktree is gone");
            return;
        }
        if let Ok(view) = self.task_view(&task.id).await {
            self.events.publish(Event::CrewTask(Box::new(view)));
        }
    }

    async fn sweep_goal(self: &Arc<Self>, id: &str) -> Round {
        let Ok(goal) = self.goal_git(id) else {
            return Round::Nothing;
        };
        let still: Still = {
            let (crew, id) = (Arc::clone(self), id.to_owned());
            Arc::new(move || crew.is_goal_left(&id))
        };
        if !still() {
            return Round::Nothing;
        }
        match self.repos.sweep(goal, None, still).await {
            Ok(Swept::NotNow) => return Round::NotNow,
            Ok(Swept::Cleaned(Cleaned { is_gone: true, .. })) => {
                self.sweeps.goes(id);
                if let Some(goal) = self.state().goals.get_mut(id) {
                    goal.worktree = None;
                }
                let _ = self.keep_goal(id).await;
                tracing::info!(goal = id, "removed an archived goal's worktree");
            }
            Ok(Swept::Cleaned(_)) | Err(_) => {
                tracing::info!(goal = id, "an archived goal's worktree stays");
                self.sweeps.stays(id);
            }
        }
        Round::Looked
    }

    /// Nothing of an archived goal uses its worktree.
    pub(in crate::crew) fn is_goal_left(&self, id: &str) -> bool {
        let state = self.state();
        state.goals.get(id).is_some_and(|goal| {
            goal.is_archived && goal.state == CrewGoalState::Idle && goal.chat.is_none()
        }) && !state
            .tasks
            .values()
            .any(|task| task.goal == id && task.live.run.is_some())
    }

    /// A project is about to be deleted: its closed tasks' worktrees and its goals', cleaned up
    /// once the project is gone. What cannot go then stays.
    pub(in crate::crew) async fn left_by_project(&self, project: &str) -> Vec<Left> {
        let read = self
            .store
            .call(|store| {
                let mut records = Vec::new();
                loop {
                    let after = records
                        .last()
                        .map_or(0, |record: &cm_store::CrewTaskRecord| record.seq);
                    let page = store.crew_tasks_with_worktrees(after, PAGE)?;
                    if page.is_empty() {
                        return Ok((records, store.crew_old_goals_to_leave()?));
                    }
                    records.extend(page);
                }
            })
            .await;
        // Not read, it stays.
        let Ok((records, old)) = read else {
            return Vec::new();
        };
        let mut left = Vec::new();
        for task in records.into_iter().filter_map(Task::from_record) {
            let path = task.worktree.clone().unwrap_or_default();
            if task.project == project
                && !is_kept(&task)
                && task.workspace == CrewWorkspace::Own
                && self.is_nobodys(&task.id, &path)
                && let Ok(goal) = self.goal_git(&task.goal)
            {
                left.push(Left::Worktree {
                    goal,
                    task: Some((TaskGit::of(&task), is_merged(&task))),
                });
            }
        }
        let goals: Vec<String> = {
            let state = self.state();
            state
                .goals
                .values()
                .filter(|goal| goal.project == project && goal.worktree.is_some())
                .filter(|goal| !old.contains(&goal.id))
                .map(|goal| goal.id.clone())
                .collect()
        };
        for goal in goals {
            if let Ok(goal) = self.goal_git(&goal) {
                left.push(Left::Worktree { goal, task: None });
            }
        }
        let spares = self.spare_goals(project);
        left.extend(spares.into_iter().map(|goal| Left::Spares { goal }));
        left
    }

    /// `crew.oldWorktrees`.
    pub(crate) async fn old_worktrees(&self, project: &str) -> Result<CrewOldWorktrees, ApiError> {
        self.project(project)?;
        let id = project.to_owned();
        let (found, total, is_agreed) = self
            .store
            .call(move |store| {
                let (found, total) = store.crew_old_worktrees(&id, MAX_CREW_TASK_PAGE)?;
                Ok((found, total, store.is_crew_cleanup_agreed(&id)?))
            })
            .await?;
        Ok(CrewOldWorktrees {
            tasks: found
                .into_iter()
                .map(|old| CrewOldWorktree {
                    folder: old
                        .worktree
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    task: old.id,
                    title: old.title,
                    kept: old.kept,
                })
                .collect(),
            total,
            is_agreed,
        })
    }

    /// `crew.cleanOldWorktrees`: the person agreed.
    pub(crate) async fn clean_old_worktrees(
        &self,
        project: &str,
    ) -> Result<CrewOldWorktrees, ApiError> {
        self.project(project)?;
        let id = project.to_owned();
        self.store
            .call(move |store| store.agree_crew_cleanup(&id, Timestamp::now()))
            .await?;
        tracing::info!(
            project,
            "the worktrees of before the rewrite may be cleaned up"
        );
        let old = self.old_worktrees(project).await?;
        let ids: Vec<String> = old.tasks.iter().map(|old| old.task.clone()).collect();
        self.sweeps.forgive(&ids);
        self.sweeps.wake.notify_one();
        Ok(old)
    }

    /// Cleans up what a deleted project left, once each.
    pub(in crate::crew) fn sweep_left(self: &Arc<Self>, left: Vec<Left>) {
        let crew = Arc::clone(self);
        self.spawn(async move {
            for left in left {
                if crew.may_not_sweep() {
                    return;
                }
                let swept = match left {
                    Left::Worktree { goal, task } => {
                        // The store has nothing of it any more.
                        let still: Still = Arc::new(|| true);
                        crew.repos.sweep(goal, task, still).await.map(drop)
                    }
                    Left::Spares { goal } => crew.repos.spares(goal, 0).await.map(drop),
                };
                if swept.is_err() {
                    tracing::info!("a deleted project's worktree stays");
                }
            }
        });
    }
}

/// What a deleted project left in a repository.
pub(in crate::crew) enum Left {
    /// A closed task's worktree, or with no task an archived goal's.
    Worktree {
        goal: GoalGit,
        task: Option<(TaskGit, bool)>,
    },
    /// The spare worktrees in the goal's repository.
    Spares { goal: GoalGit },
}

/// What looking at one worktree came to.
enum Round {
    Looked,
    Nothing,
    NotNow,
}

pub(in crate::crew) fn is_merged(task: &Task) -> bool {
    task.closed
        .as_ref()
        .is_some_and(|closed| closed.how == CrewClosedHow::Merged)
}

/// Closed with its worktree kept: only the person removes it.
pub(in crate::crew) fn is_kept(task: &Task) -> bool {
    task.closed
        .as_ref()
        .is_some_and(|closed| closed.keeps_worktree)
}

impl Crew {
    /// Whether the task is closed for good, as far as anyone knows, and no other works at `path`.
    pub(in crate::crew) fn is_nobodys(&self, id: &str, path: &str) -> bool {
        let state = self.state();
        !state.tasks.values().any(|task| {
            let is_it = task.id == id;
            let is_open = task.state != CrewTaskState::Closed || task.live.run.is_some();
            let is_there = task.worktree.as_deref().map(Path::new) == Some(Path::new(path));
            is_open && (is_it || is_there)
        })
    }
}
