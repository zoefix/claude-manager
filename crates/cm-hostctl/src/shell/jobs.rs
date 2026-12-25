//! Background jobs: started now, read, fed and stopped later.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::command::{shell_command, spawn_shell};
use super::detached::{Detached, DetachedStore, read_log};
pub(crate) use super::job_types::{
    JobError, JobRead, JobSignal, JobState, JobSummary, StartRequest,
};
use super::log::OutputLog;
use super::processes::Processes;
use super::recording::Started;
use super::run::Exit;
use crate::ledger::Kind;

/// How long output still on its way is waited for before a job's end is recorded.
const DRAIN: Duration = Duration::from_secs(1);
/// A job that ends within this of being told to stop ended because of it. One that goes on longer
/// did not heed it, as no program without a window does on Windows: its end is its own doing.
const HEEDS_WITHIN: Duration = Duration::from_secs(30);

struct Job {
    pid: u32,
    command: String,
    started: u64,
    log: Arc<Mutex<OutputLog>>,
    state: Arc<Mutex<JobState>>,
    /// When it was last told to stop.
    told_to_stop: Arc<Mutex<Option<Instant>>>,
    changed: Arc<Notify>,
    stdin: Arc<tokio::sync::Mutex<Option<ChildStdin>>>,
}

#[derive(Default)]
struct Inner {
    next: u32,
    jobs: BTreeMap<u32, Arc<Job>>,
    /// Where this connection last read each job, by id.
    cursors: HashMap<String, u64>,
}

pub(crate) struct Jobs {
    inner: Mutex<Inner>,
    processes: Processes,
    detached: Option<DetachedStore>,
}

impl Jobs {
    pub(crate) fn new(processes: Processes, detached: Option<DetachedStore>) -> Self {
        Self {
            inner: Mutex::default(),
            processes,
            detached,
        }
    }

    pub(crate) async fn start(&self, request: StartRequest) -> Result<JobSummary, JobError> {
        if request.is_detached {
            let store = self.detached.clone().ok_or(JobError::NoStateFolder)?;
            let processes = self.processes.clone();
            // Goes on to its end even if the call is cancelled: what was started is listed.
            let start = move || -> io::Result<Detached> {
                let starting = store.start(
                    &request.script,
                    &request.cwd,
                    &request.env,
                    request.priority,
                    request.slot,
                )?;
                let pid = starting.entry.pid;
                processes.record_detached(&starting.entry, &request.cwd);
                starting
                    .leave()
                    .inspect_err(|_| processes.forget_detached(pid))
            };
            let entry = tokio::task::spawn_blocking(start)
                .await
                .map_err(io::Error::other)??;
            return Ok(JobSummary {
                id: format!("d{}", entry.pid),
                pid: entry.pid,
                command: entry.command,
                state: JobState::Running,
                started: entry.started,
                is_detached: true,
            });
        }
        let number = {
            let mut inner = self.lock();
            inner.next += 1;
            inner.next
        };
        let id = format!("j{number}");
        let job = self.spawn(request, &id)?;
        self.lock().jobs.insert(number, Arc::clone(&job));
        Ok(summary(&id, &job))
    }

