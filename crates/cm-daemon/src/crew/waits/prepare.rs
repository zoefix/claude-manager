//! What `watch` and `wait` check before anything is registered: who asks, and whether the
//! condition can be watched on this computer.

use std::path::{Path, PathBuf};

use cm_platform::ProcessIdentity;
use cm_proto::{ApiError, CrewCondition, DEFAULT_CREW_WATCHES};
use jiff::Timestamp;

use super::check::{blocking, file_mark, log_end};
use super::condition::{Kept, Mark, Wanted};
use super::hold::free_to_wait;
use super::paths::{self, Looked};
use super::repeat::Repeat;
use super::send::ThenSend;
use crate::crew::Crew;
use crate::crew::directory::validate::invalid;
use crate::crew::persist::task_not_found;
use crate::mcp::{HostJob, HostJobKind, HostJobState, JobOwner};

/// Who asks for a condition.
pub(super) struct Asker {
    pub(super) project: String,
    pub(super) goal: String,
    /// A member's task; none for the lead.
    pub(super) task: Option<String>,
    pub(super) member: Option<String>,
    pub(super) session: Option<String>,
    /// Where relative paths start: the conversation's folder.
    base: PathBuf,
}

impl Asker {
    /// Whose host jobs are its own.
    fn owner(&self) -> JobOwner {
        match &self.task {
            Some(task) => JobOwner::Member { task: task.clone() },
            None => JobOwner::Lead {
                goal: self.goal.clone(),
            },
        }
    }
}

pub(super) struct Prepared {
    pub(super) kept: Kept,
    /// What shows it holds already.
    pub(super) already: Option<String>,
}

impl Crew {
    pub(super) fn lead_asker(&self, goal: &str) -> Result<Asker, ApiError> {
        let state = self.state();
        let found = state
            .goals
            .get(goal)
            .ok_or_else(|| ApiError::not_found("goal", goal))?;
        Ok(Asker {
            project: found.project.clone(),
            goal: goal.to_owned(),
            task: None,
            member: None,
            session: None,
            base: PathBuf::from(&found.folder),
        })
    }

    pub(super) fn member_asker(&self, task: &str) -> Result<Asker, ApiError> {
        let state = self.state();
        let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
        free_to_wait(found)?;
        let folder = found
            .worktree
            .clone()
            .or_else(|| state.goals.get(&found.goal).map(|goal| goal.folder.clone()))
            .unwrap_or_default();
        Ok(Asker {
            project: found.project.clone(),
            goal: found.goal.clone(),
            task: Some(task.to_owned()),
            member: found.member.clone(),
            session: found.session.clone(),
            base: PathBuf::from(folder),
        })
    }

    /// Room for one more watch of the goal's lead, as many as its project lets it keep;
    /// members' waits do not count.
    pub(super) async fn check_room(&self, asker: &Asker) -> Result<(), ApiError> {
        let most = self
            .state()
            .project(&asker.project)
            .map_or(DEFAULT_CREW_WATCHES, |project| project.view.max_watches);
        let goal = asker.goal.clone();
        let leads = self
            .store
            .call(move |store| store.pending_crew_watches())
            .await?
            .iter()
            .filter(|watch| watch.goal == goal && watch.task.is_none())
            .count();
        if leads >= usize::try_from(most).unwrap_or(usize::MAX) {
            return Err(invalid(
                "condition",
                "too_many",
                format!(
                    "you have {leads} watches pending, the most at once the person's setting \
                     for this project allows: cancel those you no longer need (op list lists \
                     them), or add this when one ends"
                ),
            )
            .with_param("limit", most));
        }
        Ok(())
    }

    /// The condition as this computer has it now, and whether it holds already. One that goes
    /// on is told only of what comes after: a log of the lines written from now.
    pub(super) async fn prepare(
        &self,
        watch: &str,
        asker: &Asker,
        wanted: Wanted,
        repeat: Option<Repeat>,
        then_send: Option<ThenSend>,
    ) -> Result<Prepared, ApiError> {
        let roots = self
            .watched_roots(&asker.project, &asker.goal, asker.task.as_deref())
            .await;
        let mut marks = Vec::new();
        let (condition, mark) = match wanted {
            Wanted::Time(at) => (CrewCondition::Time { at }, None),
            Wanted::File(text) => {
                let path = watched_path(&text, &asker.base, &roots)?;
                let mark = marked(&path, &roots).await?;
                let path = path.display().to_string();
                (CrewCondition::File { path }, mark)
            }
            Wanted::Files(texts) => {
                let mut paths = Vec::new();
                for text in texts {
                    let path = watched_path(&text, &asker.base, &roots)?;
                    marks.push(marked(&path, &roots).await?);
                    paths.push(path.display().to_string());
                }
                (CrewCondition::Files { paths }, None)
            }
            Wanted::Log { path, contains } => {
                let path = watched_path(&path, &asker.base, &roots)?;
                marked(&path, &roots).await?;
                let path = path.display().to_string();
                (CrewCondition::Log { path, contains }, None)
            }
            Wanted::Process(pid) => {
                let found = self.own_process(asker, pid).await?;
                let mark = Mark::Process {
                    start_us: found.start_time_us,
                };
                (CrewCondition::Process { pid }, Some(mark))
            }
            Wanted::Job(id) => {
                let job = self.wanted_job(asker, &id).await?.key.to_string();
                (CrewCondition::Job { job }, None)
            }
        };
        let mut kept = Kept {
            condition,
            mark,
            marks,
            member: asker.member.clone(),
            session: asker.session.clone(),
            repeat,
            then_send,
        };
        if let Some(repeat) = &mut kept.repeat {
            if let CrewCondition::Log { path, .. } = &kept.condition {
                let (path, roots) = (PathBuf::from(path), roots.clone());
                repeat.read_to = blocking(move || log_end(&path, &roots)).await;
            }
            return Ok(Prepared {
                kept,
                already: None,
            });
        }
        let already = self
            .look(watch, &roots, &kept, Timestamp::now())
            .await
            .map(|found| found.seen);
        Ok(Prepared { kept, already })
    }

