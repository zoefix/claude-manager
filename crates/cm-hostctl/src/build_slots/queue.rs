//! The line for a build slot, in the folder every account's control program shares. cm-daemon
//! reads the same files (`mcp/host_jobs/queue.rs`).
//!
//! - `queue.lock`: held briefly while the line is looked at or changed.
//! - `slot-N.lock` and `slot-N.json`: a running build and who it is.
//! - `ticket-N.lock` and `ticket-N.json`: a waiting one, held in order of N; its holder
//!   touches the lock file each time it asks, so a hung one does not stall the rest.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

const QUEUE_LOCK: &str = "queue.lock";
const NEXT_TICKET: &str = "next-ticket";
/// How long taking `queue.lock` is tried before giving up until the next look.
const LOCK_TRIES: u32 = 50;
const LOCK_PAUSE: Duration = Duration::from_millis(10);
/// A waiter not heard from for this long no longer holds its place.
const STALE_AFTER: Duration = Duration::from_secs(15);
/// Longest note read; anything larger counts as unknown.
const MAX_NOTE: u64 = 8 * 1024;
/// Most tickets looked at.
const MAX_TICKETS: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Note {
    pub(crate) account: String,
    #[serde(default)]
    pub(crate) owner: String,
    #[serde(default)]
    pub(crate) connection: Option<String>,
    #[serde(default)]
    pub(crate) folder: String,
    #[serde(default)]
    pub(crate) command: String,
    /// Unix milliseconds.
    pub(crate) since: u64,
}

/// A held place in the line; dropping it leaves the line.
#[derive(Debug)]
pub(super) struct Ticket {
    folder: PathBuf,
    number: u64,
    lock: File,
}

impl Ticket {
    /// Joins the end of the line; call only while holding [`lock_queue`].
    pub(super) fn join(folder: &Path, note: &Note) -> io::Result<Self> {
        let counter = folder.join(NEXT_TICKET);
        let counted = fs::read_to_string(&counter)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let highest = numbers(folder)?.into_iter().max().unwrap_or(0);
        let number = counted.max(highest) + 1;
        fs::write(&counter, number.to_string())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(ticket_path(folder, number, "lock"))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::other("the new ticket is already held"),
            TryLockError::Error(error) => error,
        })?;
        let ticket = Self {
            folder: folder.to_owned(),
            number,
            lock,
        };
        write_note(&ticket_path(folder, number, "json"), note);
        Ok(ticket)
    }

    pub(super) fn number(&self) -> u64 {
        self.number
    }

    /// Says its holder is still waiting.
    pub(super) fn beat(&self) {
        let _ = self.lock.set_modified(SystemTime::now());
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(ticket_path(&self.folder, self.number, "json"));
        let _ = fs::remove_file(ticket_path(&self.folder, self.number, "lock"));
    }
}

/// The right to look at the line and change it, until it is dropped.
#[derive(Debug)]
pub(super) struct Line(pub(super) File);

impl Drop for Line {
    /// Closing the file alone would leave it locked for as long as a child that is starting in
    /// this moment still has a copy of it.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// `None` when the line stayed taken.
pub(super) fn lock_queue(folder: &Path) -> io::Result<Option<Line>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(QUEUE_LOCK))?;
    for _ in 0..LOCK_TRIES {
        match file.try_lock() {
            Ok(()) => return Ok(Some(Line(file))),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_PAUSE),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(None)
}

/// The numbers of the live tickets, first in line first. Tickets whose holders are gone are
/// removed; call only while holding [`lock_queue`].
pub(super) fn waiting(folder: &Path) -> io::Result<Vec<u64>> {
    let mut live = Vec::new();
    let mut all = numbers(folder)?;
    all.sort_unstable();
    for number in all {
        let path = ticket_path(folder, number, "lock");
        let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => {
                let _ = fs::remove_file(ticket_path(folder, number, "json"));
                let _ = fs::remove_file(&path);
            }
            Err(TryLockError::WouldBlock) => {
                let is_stale = file
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .ok()
                    .and_then(|at| at.elapsed().ok())
                    .is_some_and(|age| age > STALE_AFTER);
                if !is_stale {
                    live.push(number);
                }
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(live)
}

pub(super) fn ticket_note(folder: &Path, number: u64) -> Option<Note> {
    read_note(&ticket_path(folder, number, "json"))
}

pub(super) fn slot_lock(folder: &Path, slot: usize) -> PathBuf {
    folder.join(format!("slot-{slot}.lock"))
}

pub(super) fn slot_note(folder: &Path, slot: usize) -> PathBuf {
    folder.join(format!("slot-{slot}.json"))
}

pub(super) fn read_note(path: &Path) -> Option<Note> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_NOTE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_NOTE {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// Best effort: without a note a slot or ticket still works, its holder is just unnamed.
pub(super) fn write_note(path: &Path, note: &Note) {
    let written = serde_json::to_vec(note)
        .map_err(io::Error::other)
        .and_then(|bytes| {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(path)?.write_all(&bytes)
        });
    if let Err(error) = written {
        tracing::warn!(%error, "could not note who holds a build slot");
    }
}

fn numbers(folder: &Path) -> io::Result<Vec<u64>> {
    Ok(fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()?
                .strip_prefix("ticket-")?
                .strip_suffix(".lock")?
                .parse()
                .ok()
        })
        .take(MAX_TICKETS)
        .collect())
}

fn ticket_path(folder: &Path, number: u64, extension: &str) -> PathBuf {
    folder.join(format!("ticket-{number}.{extension}"))
}
