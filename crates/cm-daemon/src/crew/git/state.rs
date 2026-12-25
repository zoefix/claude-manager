//! What a task changed, and giving its folder to the account that works on it.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{CrewBranches, CrewChanges, CrewWorkspace, TeamChangedFile, TeamMemberRef};
use cm_store::TaskShare;
use futures::future::BoxFuture;

use super::looks::Asked;
use super::place::task_place;
use super::start::{self, Start};
use super::{
    Cleaned, Committed, GoalGit, Keeping, Landed, LinuxRepos, Merged, Placed, Repos, Site,
    Standing, Still, Swept, TaskGit, Urgency,
};
use crate::crew::folder::{self, Need};
use crate::team::git::{Git, failed};
use crate::team::linux::FolderShare;
use crate::team::naming;
use crate::team::worktrees::WORKTREE_LIMIT;

impl LinuxRepos {
    /// What the task's branch (and worktree) has that its start lacks.
    async fn changed(
        &self,
        goal: GoalGit,
        task: TaskGit,
        urgency: Urgency,
    ) -> Result<Vec<TeamChangedFile>, String> {
        let Some(base) = task
            .base
            .clone()
            .filter(|_| task.workspace == CrewWorkspace::Own)
        else {
            return Ok(Vec::new());
        };
        let site = self.site_up(&goal).await?;
        let (worktree, branch) = task_place(&site.repository, &task);
        let listed = self.listed(&site, &worktree).await?;
        let (cwd, head, asked) = match listed.filter(|listed| !listed.is_prunable) {
            Some(listed) => {
                let asked = site.asking(&worktree).await;
                let head = site.head_of(&worktree, &listed).await?;
                (worktree, head, Some(asked))
            }
            None => (
                site.repository.clone(),
                site.here().branch_commit(&branch).await?,
                None,
            ),
        };
        let starts = match head.as_deref() {
            Some(head) => {
                let found =
                    start::find(&site, &goal, Some(base.as_str()), head, task.is_finished).await?;
                match found {
                    Start::At(start) => vec![start],
                    Start::Apart(starts) => starts,
                    Start::Unknown => vec![base],
                }
            }
            None => vec![base],
        };
        let tip = head.unwrap_or_else(|| format!("refs/heads/{branch}"));
        let mut lists = Vec::new();
        for start in starts {
            // In its worktree, what is not committed yet counts too.
            let range = if asked.is_some() {
                start
            } else {
                format!("{start}..{tip}")
            };
            lists.push(numstat(&site, &cwd, &range, asked.as_ref(), urgency).await?);
        }
        Ok(start::in_each(lists))
    }

    async fn has_identity(&self, goal: &GoalGit, worktree: &Path, worker: &TeamMemberRef) -> bool {
        match worker.account() {
            // Its own Linux, which its program starts in.
            Some(account) => {
                let git = Git {
                    linux: self.linux.as_ref(),
                    account,
                    origin: format!("crew:{}", goal.id),
                };
                self.linux.prepare(account).await.is_ok() && git.has_identity(worktree).await
            }
            None => match self.site(goal).await {
                Ok(site) => self.team.agent_has_identity(&site.git(), worktree).await,
                Err(_) => false,
            },
        }
    }

    async fn share_folder(
        &self,
        goal: GoalGit,
        repository: PathBuf,
        account: InstanceId,
        leader: Option<InstanceId>,
        task: TaskGit,
    ) -> Result<(), String> {
        let shared = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let folder = match folder::need(&repository, &goal.folders, &shared, account) {
            Need::Nothing => return Ok(()),
            Need::Give(folder) => folder,
            Need::Wider(_) => {
                return Err("its account may not use the project's folder; the person lets it use the wider shared folder around it, on the task".into());
            }
            Need::NotShared => {
                return Err("the goal's folder is not a shared folder any more".into());
            }
        };
        self.linux
            .share_folder(FolderShare {
                folder: folder.folder.id,
                account,
                task: TaskShare {
                    leader: leader.unwrap_or(account),
                    job: task.id,
                    label: task.title,
                },
            })
            .await
    }
}