    /// The process `pid`, when a host job of the asker's own runs it: whether any other runs
    /// on this computer is not to be learned. A member's must outlive its session.
    async fn own_process(&self, asker: &Asker, pid: u32) -> Result<ProcessIdentity, ApiError> {
        let process = ProcessIdentity::of(pid).ok().flatten();
        let job = match (self.host_jobs(), &process) {
            (Some(host), Some(process)) => host.job_of_process(&asker.owner(), process).await,
            _ => None,
        };
        let (Some(process), Some(job)) = (process, job) else {
            return Err(invalid(
                "pid",
                "unknown",
                format!(
                    "no host job of yours runs a process {pid}: pid takes only those (job_list \
                     lists your jobs)"
                ),
            ));
        };
        if asker.task.is_some() && job.kind != HostJobKind::Detached {
            return Err(invalid(
                "pid",
                "not_detached",
                format!(
                    "process {pid} stops when your session ends, soon after you wait: start it \
                     again with job_start and detached: true, and wait for that job"
                ),
            ));
        }
        Ok(process)
    }

    /// The asker's own host job `id`. A member's that ends with its session cannot be waited
    /// for: its session ends soon after it waits.
    async fn wanted_job(&self, asker: &Asker, id: &str) -> Result<HostJob, ApiError> {
        let found = match self.host_jobs() {
            Some(host) => host.find(&asker.owner(), id).await,
            None => None,
        };
        let job = found.ok_or_else(|| {
            invalid(
                "job",
                "unknown",
                "there is no such job of yours: job_list, or the job tool's list, lists them",
            )
        })?;
        if asker.task.is_some()
            && job.kind == HostJobKind::Job
            && job.state == HostJobState::Running
        {
            return Err(invalid(
                "job",
                "not_detached",
                format!(
                    "job {} stops when your session ends, soon after you wait: start it again \
                     with detached: true and wait for that one",
                    job.id
                ),
            ));
        }
        Ok(job)
    }

    /// A warning of the member's running jobs, which end with its session.
    pub(super) async fn jobs_lost_with(&self, task: &str) -> Option<String> {
        let owner = JobOwner::Member {
            task: task.to_owned(),
        };
        let running: Vec<String> = self
            .host_jobs()?
            .list()
            .await
            .into_iter()
            .filter(|job| {
                job.owner.as_ref() == Some(&owner)
                    && job.kind == HostJobKind::Job
                    && job.state == HostJobState::Running
            })
            .map(|job| job.id)
            .collect();
        (!running.is_empty()).then(|| {
            format!(
                "Your jobs {} are not detached: they stop when your session ends, soon after \
                 this turn.",
                running.join(", ")
            )
        })
    }
}

/// `text` as a path inside the folders, whether it is there yet or not.
fn watched_path(text: &str, base: &Path, roots: &[PathBuf]) -> Result<PathBuf, ApiError> {
    let path = paths::absolute(text, base)?;
    if !paths::is_inside(&path, roots) {
        return Err(outside());
    }
    Ok(path)
}

/// What the file at `path` is now; nothing while it is not there.
async fn marked(path: &Path, roots: &[PathBuf]) -> Result<Option<Mark>, ApiError> {
    let (path, roots) = (path.to_owned(), roots.to_vec());
    let found = blocking(move || {
        Some(match paths::look(&path, &roots) {
            Looked::Missing => Ok(None),
            Looked::File(file) => Ok(file_mark(&file)),
            Looked::NotAFile => Err(invalid("path", "not_a_file", "that is not a file")),
            Looked::Outside => Err(outside()),
        })
    })
    .await;
    found.unwrap_or_else(|| Err(ApiError::internal("the file could not be looked at")))
}

fn outside() -> ApiError {
    invalid(
        "path",
        "outside",
        "the path is not in the project's folders that are shared with you",
    )
}
