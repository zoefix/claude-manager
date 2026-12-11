//! A goal's git as the crew keeps it: where its branch is, how it stands to the work branch, and
//! landing it.

use std::path::Path;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewGoal, CrewLanding, CrewLandingProblem, CrewLandingState, CrewWorkspace,
    TeamMemberRef,
};
use jiff::Timestamp;

use super::Crew;
use super::actions::By;
use super::board::Task;
use super::git::{GoalGit, GoalPlaced, Landed, Standing, TaskGit};
use super::goals::{Goal, goal_not_found};

impl Crew {
    /// What git needs to know of a goal.
    pub(super) fn goal_git(&self, goal: &str) -> Result<GoalGit, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        let project = state
            .project(&found.project)
            .ok_or_else(|| super::directory::project_not_found(&found.project))?;
        let mut accounts: Vec<InstanceId> = found.lead.into_iter().collect();
        for account in project.accounts() {
            if !accounts.contains(&account) {
                accounts.push(account);
            }
        }
        Ok(GoalGit {
            id: found.id.clone(),
            title: found.title.clone(),
            folder: found.folder.clone(),
            folders: project.view.folders.clone(),
            placed: GoalPlaced {
                repository: found.repository.clone(),
                branch: found.branch.clone(),
                base: found.base.clone(),
                work_branch: found.work_branch.clone(),
                worktree: found.worktree.clone(),
            },
            is_worktree_used: state.tasks.values().any(|task| {
                task.goal == goal
                    && task.workspace == CrewWorkspace::Goal
                    && task.live.run.is_some()
            }),
            keeps_merged: project.view.keep_merged_worktrees,
            accounts,
        })
    }

    /// Keeps where the goal's branch and worktree are.
    pub(super) async fn goal_placed(&self, goal: &str, placed: &GoalPlaced) {
        let is_same = self.state().goals.get(goal).is_none_or(|found| {
            found.branch == placed.branch
                && found.work_branch == placed.work_branch
                && found.worktree == placed.worktree
        });
        if is_same {
            return;
        }
        let placed = placed.clone();
        let kept = self
            .change_goal(goal, move |found: &mut Goal| {
                found.repository = placed.repository;
                found.branch = placed.branch;
                found.base = placed.base;
                found.work_branch = placed.work_branch;
                found.worktree = placed.worktree;
            })
            .await;
        if let Err(error) = kept {
            tracing::warn!(goal, code = %error.code, "could not keep a goal's branch");
        }
    }

    /// Counts again how far the goal's branch is ahead of the work branch.
    pub(super) async fn goal_changed(&self, goal: &str) {
        let Ok(git) = self.goal_git(goal) else { return };
        let asked = Timestamp::now();
        if let Ok(Some(standing)) = self.repos.standing(git).await {
            let _ = self
                .change_goal(goal, |found| stand(found, &standing))
                .await;
            // The work branch has all of the goal's: what was merged before is in it.
            if standing.ahead == 0 {
                self.mark_landed(goal, asked, Timestamp::now()).await;
            }
        }
    }

    /// Counts what the task changed, in the background.
    pub(super) fn count_changes(self: &Arc<Self>, id: &str) {
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return;
        };
        if task.branch.is_none() {
            return;
        }
        let crew = Arc::clone(self);
        self.spawn(async move {
            let Ok(goal) = crew.goal_git(&task.goal) else {
                return;
            };
            let Ok(changes) = crew.repos.changes(goal, TaskGit::of(&task)).await else {
                return;
            };
            let is_new = crew.edit(&task.id, |found| {
                found.changes.replace(changes) != Some(changes)
            });
            if is_new == Some(true) {
                crew.keep(&task.id).await;
            }
        });
    }

    /// Gives the folder to the account that is to work on the task.
    pub(super) async fn share_with(&self, task: &Task, repository: &Path) -> Result<(), String> {
        if !matches!(task.worker, TeamMemberRef::Account(_)) {
            return Ok(());
        }
        let leader = self
            .state()
            .goals
            .get(&task.goal)
            .and_then(|goal| goal.lead);
        let goal = self.goal_git(&task.goal).map_err(|error| error.message)?;
        self.repos
            .share(
                goal,
                repository.to_owned(),
                task.worker.clone(),
                leader,
                TaskGit::of(task),
            )
            .await
    }

    /// Whether the goal's project hands work in instead of landing it here.
    pub(super) fn goal_hands_in(&self, goal: &str) -> bool {
        let state = self.state();
        state
            .goals
            .get(goal)
            .and_then(|goal| state.project(&goal.project))
            .is_some_and(|project| project.view.hand_in.is_some())
    }

    /// Lands a goal on its work branch. 駕駛員 asks first when the project says so.
    pub(super) async fn land_goal_by(
        self: &Arc<Self>,
        goal: &str,
        by: By,
        agreed: bool,
    ) -> Result<CrewGoal, ApiError> {
        let git = self.goal_git(goal)?;
        if self.goal_hands_in(goal) {
            return Err(ApiError::invalid_request(
                "the project hands finished work in to its own queue, so goals are not landed here: merge each task to hand it in",
            )
            .with_param("reason", "not_now"));
        }
        let (asks, is_paused, into, landing) = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            (
                state
                    .project(&found.project)
                    .is_some_and(|project| project.view.ask_before_landing),
                state.paused.is_some(),
                found.work_branch.clone().unwrap_or_default(),
                found.landing.clone(),
            )
        };
        if is_paused {
            return Err(ApiError::invalid_request(
                "all work is paused; nothing lands until it is resumed",
            )
            .with_param("reason", "paused"));
        }
        if git.placed.branch.is_none() {
            return Err(ApiError::invalid_request(
                "the goal has no branch yet: no task of it started",
            )
            .with_param("reason", "nothing_to_land"));
        }
        let ahead = landing.as_ref().map_or(0, |landing| landing.ahead);
        let is_agreed = agreed && self.may_have_agreed(goal).await?;
        if by == By::Lead && asks && !is_agreed {
            return self
                .landing_blocked(goal, into, ahead, CrewLandingProblem::AskFirst, Vec::new())
                .await;
        }
        self.change_goal(goal, |found| {
            found.landing = Some(CrewLanding {
                state: CrewLandingState::Landing,
                ..open_landing(into.clone(), ahead)
            });
        })
        .await?;
        match self.repos.land(git).await {
            Ok(Landed::Done { into, commit }) => {
                let at = Timestamp::now();
                self.change_goal(goal, |found| {
                    found.worktree = None;
                    found.landing = Some(CrewLanding {
                        state: CrewLandingState::Landed,
                        commit: Some(commit),
                        at: Some(at),
                        by: Some(by.actor()),
                        ..open_landing(into, 0)
                    });
                })
                .await?;
                self.mark_landed(goal, at, at).await;
                self.notice_landed(goal, at);
                self.goal_view(goal)
            }
            Ok(Landed::Nothing { into }) => {
                let at = Timestamp::now();
                self.change_goal(goal, |found| {
                    found.landing = Some(CrewLanding {
                        ahead: 0,
                        ..landing.unwrap_or_else(|| open_landing(into.clone(), 0))
                    });
                })
                .await?;
                self.mark_landed(goal, at, at).await;
                Err(
                    ApiError::invalid_request(format!("{into} has everything of the goal already"))
                        .with_param("reason", "nothing_to_land"),
                )
            }
            Ok(Landed::Blocked {
                into,
                problem,
                files,
            }) => {
                self.landing_blocked(goal, into, ahead, problem, files)
                    .await
            }
            Err(problem) => {
                tracing::warn!(goal, "could not land a goal");
                self.landing_blocked(goal, into, ahead, CrewLandingProblem::Git, Vec::new())
                    .await?;
                Err(
                    ApiError::invalid_request(format!("the goal could not land: {problem}"))
                        .with_param("reason", "git"),
                )
            }
        }
    }

    async fn landing_blocked(
        &self,
        goal: &str,
        into: String,
        ahead: u32,
        problem: CrewLandingProblem,
        files: Vec<String>,
    ) -> Result<CrewGoal, ApiError> {
        self.change_goal(goal, |found| {
            found.landing = Some(CrewLanding {
                state: CrewLandingState::Blocked,
                problem: Some(problem),
                files,
                ..open_landing(into, ahead)
            });
        })
        .await
    }
}

fn open_landing(into: String, ahead: u32) -> CrewLanding {
    CrewLanding {
        state: CrewLandingState::Open,
        into,
        ahead,
        commit: None,
        at: None,
        by: None,
        problem: None,
        files: Vec::new(),
    }
}

/// More to land opens a landing again; what it was stays otherwise.
fn stand(goal: &mut Goal, standing: &Standing) {
    let landing = goal
        .landing
        .take()
        .unwrap_or_else(|| open_landing(standing.into.clone(), 0));
    let is_more = standing.ahead > 0 && standing.ahead != landing.ahead;
    goal.landing = Some(CrewLanding {
        state: if is_more && landing.state != CrewLandingState::Landing {
            CrewLandingState::Open
        } else {
            landing.state
        },
        into: standing.into.clone(),
        ahead: standing.ahead,
        ..landing
    });
}
