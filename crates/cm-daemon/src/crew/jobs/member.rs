//! Members' background jobs (`docs/crew.md`〈本機工作〉): the command of a member that works on
//! this computer, started by the daemon apart from its turn, so that it runs on after the turn
//! ends. The lead sees it, and its end wakes the task. A member sees and stops only its own; a
//! task's are stopped as it is closed.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{ApiError, CrewEventKind, CrewJob, CrewSpeaker, CrewTaskState};
use serde::Deserialize;
use serde_json::{Value, json};

use super::follow::without_secrets;
use super::view::{exit_code, how_it_ended};
use crate::crew::Crew;
use crate::crew::asks::notice::not_a_notice;
use crate::crew::directory::validate::invalid;
use crate::crew::persist::task_not_found;
use crate::mcp::{
    HostJob, HostJobKind, HostJobState, JobOwner, MAX_OWN_RUNNING, OwnStart, OwnStartError,
    StopJobError,
};

/// Longest command taken.
const MAX_COMMAND_BYTES: usize = 16 * 1024;
/// Jobs `op list` shows.
const LISTED: usize = 10;
/// Jobs of a task the lead's `read` shows.
const READ_SHOWN: usize = 5;
/// Most of a command its member is reminded of.
const MAX_COMMAND_CHARS: usize = 200;
/// Last lines of its output a member is told as its job ends.
const TOLD_LINES: usize = 20;
/// Times a job of a task that is merged or closed is stopped, each time forced again, before
/// the task's worktree goes on without it.
const STOP_TRIES: usize = 3;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::crew) struct JobArgs {
    /// `start` (the default with a command), `list` (the default without) or `stop`.
    #[serde(default)]
    op: Option<String>,
    #[serde(default)]
    command: Option<String>,
    /// With `stop`.
    #[serde(default)]
    id: Option<String>,
}

impl Crew {
    /// A member's `job`.
    pub(in crate::crew) async fn member_job(
        self: &Arc<Self>,
        task: &str,
        args: JobArgs,
    ) -> Result<Value, ApiError> {
        let given = args.op.as_deref().filter(|op| !op.is_empty());
        let op = given.unwrap_or(if args.command.is_some() {
            "start"
        } else {
            "list"
        });
        match op {
            "start" => {
                self.start_member_job(task, args.command.as_deref().unwrap_or_default())
                    .await
            }
            "list" => self.list_member_jobs(task).await,
            "stop" => {
                self.stop_member_job(task, args.id.as_deref().unwrap_or_default())
                    .await
            }
            _ => Err(invalid("op", "unknown", "op is start, list or stop")),
        }
    }

    async fn start_member_job(&self, task: &str, command: &str) -> Result<Value, ApiError> {
        let command = command.trim();
        if command.is_empty() {
            return Err(invalid("command", "empty", "start needs the command"));
        }
        if command.len() > MAX_COMMAND_BYTES {
            return Err(invalid(
                "command",
                "too_long",
                "the command is longer than 16 KiB: put it in a script and run that",
            ));
        }
        let folder = self.job_folder(task)?;
        let host = self
            .host_jobs()
            .ok_or_else(|| ApiError::internal("background jobs are not available here"))?;
        let start = OwnStart {
            owner: JobOwner::Member {
                task: task.to_owned(),
            },
            command: command.to_owned(),
            cwd: folder,
            env: self.team.computer().environment().await,
        };
        let job = host.start_own(start).await.map_err(|error| match error {
            OwnStartError::TooMany(_) => invalid(
                "job",
                "too_many",
                format!(
                    "{MAX_OWN_RUNNING} of your jobs run, the most at once: stop one (op stop) or \
                     wait for one to end"
                ),
            ),
            other => ApiError::internal(other.to_string()),
        })?;
        Ok(json!({
            "id": job.id,
            "pid": job.pid,
            "log": job.log,
            "state": state_word(&job),
            "next": "It runs on after your turn ends, and you get a message when it ends. To go \
                on only then, wait with this id as job and end your turn. Its output goes to log.",
        }))
    }

