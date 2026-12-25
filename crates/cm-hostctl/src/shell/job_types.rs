//! What the job tools take and answer.

use std::io;
use std::path::PathBuf;

use super::command::Priority;
use super::log::Chunk;
use super::run::Exit;
use crate::build_slots::Slot;

#[derive(Debug, thiserror::Error)]
pub(crate) enum JobError {
    #[error("no job `{0}`; job_list shows the jobs")]
    NotFound(String),
    #[error("job `{0}` does not take input (it is detached, or its input was closed)")]
    NoInput(String),
    #[error("detached jobs need Claude Manager's state folder, which this connection lacks")]
    NoStateFolder,
    #[error("job `{0}` and what it started have already ended")]
    NotRunning(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JobState {
    Running,
    Exited(Exit),
    /// Told to stop, it soon ended with this code, never 0: one that caught the signal, or any
    /// on Windows, which has none.
    Stopped(i32),
    /// A detached job that is gone; its exit status is not known.
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobSignal {
    Interrupt,
    Terminate,
    Kill,
}

#[derive(Debug, Clone)]
pub(crate) struct JobSummary {
    pub(crate) id: String,
    pub(crate) pid: u32,
    pub(crate) command: String,
    pub(crate) state: JobState,
    /// Seconds since the Unix epoch.
    pub(crate) started: u64,
    pub(crate) is_detached: bool,
}

pub(crate) struct JobRead {
    pub(crate) chunk: Chunk,
    pub(crate) state: JobState,
}

pub(crate) struct StartRequest {
    pub(crate) script: String,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) is_detached: bool,
    pub(crate) priority: Priority,
    /// Held until the job's shell exits; a detached job holds it itself.
    pub(crate) slot: Option<Slot>,
}