/// `asked`: about the files of the worktree `cwd`, not between commits.
async fn numstat(
    site: &Site<'_>,
    cwd: &Path,
    range: &str,
    asked: Option<&Asked>,
    urgency: Urgency,
) -> Result<Vec<TeamChangedFile>, String> {
    let command = ["--no-optional-locks", "diff", "--numstat", range, "--"];
    let repo = site.here();
    let git = repo.run(cwd, &command, WORKTREE_LIMIT);
    let ran = site.look(cwd, &command, asked, urgency, git).await?;
    if ran.code != Some(0) {
        return Err(failed("git diff", &ran));
    }
    Ok(Git::changed_files(&ran.stdout))
}

fn summed(files: &[TeamChangedFile]) -> CrewChanges {
    let total = |count: fn(&TeamChangedFile) -> Option<u32>| {
        files
            .iter()
            .filter_map(count)
            .fold(0_u32, u32::saturating_add)
    };
    CrewChanges {
        files: u32::try_from(files.len()).unwrap_or(u32::MAX),
        insertions: total(|file| file.added),
        deletions: total(|file| file.removed),
    }
}

impl Repos for LinuxRepos {
    fn account(&self, goal: GoalGit) -> BoxFuture<'_, Option<InstanceId>> {
        Box::pin(async move { Some(self.site_now(&goal).await.ok()?.account) })
    }

    fn place(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Placed, String>> {
        Box::pin(self.place_task(goal, task))
    }

    fn merge(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Merged, String>> {
        Box::pin(self.merge_task(goal, task))
    }

    fn clean(
        &self,
        goal: GoalGit,
        task: TaskGit,
        keeping: Keeping,
    ) -> BoxFuture<'_, Result<Cleaned, String>> {
        Box::pin(self.clean_closed(goal, task, keeping))
    }

    fn sweep(
        &self,
        goal: GoalGit,
        task: Option<(TaskGit, bool)>,
        still: Still,
    ) -> BoxFuture<'_, Result<Swept, String>> {
        Box::pin(async move {
            match task {
                Some((task, is_merged)) => self.sweep_task(&goal, &task, is_merged, &still).await,
                None => self.sweep_goal(&goal, &still).await,
            }
        })
    }

    fn commit(
        &self,
        goal: GoalGit,
        task: TaskGit,
        still: Still,
    ) -> BoxFuture<'_, Result<Committed, String>> {
        Box::pin(self.commit_reported(goal, task, still))
    }

    fn changes(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<CrewChanges, String>> {
        Box::pin(async move {
            let files = self.changed(goal, task, Urgency::Background).await?;
            Ok(summed(&files))
        })
    }

    fn files(
        &self,
        goal: GoalGit,
        task: TaskGit,
        urgency: Urgency,
    ) -> BoxFuture<'_, Result<Vec<TeamChangedFile>, String>> {
        Box::pin(self.changed(goal, task, urgency))
    }

    fn behind(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Vec<String>, String>> {
        Box::pin(self.behind_task(goal, task))
    }

    fn mark(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Option<String>, String>> {
        Box::pin(self.mark_of(goal, task))
    }

    fn pin(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(self.pin_to(goal, task, commit))
    }

    fn standing(&self, goal: GoalGit) -> BoxFuture<'_, Result<Option<Standing>, String>> {
        Box::pin(self.standing_of(goal))
    }

    fn land(&self, goal: GoalGit) -> BoxFuture<'_, Result<Landed, String>> {
        Box::pin(self.land_goal(goal))
    }

    fn identity(
        &self,
        goal: GoalGit,
        worktree: PathBuf,
        worker: TeamMemberRef,
        member: String,
    ) -> BoxFuture<'_, Vec<(String, String)>> {
        Box::pin(async move {
            if self.has_identity(&goal, &worktree, &worker).await {
                Vec::new()
            } else {
                naming::git_identity(&member, &naming::slug(&member, "member"))
            }
        })
    }

    fn share(
        &self,
        goal: GoalGit,
        repository: PathBuf,
        worker: TeamMemberRef,
        leader: Option<InstanceId>,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            match worker.account() {
                Some(account) => {
                    self.share_folder(goal, repository, account, leader, task)
                        .await
                }
                None => Ok(()),
            }
        })
    }

    fn holds_unlanded(
        &self,
        from: GoalGit,
        to: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<bool, String>> {
        Box::pin(self.unlanded_of(from, to, task))
    }

    fn branches(
        &self,
        folder: String,
        folders: Vec<String>,
    ) -> BoxFuture<'_, Result<Option<CrewBranches>, String>> {
        Box::pin(self.branches_of(folder, folders))
    }
}
