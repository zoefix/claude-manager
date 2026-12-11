//! A goal's branch and its tasks' (`docs/crew.md`〈git〉). Everything runs as git in the Linux of
//! an account of the project, through the old implementation's checked commands
//! (`team::git`, `team::integration::commands`); no project hook runs on this computer.

mod behind;
mod clean;
mod diff;
mod fork;
mod gone;
mod handoff;
mod head;
mod hunks;
mod land;
mod leftovers;
mod mark;
mod merge;
mod moving;
mod pin;
mod place;
mod plain;
mod remove;
mod scan;
mod spare;
mod start;
mod state;
mod sweep;
#[cfg(test)]
mod tests;
mod trees;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;
use cm_proto::{CrewChanges, CrewTaskState, CrewWorkspace, TeamChangedFile, TeamMemberRef};
use futures::future::BoxFuture;

pub(super) use self::plain::is_plain;
pub(super) use self::scan::{Managed, branch_on_disk, managed};
pub(super) use self::trees::{Compare, Confirmed, Diffed, Ready, Removal, Trees};
use super::board::Task;
use crate::store_handle::StoreHandle;
use crate::team::git::Git;
use crate::team::{Linux, Team, folders};

/// What git needs to know of a goal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GoalGit {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) folder: String,
    /// The project's folders: the goal's must be in one.
    pub(super) folders: Vec<String>,
    pub(super) placed: GoalPlaced,
    /// A task works in its worktree now.
    pub(super) is_worktree_used: bool,
    /// The project keeps the worktrees of merged tasks.
    pub(super) keeps_merged: bool,
    /// The account that leads it, then the project's, in the order they are tried.
    pub(super) accounts: Vec<InstanceId>,
}

/// A goal's branch and worktree, once it has them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GoalPlaced {
    pub(super) repository: Option<String>,
    pub(super) branch: Option<String>,
    pub(super) base: Option<String>,
    pub(super) work_branch: Option<String>,
    pub(super) worktree: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct TaskGit {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) member: String,
    pub(super) workspace: CrewWorkspace,
    pub(super) branch: Option<String>,
    pub(super) base: Option<String>,
    pub(super) worktree: Option<String>,
    /// A fork whose branch is not made yet: the original's commit to make it at.
    pub(super) from: Option<String>,
    /// Closed or handed in: its work may be on the goal's or the work branch already.
    pub(super) is_finished: bool,
    /// It reviews another's work: what it changes is counted from where it starts.
    pub(super) is_review: bool,
}

impl TaskGit {
    pub(super) fn of(task: &Task) -> Self {
        let from = fork::unmade_from(task);
        Self {
            id: task.id.clone(),
            title: task.title.clone(),
            member: task.member_name.clone(),
            workspace: task.workspace,
            branch: task.branch.clone(),
            base: task.base.clone().filter(|_| from.is_none()),
            worktree: task.worktree.clone(),
            from,
            is_finished: task.state == CrewTaskState::Closed || super::handin::is_pending(task),
            is_review: task.review.is_some(),
        }
    }
}

/// Where a task works.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    pub(super) goal: GoalPlaced,
    pub(super) repository: PathBuf,
    pub(super) worktree: PathBuf,
    /// Its own branch and where it starts; none in the goal's worktree.
    pub(super) branch: Option<String>,
    pub(super) base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Merged {
    Done {
        commit: String,
        cleaned: Cleaned,
    },
    /// Its branch has nothing the goal's lacks.
    Nothing(Cleaned),
    /// The files; the goal's branch is as it was.
    Conflict(Vec<String>),
}

/// What taking a worktree away came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cleaned {
    /// The worktree is not there any more.
    pub(super) is_gone: bool,
    /// What is still there, in plain words.
    pub(super) kept: Option<String>,
}

impl Cleaned {
    pub(super) const GONE: Self = Self {
        is_gone: true,
        kept: None,
    };

    fn kept(why: String) -> Self {
        Self {
            is_gone: false,
            kept: Some(why),
        }
    }
}

/// What a clean-up in the background came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Swept {
    Cleaned(Cleaned),
    /// The worktree is used again, or no account that may do it runs: nothing is started for it.
    NotNow,
}

/// Whether what is worked on in the background is still nobody's; asked once nothing can begin
/// to use it any more.
pub(super) type Still = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keeping {
    Nothing,
    Branch,
}

