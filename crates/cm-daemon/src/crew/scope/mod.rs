//! Task scopes (`docs/crew.md`): the files each task changed, warnings when work overlaps or
//! goes outside what was said, and what `start` tells the lead about a new task. They only warn.

pub(in crate::crew) mod overlaps;
pub(in crate::crew) mod paths;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::{CrewTaskState, CrewWorkspace, MAX_CREW_WARNINGS};

use super::Crew;
use super::board::Task;
use super::git::TaskGit;
use super::news::News;

/// Most tasks whose notes wait for the lead's answer.
const MAX_NOTED: usize = 500;
/// Most overlapping tasks one warning names.
const MAX_NAMED: usize = 5;
/// Most files outside their scope that are remembered as told, of one task.
const MAX_TOLD: usize = 200;

#[derive(Default)]
pub(super) struct Scopes {
    /// What `start` is to tell of a task it made, until it does.
    notes: Mutex<HashMap<String, Vec<String>>>,
}

impl Scopes {
    fn notes(&self) -> MutexGuard<'_, HashMap<String, Vec<String>>> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Crew {
    /// The task changed files: after a run, and before a merge.
    pub(super) async fn record_paths(&self, id: &str) {
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return;
        };
        // The goal's own worktree holds everyone's work: nothing in it is one task's.
        let has_own = task.workspace == CrewWorkspace::Own && task.branch.is_some();
        if !has_own || task.base.is_none() {
            return;
        }
        let Ok(goal) = self.goal_git(&task.goal) else {
            return;
        };
        // What was recorded before stays when git cannot say now.
        let Ok(files) = self.repos.files(goal, TaskGit::of(&task)).await else {
            return;
        };
        let changed: BTreeSet<String> = files
            .iter()
            .flat_map(|file| paths::named(&file.path))
            .collect();
        let changed: Vec<String> = changed.into_iter().collect();
        let (wanted, kept) = (id.to_owned(), changed.clone());
        let saved = self
            .store
            .call(move |store| store.set_crew_task_paths(&wanted, &kept))
            .await;
        if let Err(error) = saved {
            tracing::warn!(task = id, code = %error.code, "could not keep the files a task changed");
        }
        self.notice_overlaps(id);
        let outside = paths::outside(&changed, &task.scope);
        self.show_outside(id, &outside);
        self.tell_outside(&task, outside).await;
    }

    fn show_outside(&self, id: &str, outside: &[String]) {
        let shown: Vec<String> = outside.iter().take(MAX_CREW_WARNINGS).cloned().collect();
        let is_new = self.edit(id, |task| {
            let is_new = task.live.outside_scope != shown;
            task.live.outside_scope = shown;
            is_new
        });
        if is_new == Some(true) {
            self.publish_task(id);
        }
    }

    /// Tells the lead of files outside the scope that it has not heard of.
    async fn tell_outside(&self, task: &Task, outside: Vec<String>) {
        if outside.is_empty() {
            return;
        }
        let (key, files) = (format!("outside:{}", task.id), outside.clone());
        let is_news = self
            .store
            .call(move |store| {
                let mut told: BTreeSet<String> = store
                    .crew_mark(&key)?
                    .and_then(|kept| serde_json::from_str(&kept).ok())
                    .unwrap_or_default();
                let before = told.len();
                told.extend(files.into_iter().take(MAX_TOLD));
                let is_news = told.len() > before && before < MAX_TOLD;
                if is_news {
                    store.set_crew_mark(&key, &serde_json::to_string(&told).unwrap_or_default())?;
                }
                Ok(is_news)
            })
            .await;
        if !matches!(is_news, Ok(true)) {
            return;
        }
        let mut listed: Vec<String> = outside.iter().take(MAX_CREW_WARNINGS).cloned().collect();
        if outside.len() > listed.len() {
            listed.push(format!("… and {} more", outside.len() - listed.len()));
        }
        let news = News::OutsideScope {
            task: task.id.clone(),
            title: task.title.clone(),
            member: task.member_name.clone(),
            files: listed,
        };
        self.tell(&task.goal, news, true).await;
    }

    /// Keeps what `start` is to tell the lead about a task it made.
    pub(in crate::crew) fn note_warnings(&self, id: &str, warnings: Vec<String>) {
        if warnings.is_empty() {
            return;
        }
        let mut notes = self.scopes.notes();
        // Only calls whose answer never came leave theirs behind.
        if notes.len() >= MAX_NOTED {
            notes.clear();
        }
        notes.entry(id.to_owned()).or_default().extend(warnings);
    }

    /// What `start` tells the lead about a task it just made (a spec missing parts, variants,
    /// overlaps).
    pub(super) fn start_warnings(&self, id: &str) -> Vec<String> {
        let mut warnings = self.scopes.notes().remove(id).unwrap_or_default();
        let state = self.state();
        let Some(task) = state.tasks.get(id) else {
            return warnings;
        };
        if !task.live.overlaps.is_empty() {
            let mut named: Vec<String> = task
                .live
                .overlaps
                .iter()
                .take(MAX_NAMED)
                .map(|other| match state.tasks.get(other) {
                    Some(found) => format!("{other} ({})", found.title),
                    None => other.clone(),
                })
                .collect();
            if task.live.overlaps.len() > named.len() {
                named.push(format!("{} more", task.live.overlaps.len() - named.len()));
            }
            warnings.push(format!(
                "its scope overlaps that of {}: their changes may conflict",
                named.join(", ")
            ));
        }
        warnings
    }

    /// Works out again which unclosed tasks of the project have overlapping scopes, and tells of
    /// those whose answer changed.
    pub(in crate::crew) fn refresh_overlaps(&self, project: &str) {
        let changed = self.state().set_overlaps(project);
        for id in changed {
            self.publish_task(&id);
        }
    }

    /// After a start: what the stored files say is outside each open task's scope, and which
    /// scopes overlap. Nothing is told: that was when it happened.
    pub(super) async fn restore_scopes(&self) {
        let scoped: Vec<(String, String, Vec<String>)> = self
            .state()
            .tasks
            .values()
            .filter(|task| task.state != CrewTaskState::Closed && !task.scope.is_empty())
            .map(|task| (task.id.clone(), task.project.clone(), task.scope.clone()))
            .collect();
        if scoped.is_empty() {
            return;
        }
        let wanted: Vec<String> = scoped.iter().map(|(id, ..)| id.clone()).collect();
        let recorded = self
            .store
            .call(move |store| {
                wanted
                    .iter()
                    .map(|id| store.crew_task_paths(id))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await;
        match recorded {
            Ok(recorded) => {
                for ((id, _, scope), changed) in scoped.iter().zip(recorded) {
                    self.show_outside(id, &paths::outside(&changed, scope));
                }
            }
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the files tasks changed");
            }
        }
        let projects: BTreeSet<&String> = scoped.iter().map(|(_, project, _)| project).collect();
        for project in projects {
            self.refresh_overlaps(project);
        }
    }
}