    /// Where a member's job runs: the task's own folder, for a member on this computer.
    fn job_folder(&self, task: &str) -> Result<PathBuf, ApiError> {
        let state = self.state();
        let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
        if found.worker.account().is_some() {
            return Err(invalid(
                "job",
                "elsewhere",
                "your commands run in your account's own Linux, not on this computer: for one \
                 that outlives your turn here, use the host server's job_start with detached: \
                 true, if you have it; its end wakes you as well",
            ));
        }
        if found.state != CrewTaskState::Working || found.live.is_closing {
            return Err(invalid("job", "not_working", "your task does not work now"));
        }
        // Not a way around a sandbox the person's settings put it in, said or not.
        if found.live.is_restricted {
            return Err(invalid(
                "job",
                "restricted",
                "your program runs your commands in a sandbox, and a job would run outside it: \
                 run the command in your turn instead",
            ));
        }
        if !found.live.is_unsandboxed {
            return Err(invalid(
                "job",
                "sandbox_unknown",
                "job is not available to you: your program does not tell Claude Manager \
                 whether it runs your commands in a sandbox, and a job would run outside any. \
                 Run the command in your turn instead",
            ));
        }
        found
            .worktree
            .clone()
            .or_else(|| state.goals.get(&found.goal).map(|goal| goal.folder.clone()))
            .map(PathBuf::from)
            .filter(|folder| folder.is_dir())
            .ok_or_else(|| {
                invalid(
                    "job",
                    "no_folder",
                    "your task has no folder on this computer now",
                )
            })
    }

    async fn list_member_jobs(&self, task: &str) -> Result<Value, ApiError> {
        let rows: Vec<Value> = self
            .owned_jobs(task)
            .await
            .iter()
            .take(LISTED)
            .map(|job| {
                let ended = (job.state != HostJobState::Running).then(|| how_it_ended(job));
                json!({
                    "id": job.id,
                    "command": crate::team::stream::clean(&job.command, MAX_COMMAND_CHARS),
                    "state": state_word(job),
                    "pid": job.pid,
                    "log": job.log,
                    "ended": ended,
                    "started_at": job.started_at,
                })
            })
            .collect();
        Ok(json!({"jobs": rows}))
    }

    async fn stop_member_job(&self, task: &str, id: &str) -> Result<Value, ApiError> {
        let no_such = || invalid("id", "unknown", "you have no such job: op list lists yours");
        let owner = JobOwner::Member {
            task: task.to_owned(),
        };
        let host = self.host_jobs().ok_or_else(no_such)?;
        let id = id.trim();
        if id.is_empty() {
            return Err(invalid("id", "empty", "stop needs the job's id"));
        }
        let job = host.find(&owner, id).await.ok_or_else(no_such)?;
        let stopped = host.stop(&job.key).await.map_err(|error| match error {
            StopJobError::NotFound => no_such(),
            StopJobError::NotRunning => invalid("id", "ended", "that job has ended already"),
            StopJobError::StillRunning => invalid(
                "id",
                "active",
                "part of the job is still running; try again",
            ),
            StopJobError::Io(error) => {
                ApiError::internal(format!("the job could not be stopped: {error}"))
            }
        })?;
        // Its member stopped it, and knows: its end wakes nobody.
        host.mark_reported(&stopped.key).await;
        Ok(json!({"stopped": stopped.id, "how": how_it_ended(&stopped)}))
    }

    /// The jobs that still run of a task about to be merged or closed are stopped, and waited
    /// for, before its worktree is merged or cleaned: none writes into it meanwhile, and nobody
    /// is left to hear of their end. So is what ended jobs left running, such as a server their
    /// shell put in the background. A task that is only done keeps them.
    pub(in crate::crew) async fn stop_task_jobs(&self, task: &str) {
        let Some(host) = self.host_jobs() else {
            return;
        };
        let jobs = self.owned_jobs(task).await;
        for job in jobs.iter().filter(|job| job.is_active()) {
            for tried in 1..=STOP_TRIES {
                match host.stop(&job.key).await {
                    Ok(stopped) => {
                        host.mark_reported(&stopped.key).await;
                        break;
                    }
                    Err(StopJobError::NotFound | StopJobError::NotRunning) => break,
                    Err(StopJobError::StillRunning) if tried < STOP_TRIES => {}
                    Err(error) => {
                        tracing::warn!(task, job = job.id, %error, "could not stop a closed task's job");
                        break;
                    }
                }
            }
        }
    }

