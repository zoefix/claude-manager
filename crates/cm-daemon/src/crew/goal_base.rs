//! Where a goal's branch starts (`docs/crew.md`〈git〉): a local branch the person or a pilot
//! chose, which can change until the branch is made; else the branch its folder is on when its
//! first task starts. The goal lands in that branch too.

use cm_proto::{ApiError, CrewBranches, CrewBranchesQuery};
use jiff::Timestamp;

use super::Crew;
use super::directory::Project;
use super::directory::validate::invalid;
use super::goals::goal_not_found;
use crate::team::integration::commands::is_branch_name;

/// Claude Manager's own branches come and go.
fn is_ours(branch: &str) -> bool {
    branch.starts_with("cm/")
}

impl Crew {
    /// `crew.branches`, without Claude Manager's own.
    pub(crate) async fn branches(
        &self,
        query: CrewBranchesQuery,
    ) -> Result<CrewBranches, ApiError> {
        let project = self.project(&query.project)?;
        let folder = Self::goal_folder(&project, query.folder.as_deref())?;
        let found = self
            .repos
            .branches(folder, project.view.folders.clone())
            .await
            .map_err(|why| invalid("folder", "no_repository", why))?
            .unwrap_or_default();
        Ok(CrewBranches {
            branches: found
                .branches
                .into_iter()
                .filter(|name| !is_ours(name))
                .collect(),
            ..found
        })
    }

    /// `base` for a goal in `folder` of `project`: a local branch there; none for an empty one.
    /// When git's files cannot be read here, the goal's first task finds out.
    pub(super) async fn chosen_base(
        &self,
        project: &Project,
        folder: &str,
        base: &str,
    ) -> Result<Option<String>, ApiError> {
        let base = base.trim();
        if base.is_empty() {
            return Ok(None);
        }
        if !is_branch_name(base) {
            return Err(invalid(
                "base",
                "invalid",
                "give the name of a local branch of the folder's repository",
            ));
        }
        if is_ours(base) {
            return Err(invalid(
                "base",
                "ours",
                "Claude Manager's own branches (cm/…) come and go: start from another",
            ));
        }
        let found = self
            .repos
            .branches(folder.to_owned(), project.view.folders.clone())
            .await
            .map_err(|why| invalid("base", "no_repository", why))?;
        if found.is_some_and(|found| !found.branches.iter().any(|name| name == base)) {
            return Err(invalid(
                "base",
                "not_found",
                format!("the folder's repository has no local branch {base}"),
            ));
        }
        Ok(Some(base.to_owned()))
    }

    /// Where `goal` starts from now on; empty: the folder's branch when its first task starts.
    /// Refused once its branch is made, or while its first task is being started.
    pub(super) async fn change_base(&self, goal: &str, base: &str) -> Result<(), ApiError> {
        let (project, folder) = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            (found.project.clone(), found.folder.clone())
        };
        let project = self.project(&project)?;
        let base = self.chosen_base(&project, &folder, base).await?;
        {
            let mut state = self.state();
            let is_starting = state
                .tasks
                .values()
                .any(|task| task.goal == goal && task.live.run.is_some());
            let found = state
                .goals
                .get_mut(goal)
                .ok_or_else(|| goal_not_found(goal))?;
            if found.branch.is_some() || is_starting {
                return Err(already_made(found.work_branch.as_deref()));
            }
            if found.work_branch == base {
                return Ok(());
            }
            found.work_branch = base;
            found.updated_at = Timestamp::now();
        }
        self.keep_goal(goal).await?;
        self.publish_goal(goal);
        Ok(())
    }
}

fn already_made(from: Option<&str>) -> ApiError {
    let message = match from {
        Some(from) => format!(
            "the goal's branch is already made from {from}; where it starts cannot change any more"
        ),
        None => "the goal's branch is already made; where it starts cannot change any more".into(),
    };
    invalid("base", "already_made", message)
}