    fn spawn(&self, request: StartRequest, id: &str) -> Result<Arc<Job>, JobError> {
        let mut command = shell_command(&request.script, request.priority);
        command
            .current_dir(&request.cwd)
            .envs(request.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = spawn_shell(&mut command, request.priority)?;
        let slot = request.slot;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("the command exited before it started"))?;
        let log: Arc<Mutex<OutputLog>> = Arc::default();
        let tracked = self.processes.track(
            pid,
            Started {
                kind: Kind::Job,
                id: Some(id.to_owned()),
                command: request.script.clone(),
                cwd: request.cwd.clone(),
                output: Some(Arc::clone(&log)),
            },
        );
        let job = Arc::new(Job {
            pid,
            command: request.script,
            started: now(),
            log,
            state: Arc::new(Mutex::new(JobState::Running)),
            told_to_stop: Arc::default(),
            changed: Arc::default(),
            stdin: Arc::new(tokio::sync::Mutex::new(child.stdin.take())),
        });
        let readers: Vec<JoinHandle<()>> = [
            child.stdout.take().map(boxed),
            child.stderr.take().map(boxed),
        ]
        .into_iter()
        .flatten()
        .map(|pipe| {
            tokio::spawn(collect(
                pipe,
                Arc::clone(&job.log),
                Arc::clone(&job.changed),
            ))
        })
        .collect();
        let state = Arc::clone(&job.state);
        let told_to_stop = Arc::clone(&job.told_to_stop);
        let changed = Arc::clone(&job.changed);
        tokio::spawn(async move {
            let exit = match child.wait().await {
                Ok(status) => match status.code() {
                    Some(code) => Exit::Code(code),
                    None => signal_of(status),
                },
                Err(_) => Exit::Code(-1),
            };
            // The build is over (ended, stopped or killed): the next one may start.
            drop(slot);
            let told = *told_to_stop.lock().unwrap_or_else(PoisonError::into_inner);
            *state.lock().unwrap_or_else(PoisonError::into_inner) =
                ended(exit.clone(), told.map(|told| told.elapsed()));
            changed.notify_waiters();
            let drained = async {
                for reader in readers {
                    let _ = reader.await;
                }
            };
            let _ = tokio::time::timeout(DRAIN, drained).await;
            // What it started in its group stops with the connection.
            tracked.keep(Some(&exit));
        });
        Ok(job)
    }

