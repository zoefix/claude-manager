//! What a member's `report` answer says of its goal's branch (〈系統主動提醒〉 1): files the
//! goal's branch changed since the task last took it in, which the task changes too.

use cm_proto::CrewWorkspace;

use super::ignored::Ignored;
use crate::crew::Crew;
use crate::crew::git::TaskGit;

/// Most files the answer names.
const MAX_BEHIND: usize = 20;

/// Those the goal's branch changed that the task changed too, but ignored ones, in order.
pub(super) fn behind(goal: &[String], task: &[String], ignored: &Ignored) -> Vec<String> {
    let changed = ignored.counted(task);
    ignored
        .counted(goal)
        .intersection(&changed)
        .take(MAX_BEHIND)
        .cloned()
        .collect()
}

impl Crew {
    /// Files the goal's branch changed since it and the task's branch last met that the task
    /// changed too, which it has not taken in: at most 20; none when git cannot say now.
    pub(in crate::crew) async fn behind_files(&self, task: &str) -> Vec<String> {
        let found = self.state().tasks.get(task).cloned().filter(|found| {
            found.workspace == CrewWorkspace::Own && found.branch.is_some() && found.base.is_some()
        });
        let Some(found) = found else {
            return Vec::new();
        };
        let Ok(goal) = self.goal_git(&found.goal) else {
            return Vec::new();
        };
        let ignored = self.ignored_in(&found.project);
        let goal_changed = match self.repos.behind(goal, TaskGit::of(&found)).await {
            Ok(files) if !files.is_empty() => files,
            Ok(_) => return Vec::new(),
            Err(_) => {
                tracing::debug!(task, "could not read what the goal's branch changed");
                return Vec::new();
            }
        };
        let changed = self.changed_now(task).await.unwrap_or_default();
        behind(&goal_changed, &changed, &ignored)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn list(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn the_answer_names_what_both_changed_but_lock_files() {
        let ignored = Ignored::new(&["gen".to_owned()]);
        let goal = list(&["b.rs", "Cargo.lock", "a.rs", "gen/x.ts", "only-goal.rs"]);
        let task = list(&["a.rs", "Cargo.lock", "gen/x.ts", "b.rs", "only-task.rs"]);
        assert_eq!(behind(&goal, &task, &ignored), ["a.rs", "b.rs"]);
    }

    #[test]
    fn the_answer_names_twenty_at_most() {
        let many: Vec<String> = (0..30).map(|at| format!("f{at:02}.rs")).collect();
        let named = behind(&many, &many, &Ignored::new(&[]));
        assert_eq!(named.len(), MAX_BEHIND);
        assert_eq!(named[0], "f00.rs");
    }
}