/// What committing a task's leftovers came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Committed {
    pub(super) is_committed: bool,
    /// What is in no commit, in plain words.
    pub(super) left_out: Option<String>,
}

/// How a goal's branch stands to the work branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Standing {
    pub(super) into: String,
    pub(super) ahead: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Landed {
    Done {
        into: String,
        commit: String,
    },
    Nothing {
        into: String,
    },
    /// Only a person can unblock it.
    Blocked {
        into: String,
        problem: cm_proto::CrewLandingProblem,
        files: Vec<String>,
    },
}

/// The git of goals and tasks. Merging and landing one goal never overlap; goals do not wait
/// for each other.
pub(super) trait Repos: Trees + Send + Sync {
    /// The account whose Linux would run the goal's git now; nothing is started for it.
    fn account(&self, goal: GoalGit) -> BoxFuture<'_, Option<InstanceId>>;
    /// The task's worktree and branch, made when they are not there.
    fn place(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Placed, String>>;
    fn merge(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Merged, String>>;
    /// Takes the task's worktree away (and its branch): what is still there, if anything.
    fn clean(
        &self,
        goal: GoalGit,
        task: TaskGit,
        keeping: Keeping,
    ) -> BoxFuture<'_, Result<Cleaned, String>>;
    /// Takes a closed task's worktree away, or with no task an archived goal's. Branches stay,
    /// but a merged task's that the goal's branch has.
    fn sweep(
        &self,
        goal: GoalGit,
        task: Option<(TaskGit, bool)>,
        still: Still,
    ) -> BoxFuture<'_, Result<Swept, String>>;
    /// Commits what a task that reported left uncommitted, to its own branch.
    fn commit(
        &self,
        goal: GoalGit,
        task: TaskGit,
        still: Still,
    ) -> BoxFuture<'_, Result<Committed, String>>;
    fn changes(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<CrewChanges, String>>;
    fn files(
        &self,
        goal: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<Vec<TeamChangedFile>, String>>;
    /// `None` without a branch or a work branch.
    fn standing(&self, goal: GoalGit) -> BoxFuture<'_, Result<Option<Standing>, String>>;
    /// The files the goal's branch changed since it and the task's branch last met: what the
    /// task has not taken in. None without a branch of its own.
    fn behind(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Vec<String>, String>>;
    /// A mark of where the task's worktree stands, its commit and what is not committed: another
    /// one means it changed. `None` without a worktree; no Linux is started for it.
    fn mark(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Option<String>, String>>;
    /// Puts the task's worktree at `commit`, what it holds of its own dropped: a verifier's,
    /// as a round starts. Nothing while it has none.
    fn pin(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<(), String>>;
    fn land(&self, goal: GoalGit) -> BoxFuture<'_, Result<Landed, String>>;
    /// Who commits in `worktree` as `worker`, when git there does not know: for its program.
    fn identity(
        &self,
        goal: GoalGit,
        worktree: PathBuf,
        worker: TeamMemberRef,
        member: String,
    ) -> BoxFuture<'_, Vec<(String, String)>>;
    /// Makes the project's folder known to the account that works in it.
    fn share(
        &self,
        goal: GoalGit,
        repository: PathBuf,
        worker: TeamMemberRef,
        leader: Option<InstanceId>,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<(), String>>;
    /// Whether the task's branch, or where it starts, holds commits of its goal's (`from`)
    /// that the work branch `to` lands in lacks: they would go along to that goal.
    fn holds_unlanded(
        &self,
        from: GoalGit,
        to: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<bool, String>>;
}

/// What comes with a merge, as it is said, for the tests of each end that says or reads it.
#[cfg(test)]
pub(in crate::crew) fn merge_notes() -> serde_json::Value {
    const NOTES: &str =
        include_str!("../../../../../apps/desktop/src/features/claudeChat/crew/mergeNotes.json");
    serde_json::from_str(NOTES).expect("JSON")
}

/// Git in the accounts' Linux.
pub(super) struct LinuxRepos {
    store: StoreHandle,
    linux: Arc<dyn Linux>,
    team: Arc<Team>,
    goals: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// One goal's repository and the account whose Linux runs git there now.
struct Site<'a> {
    repos: &'a LinuxRepos,
    account: InstanceId,
    repository: PathBuf,
    origin: String,
}

impl Site<'_> {
    fn git(&self) -> Git<'_> {
        Git {
            linux: self.repos.linux.as_ref(),
            account: self.account,
            origin: self.origin.clone(),
        }
    }

    fn repo<'p>(&'p self, path: &'p Path) -> crate::team::integration::commands::Repo<'p> {
        crate::team::integration::commands::Repo {
            git: self.git(),
            path,
        }
    }

    fn here(&self) -> crate::team::integration::commands::Repo<'_> {
        self.repo(&self.repository)
    }
}

impl LinuxRepos {
    pub(super) fn new(store: StoreHandle, linux: Arc<dyn Linux>, team: Arc<Team>) -> Self {
        Self {
            store,
            linux,
            team,
            goals: Mutex::default(),
        }
    }

    fn lock(&self, goal: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut goals = self.goals.lock().unwrap_or_else(PoisonError::into_inner);
        // One nobody holds is made again when it is needed.
        goals.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(goals.entry(goal.to_owned()).or_default())
    }

    /// The goal's repository, and an account of the project that may change it, up.
    async fn site(&self, goal: &GoalGit) -> Result<Site<'_>, String> {
        let site = self.site_now(goal).await?;
        self.linux.prepare(site.account).await?;
        Ok(site)
    }

    /// Like [`Self::site`] without starting any account.
    async fn site_up(&self, goal: &GoalGit) -> Result<Site<'_>, String> {
        let site = self.site_now(goal).await?;
        match self.linux.running_since(site.account) {
            Some(_) => Ok(site),
            None => Err("no account of the project runs now".into()),
        }
    }

    async fn site_now(&self, goal: &GoalGit) -> Result<Site<'_>, String> {
        let (instances, shared) = self
            .store
            .call(|store| Ok((store.list_instances()?, store.list_folders()?)))
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let (folder, of_project) = (PathBuf::from(&goal.folder), goal.folders.clone());
        let repository = {
            let shared = shared.clone();
            tokio::task::spawn_blocking(move || folders::team_place(&folder, &shared, &of_project))
                .await
                .map_err(|_| "the goal's folder could not be checked".to_owned())??
        };
        let candidates: Vec<InstanceId> = goal
            .accounts
            .iter()
            .copied()
            .filter(|account| instances.iter().any(|instance| instance.id == *account))
            .filter(|account| folders::can_write_at(&repository, &shared, *account))
            .collect();
        // One already up first: no Linux boots for a git command while another may run it.
        let account = candidates
            .iter()
            .copied()
            .find(|account| self.linux.running_since(*account).is_some())
            .or_else(|| candidates.first().copied())
            .ok_or_else(|| {
                format!(
                    "no account of the project may change {}; git needs one (share the folder with a pilot or a member account)",
                    folders::shown(&repository)
                )
            })?;
        Ok(Site {
            repos: self,
            account,
            repository,
            origin: format!("crew:{}", goal.id),
        })
    }
}

/// An object id as a person, a command or git writes it, whole or abbreviated: nothing git would
/// read as another revision.
pub(super) fn is_object_id(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A path as Linux sees it.
fn guest(path: &Path) -> Result<String, String> {
    cm_instance::guest_path(path)
        .ok_or_else(|| "the worktree's path cannot be reached from the sandbox".to_owned())
}

/// `<repository>/.claude/worktrees/<name>`.
fn worktree_path(repository: &Path, name: &str) -> PathBuf {
    let mut path = repository.to_owned();
    path.extend([".claude", "worktrees", name]);
    path
}

/// A worktree path the daemon made: one of the repository's own, named `cm-…`. Compared as
/// Linux sees them: Windows has more than one way to write a path.
fn is_ours(repository: &Path, worktree: &Path) -> bool {
    let Some(name) = worktree.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let is_named = name.starts_with("cm-")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    is_named
        && guest(worktree).is_ok_and(|found| {
            guest(&worktree_path(repository, name)).is_ok_and(|ours| ours == found)
        })
}

/// A branch the daemon made: only these are ever deleted.
fn is_our_branch(branch: &str) -> bool {
    branch.starts_with("cm/") && crate::team::integration::commands::is_branch_name(branch)
}