    /// After a restart: the jobs of tasks that were closed, or are gone with their project, are
    /// stopped, as closing them would have; a daemon before this one may not have.
    pub(super) async fn stop_jobs_of_closed_tasks(&self) {
        let Some(host) = self.host_jobs() else {
            return;
        };
        // Tasks it could not read are not taken for gone.
        if self.check().is_err() {
            return;
        }
        let mut closed = HashSet::new();
        for job in host.list().await {
            let Some(JobOwner::Member { task }) = &job.owner else {
                continue;
            };
            if job.kind == HostJobKind::Run || !job.is_active() {
                continue;
            }
            let is_closed = self
                .state()
                .tasks
                .get(task)
                .is_none_or(|task| task.state == CrewTaskState::Closed);
            if is_closed {
                closed.insert(task.clone());
            }
        }
        for task in closed {
            tracing::info!(task, "stopping what a closed task's jobs left running");
            self.stop_task_jobs(&task).await;
        }
    }

    /// The task's own jobs, running ones first, then newest first.
    async fn owned_jobs(&self, task: &str) -> Vec<HostJob> {
        let owner = JobOwner::Member {
            task: task.to_owned(),
        };
        let Some(host) = self.host_jobs() else {
            return Vec::new();
        };
        let mut jobs: Vec<HostJob> = host
            .list()
            .await
            .into_iter()
            .filter(|job| job.owner.as_ref() == Some(&owner) && job.kind != HostJobKind::Run)
            .collect();
        jobs.sort_by_key(|job| job.state != HostJobState::Running);
        jobs
    }

    /// The task's latest jobs, as the lead's `read` shows them: the lead may be another
    /// account's Claude, so a line that looks like it holds a secret is left out.
    pub(in crate::crew) async fn task_jobs(&self, task: &str) -> Vec<CrewJob> {
        let mut shown = Vec::new();
        for job in self.owned_jobs(task).await.iter().take(READ_SHOWN) {
            if let Some(mut view) = self.crew_job(job).await {
                view.command = without_secrets(&view.command);
                view.tail = view.tail.as_deref().map(without_secrets);
                shown.push(view);
            }
        }
        shown
    }

    /// A member's detached job ended: its task hears of it, unless it is past its work or it
    /// waits, or waited, for that very job, whose wait tells it.
    pub(super) async fn wake_for_job(self: &Arc<Self>, task: &str, job: &HostJob) {
        let is_at_work = self.state().tasks.get(task).is_some_and(|task| {
            matches!(task.state, CrewTaskState::Working | CrewTaskState::Waiting)
        });
        if !is_at_work || self.waits_for_job(task, &job.key.to_string()).await {
            return;
        }
        let how = how_it_ended(job);
        let command = without_secrets(&crate::team::stream::clean(&job.command, MAX_COMMAND_CHARS));
        let mut text = format!(
            "Claude Manager: your background job {} ({}) ended: {how}.",
            job.id,
            not_a_notice(&command)
        );
        if let Some(log) = &job.log {
            text.push_str(&format!(" Its log: {}.", log.display()));
        }
        let tail = without_secrets(&job.tail);
        let lines: Vec<&str> = tail.lines().collect();
        let last = lines[lines.len().saturating_sub(TOLD_LINES)..].join("\n");
        if !last.trim().is_empty() {
            text.push_str(&format!(" Its last lines:\n{}\n", not_a_notice(&last)));
        }
        text.push_str(" Go on with your task.");
        let code = exit_code(job).map_or_else(String::new, |code| format!(" ({code})"));
        let words = format!("job {} ended{code}", job.id);
        if let Err(error) = self
            .tell_member(task, CrewSpeaker::Lead, &text, CrewEventKind::Woke, words)
            .await
        {
            tracing::warn!(task, code = %error.code, "could not tell a member its job ended");
        }
    }
}

fn state_word(job: &HostJob) -> &'static str {
    match job.state {
        HostJobState::Running => "running",
        HostJobState::Exited => "ended",
        HostJobState::Lost => "lost",
    }
}

#[cfg(all(test, unix))]
#[path = "member_tests.rs"]
mod tests;