    /// Output from `offset`, or from where this connection last read; waits up to `wait`
    /// for something new while the job runs.
    pub(crate) async fn read(
        &self,
        id: &str,
        offset: Option<u64>,
        max_bytes: usize,
        wait: Duration,
    ) -> Result<JobRead, JobError> {
        let from = offset.unwrap_or_else(|| self.lock().cursors.get(id).copied().unwrap_or(0));
        let read = match parse_id(id) {
            Some(JobId::Session(number)) => {
                let job = self
                    .lock()
                    .jobs
                    .get(&number)
                    .cloned()
                    .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
                let read = read_session(&job, from, max_bytes, wait).await;
                JobRead {
                    state: self.as_told(id, read.state),
                    ..read
                }
            }
            Some(JobId::Detached(pid)) => {
                let entry = self
                    .detached
                    .as_ref()
                    .and_then(|store| store.find(pid))
                    .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
                let deadline = tokio::time::Instant::now() + wait;
                loop {
                    let state = detached_state(&entry);
                    let chunk = read_log(&entry.log, from, max_bytes)?;
                    if !chunk.text.is_empty()
                        || state != JobState::Running
                        || tokio::time::Instant::now() >= deadline
                    {
                        break JobRead { chunk, state };
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
            None => return Err(JobError::NotFound(id.to_owned())),
        };
        self.lock().cursors.insert(id.to_owned(), read.chunk.next);
        Ok(read)
    }

    /// What the daemon stopped is told like what `signal` stopped.
    fn as_told(&self, id: &str, state: JobState) -> JobState {
        match state {
            JobState::Exited(Exit::Code(code))
                if code != 0 && self.processes.is_stopped_by_daemon(id) =>
            {
                JobState::Stopped(code)
            }
            state => state,
        }
    }

    pub(crate) async fn write(
        &self,
        id: &str,
        text: Option<&str>,
        should_close: bool,
    ) -> Result<(), JobError> {
        let Some(JobId::Session(number)) = parse_id(id) else {
            return Err(JobError::NoInput(id.to_owned()));
        };
        let job = self
            .lock()
            .jobs
            .get(&number)
            .cloned()
            .ok_or_else(|| JobError::NotFound(id.to_owned()))?;
        let mut stdin = job.stdin.lock().await;
        let pipe = stdin
            .as_mut()
            .ok_or_else(|| JobError::NoInput(id.to_owned()))?;
        if let Some(text) = text {
            pipe.write_all(text.as_bytes()).await?;
            pipe.flush().await?;
        }
        if should_close {
            *stdin = None;
        }
        Ok(())
    }

    pub(crate) fn signal(&self, id: &str, signal: JobSignal) -> Result<(), JobError> {
        let not_found = || JobError::NotFound(id.to_owned());
        // Once it is all over, its pid may be someone else's.
        let over = || JobError::NotRunning(id.to_owned());
        // Noted before the signal goes: the job may end at once.
        let pid = match parse_id(id).ok_or_else(not_found)? {
            JobId::Session(number) => {
                let job = self.lock().jobs.get(&number).cloned();
                let job = job.ok_or_else(not_found)?;
                if !self.processes.holds(job.pid) {
                    return Err(over());
                }
                *job.told_to_stop
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                job.pid
            }
            JobId::Detached(pid) => {
                let entry = self.detached.as_ref().and_then(|store| store.find(pid));
                let entry = entry.ok_or_else(not_found)?;
                if !entry.is_running() {
                    return Err(over());
                }
                entry.note_told_to_stop();
                pid
            }
        };
        self.processes.signal(pid, signal);
        Ok(())
    }

    pub(crate) fn list(&self) -> Vec<JobSummary> {
        let mut summaries: Vec<JobSummary> = self
            .lock()
            .jobs
            .iter()
            .map(|(number, job)| summary(&format!("j{number}"), job))
            .map(|job| JobSummary {
                state: self.as_told(&job.id, job.state),
                ..job
            })
            .collect();
        if let Some(store) = &self.detached {
            summaries.extend(store.list().into_iter().map(|entry| JobSummary {
                id: format!("d{}", entry.pid),
                pid: entry.pid,
                state: detached_state(&entry),
                command: entry.command,
                started: entry.started,
                is_detached: true,
            }));
        }
        summaries
    }

    pub(crate) fn running_count(&self) -> usize {
        self.list()
            .iter()
            .filter(|job| job.state == JobState::Running)
            .count()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum JobId {
    Session(u32),
    Detached(u32),
}

fn parse_id(id: &str) -> Option<JobId> {
    if let Some(number) = id.strip_prefix('j') {
        return number.parse().ok().map(JobId::Session);
    }
    id.strip_prefix('d')?.parse().ok().map(JobId::Detached)
}

fn summary(id: &str, job: &Job) -> JobSummary {
    JobSummary {
        id: id.to_owned(),
        pid: job.pid,
        command: job.command.clone(),
        state: job
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
        started: job.started,
        is_detached: false,
    }
}

async fn read_session(job: &Job, from: u64, max_bytes: usize, wait: Duration) -> JobRead {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let changed = job.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let chunk = job
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .read(from, max_bytes);
        let state = job
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if !chunk.text.is_empty() || state != JobState::Running {
            return JobRead { chunk, state };
        }
        if tokio::time::timeout_at(deadline, changed).await.is_err() {
            return JobRead { chunk, state };
        }
    }
}

fn detached_state(entry: &Detached) -> JobState {
    if entry.is_running() {
        JobState::Running
    } else if let Some(code) = entry.exit_code() {
        ended(Exit::Code(code), entry.ended_after_told_to_stop())
    } else {
        JobState::Ended
    }
}

/// How a job stands that ended with `exit`, this long after it was told to stop if it was.
fn ended(exit: Exit, after_told: Option<Duration>) -> JobState {
    let is_heeded = after_told.is_some_and(|after| after <= HEEDS_WITHIN);
    match exit {
        Exit::Code(code) if is_heeded && code != 0 => JobState::Stopped(code),
        exit => JobState::Exited(exit),
    }
}

fn boxed(pipe: impl AsyncRead + Unpin + Send + 'static) -> Box<dyn AsyncRead + Unpin + Send> {
    Box::new(pipe)
}

async fn collect(
    mut pipe: Box<dyn AsyncRead + Unpin + Send>,
    log: Arc<Mutex<OutputLog>>,
    changed: Arc<Notify>,
) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(count) = pipe.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(&buffer[..count]);
        changed.notify_waiters();
    }
}

fn signal_of(status: std::process::ExitStatus) -> Exit {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Exit::Signal(signal);
        }
    }
    let _ = status;
    Exit::Code(-1)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(all(test, unix))]
#[path = "jobs_tests.rs"]
mod tests;
