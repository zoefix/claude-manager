//! A goal's git as the crew keeps it: where its branch is, how it stands to the work branch, and
//! landing it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewGoal, CrewLanding, CrewLandingDismissed, CrewLandingProblem, CrewLandingState,
    CrewWorkspace, TeamMemberRef,
};
use jiff::Timestamp;

use super::Crew;
use super::actions::By;
use super::board::Task;
use super::git::{GoalGit, GoalPlaced, Landed, Standing, TaskGit};
use super::goals::{Goal, goal_not_found};

/// How long the person's setting aside waits for git to say where the goal's branch is.
const DISMISS_LIMIT: Duration = Duration::from_secs(5);

impl Crew {
    /// What git needs to know of a goal.
    pub(super) fn goal_git(&self, goal: &str) -> Result<GoalGit, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        let project = state
            .project(&found.project)
            .ok_or_else(|| super::directory::project_not_found(&found.project))?;
        let lead = found.lead.iter().filter_map(TeamMemberRef::account);
        let mut accounts: Vec<InstanceId> = lead.collect();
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
        let counting = self.edit(id, |task| {
            task.branch.as_ref()?;
            task.live.counts += 1;
            Some(task.clone())
        });
        let Some(task) = counting.flatten() else {
            return;
        };
        let crew = Arc::clone(self);
        self.spawn(async move {
            let Ok(goal) = crew.goal_git(&task.goal) else {
                return;
            };
            let Ok(changes) = crew.repos.changes(goal, TaskGit::of(&task)).await else {
                return;
            };
            let count = task.live.counts;
            let is_new = crew.edit(&task.id, |found| {
                // A later count may be over first.
                if count <= found.live.counted {
                    return false;
                }
                found.live.counted = count;
                found.changes.replace(changes) != Some(changes)
            });
            if is_new == Some(true) {
                crew.keep(&task.id).await;
            }
        });
    }

    /// Gives the folder to the account that is to work on the task.
    pub(super) async fn share_with(&self, task: &Task, repository: &Path) -> Result<(), String> {
        if task.worker.account().is_none() {
            return Ok(());
        }
        let leader = self
            .state()
            .goals
            .get(&task.goal)
            .and_then(|goal| goal.lead.as_ref()?.account());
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
        // The person's own try asks anew; 駕駛員's does not undo what they set aside.
        let dismissed = landing
            .as_ref()
            .and_then(|landing| landing.dismissed.clone())
            .filter(|_| by == By::Lead);
        self.change_goal(goal, |found| {
            found.landing = Some(CrewLanding {
                state: CrewLandingState::Landing,
                dismissed,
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
        let dismissed = self.still_dismissed(goal, problem).await;
        self.change_goal(goal, |found| {
            found.landing = Some(CrewLanding {
                state: CrewLandingState::Blocked,
                problem: Some(problem),
                files,
                dismissed,
                ..open_landing(into, ahead)
            });
        })
        .await
    }

    /// What the person set aside, when `problem` is still all there is to say.
    async fn still_dismissed(
        &self,
        goal: &str,
        problem: CrewLandingProblem,
    ) -> Option<CrewLandingDismissed> {
        let landing = self.state().goals.get(goal)?.landing.clone()?;
        let dismissed = landing.dismissed.clone()?;
        if dismissed.problem != problem {
            return None;
        }
        let is_more = self
            .standing_soon(goal)
            .await
            .is_some_and(|standing| has_more(&landing, &standing));
        (!is_more).then_some(dismissed)
    }

    /// The person sets aside what blocks the goal's landing: nothing brings it up to them until
    /// something else is in the way or the goal's branch has another commit.
    pub(super) async fn dismiss_landing(&self, goal: &str) -> Result<CrewGoal, ApiError> {
        let nothing = || {
            ApiError::invalid_request("nothing the person may set aside blocks the goal's landing")
                .with_param("reason", "not_now")
        };
        let seen = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            in_the_way(found).ok_or_else(nothing)?
        };
        let commit = self
            .standing_soon(goal)
            .await
            .map(|standing| standing.commit);
        let mut is_set = false;
        let view = self
            .change_goal(goal, |found| {
                // 駕駛員 may have tried again meanwhile and met something else.
                if in_the_way(found) == Some(seen)
                    && let Some(landing) = &mut found.landing
                {
                    landing.dismissed = Some(CrewLandingDismissed {
                        problem: seen,
                        commit,
                        at: Timestamp::now(),
                    });
                    is_set = true;
                }
            })
            .await?;
        if is_set { Ok(view) } else { Err(nothing()) }
    }

    /// How the goal's branch stands, where git says so soon; no Linux is started for it.
    async fn standing_soon(&self, goal: &str) -> Option<Standing> {
        let git = self.goal_git(goal).ok()?;
        tokio::time::timeout(DISMISS_LIMIT, self.repos.standing(git))
            .await
            .ok()?
            .ok()?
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
        dismissed: None,
    }
}

/// What blocks the goal's landing that the person may set aside: whether they agree to it is a
/// question, which stays.
fn in_the_way(goal: &Goal) -> Option<CrewLandingProblem> {
    let landing = goal.landing.as_ref()?;
    landing.problem.filter(|problem| {
        landing.state == CrewLandingState::Blocked && *problem != CrewLandingProblem::AskFirst
    })
}

/// Whether the goal's branch has more to land than `landing` tells of. The commit the person set
/// it aside at says so better than the count, which the work branch changes too.
fn has_more(landing: &CrewLanding, standing: &Standing) -> bool {
    let commit = landing
        .dismissed
        .as_ref()
        .and_then(|dismissed| dismissed.commit.as_deref());
    standing.ahead > 0
        && match commit {
            Some(commit) => commit != standing.commit,
            None => landing.ahead != standing.ahead,
        }
}

/// More to land opens a landing again, one the person set aside too; what it was stays otherwise.
fn stand(goal: &mut Goal, standing: &Standing) {
    let mut landing = goal
        .landing
        .take()
        .unwrap_or_else(|| open_landing(standing.into.clone(), 0));
    if landing.state != CrewLandingState::Landing && has_more(&landing, standing) {
        landing.state = CrewLandingState::Open;
        landing.dismissed = None;
    }
    landing.into.clone_from(&standing.into);
    landing.ahead = standing.ahead;
    goal.landing = Some(landing);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dismissed(commit: Option<&str>) -> CrewLanding {
        CrewLanding {
            state: CrewLandingState::Blocked,
            problem: Some(CrewLandingProblem::Dirty),
            dismissed: Some(CrewLandingDismissed {
                problem: CrewLandingProblem::Dirty,
                commit: commit.map(str::to_owned),
                at: Timestamp::UNIX_EPOCH,
            }),
            ..open_landing("main".into(), 2)
        }
    }

    fn standing(ahead: u32, commit: &str) -> Standing {
        Standing {
            into: "main".into(),
            ahead,
            commit: commit.into(),
        }
    }

    #[test]
    fn a_branch_has_more_by_its_commit_or_else_by_the_count() {
        let known = dismissed(Some("aaa"));
        assert!(!has_more(&known, &standing(2, "aaa")));
        assert!(
            !has_more(&known, &standing(1, "aaa")),
            "part landed by hand"
        );
        assert!(has_more(&known, &standing(2, "bbb")), "written anew");
        assert!(!has_more(&known, &standing(0, "bbb")), "nothing to land");
        let unknown = dismissed(None);
        assert!(!has_more(&unknown, &standing(2, "aaa")));
        assert!(has_more(&unknown, &standing(3, "bbb")));
        let open = open_landing("main".into(), 2);
        assert!(!has_more(&open, &standing(2, "bbb")));
        assert!(has_more(&open, &standing(3, "bbb")));
    }
}
