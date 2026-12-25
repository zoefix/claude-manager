//! Builds, test suites and package installs from every account take turns on this computer:
//! at most [`SLOTS`] run at once, first come first served. A slot is an exclusive lock on a
//! file in a folder every account's control program shares, so the operating system frees it
//! when its holder exits, crashed or not, and a waiter holds a locked ticket in the same
//! folder. Next to each lock file a note says who it is (Windows locks keep other handles
//! from reading a locked file, so the note cannot live in the lock file itself); beside a free
//! slot it means nothing. A detached build holds its slot itself ([`Slot::hand_over`]).

mod handover;
#[cfg(test)]
mod handover_tests;
mod head;
mod queue;
#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(test)]
pub(crate) use handover::GIVEN;
pub(crate) use head::command_head;
use queue::{Note, Ticket};

/// Heavy commands that may run at once across every account.
pub(crate) const SLOTS: usize = 2;
/// How long a command waits for its turn, apart from its own time limit.
const WAIT: Duration = Duration::from_secs(10 * 60);
const POLL: Duration = Duration::from_millis(500);
/// Longest account name shown from a note.
const MAX_NAME_CHARS: usize = 80;
/// Longest folder shown from a note.
const MAX_FOLDER_CHARS: usize = 300;
/// Notes claiming to be older than this are not believed.
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Clone)]
pub(crate) struct BuildSlots {
    folder: PathBuf,
    account: String,
    /// This connection: tells this session's own builds apart from another session's.
    owner: String,
    /// The daemon's id of this connection, with which it finds the task a build is for.
    connection: Option<String>,
    wait: Duration,
    poll: Duration,
    /// The session is ending: whoever still waits gives up.
    is_closed: Arc<AtomicBool>,
}

/// What wants a slot, for the others in the line to see.
#[derive(Debug, Clone, Default)]
pub(crate) struct BuildRequest {
    pub(crate) folder: String,
    /// Already shortened and masked ([`command_head`]).
    pub(crate) command: String,
}

/// A taken slot; dropping it lets the next build start.
#[derive(Debug)]
pub(crate) struct Slot {
    lock: File,
    note: PathBuf,
    waited: Option<Duration>,
    /// Another process holds the lock now, and the note tells of it.
    is_handed_over: bool,
}

impl Slot {
    /// How long it took to get, when none was free at first.
    pub(crate) fn waited(&self) -> Option<Duration> {
        self.waited
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Removed while still locked, so it is never someone else's note.
        if !self.is_handed_over {
            let _ = fs::remove_file(&self.note);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SlotError {
    #[error("{}", busy_text(.holders, *.ahead, *.waited))]
    Busy {
        holders: Vec<String>,
        /// Builds that joined the line first and are still waiting.
        ahead: usize,
        waited: Duration,
    },
    #[error("This session ended while the command waited for a build slot.")]
    Closed,
    #[error("the shared build slots could not be prepared")]
    Folder(#[source] cm_platform::PathsError),
    #[error("the shared build slots could not be used: {0}")]
    Io(#[from] io::Error),
}

fn busy_text(holders: &[String], ahead: usize, waited: Duration) -> String {
    let waited = duration_text(waited.as_millis());
    let running = holders.join("; ");
    if ahead == 0 {
        format!(
            "Two builds are already running on this computer ({running}) and neither finished \
             within {waited}."
        )
    } else {
        let builds = if ahead == 1 { "build" } else { "builds" };
        format!(
            "Builds on this computer run two at a time, in the order they asked ({running}); \
             after {waited} this one was still behind {ahead} earlier {builds}."
        )
    }
}

/// A running or waiting build, as shown to Claude.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    /// "account Work", "another command of this session" and so on.
    pub(crate) who: String,
    /// Of this account: `folder` and `command` are shown to no other.
    pub(crate) is_own: bool,
    pub(crate) folder: String,
    pub(crate) command: String,
    pub(crate) for_millis: Option<u128>,
}

#[derive(Debug, Default)]
pub(crate) struct QueueState {
    pub(crate) running: Vec<Entry>,
    /// First in line first.
    pub(crate) waiting: Vec<Entry>,
}

enum Attempt {
    Taken(File, PathBuf),
    Busy { holders: Vec<String>, ahead: usize },
}

impl BuildSlots {
    pub(crate) fn new(folder: PathBuf, account: String) -> Self {
        let owner = format!("{account}#{}", std::process::id());
        Self {
            folder,
            account,
            owner,
            connection: None,
            wait: WAIT,
            poll: POLL,
            is_closed: Arc::default(),
        }
    }

    pub(crate) fn for_connection(mut self, connection: Option<String>) -> Self {
        self.connection = connection;
        self
    }

    #[cfg(test)]
    pub(crate) fn waiting(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// The session is ending: no build that is still in line starts after it.
    pub(crate) fn close(&self) {
        self.is_closed.store(true, Ordering::Relaxed);
    }

    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Relaxed)
    }

    /// Takes a free slot, waiting its turn; dropping the future leaves the line, and so does
    /// [`Self::close`].
    pub(crate) async fn take(&self, request: &BuildRequest) -> Result<Slot, SlotError> {
        let wait = self.wait;
        let started = tokio::time::Instant::now();
        let deadline = started + wait;
        let folder = self.folder.clone();
        blocking(move || cm_platform::create_private_dir(&folder))
            .await?
            .map_err(SlotError::Folder)?;
        let mut ticket: Option<Ticket> = None;
        let mut has_waited = false;
        let mut seen = (Vec::new(), 0);
        loop {
            let slots = self.clone();
            let request = request.clone();
            let mut held = ticket.take();
            // The ticket goes along: should this future be dropped, the ticket is too.
            let (attempt, held) = blocking(move || {
                let attempt = slots.try_take(now_millis(), &request, &mut held);
                (attempt, held)
            })
            .await?;
            ticket = held;
            match attempt? {
                Attempt::Taken(lock, note) => {
                    let slot = Slot {
                        lock,
                        note,
                        waited: has_waited.then(|| started.elapsed()),
                        is_handed_over: false,
                    };
                    if has_waited && self.is_closed() {
                        return Err(SlotError::Closed);
                    }
                    return Ok(slot);
                }
                Attempt::Busy { holders, ahead } => {
                    if self.is_closed() {
                        return Err(SlotError::Closed);
                    }
                    // Nobody is seen while the line itself is taken.
                    if ahead > 0 || !holders.is_empty() {
                        seen = (holders, ahead);
                    }
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        let (holders, ahead) = seen;
                        return Err(SlotError::Busy {
                            holders,
                            ahead,
                            waited: wait,
                        });
                    }
                    has_waited = true;
                    tokio::time::sleep(self.poll.min(deadline - now)).await;
                }
            }
        }
    }

    /// Takes a free slot when it is this caller's turn; otherwise keeps it in the line and
    /// describes who runs.
    fn try_take(
        &self,
        now: u64,
        request: &BuildRequest,
        ticket: &mut Option<Ticket>,
    ) -> io::Result<Attempt> {
        // Also when the line is taken for a while: a waiter must not lose its place to that.
        if let Some(ticket) = ticket {
            ticket.beat();
        }
        let Some(_line) = queue::lock_queue(&self.folder)? else {
            return Ok(Attempt::Busy {
                holders: Vec::new(),
                ahead: 0,
            });
        };
        let mine = ticket.as_ref().map(Ticket::number);
        let ahead = queue::waiting(&self.folder)?
            .into_iter()
            .filter(|number| mine.is_none_or(|mine| *number < mine))
            .count();
        let mut holders = Vec::with_capacity(SLOTS);
        for number in 1..=SLOTS {
            let lock = open_slot(&queue::slot_lock(&self.folder, number))?;
            match lock.try_lock() {
                Ok(()) if ahead == 0 => {
                    let note = queue::slot_note(&self.folder, number);
                    queue::write_note(&note, &self.note(request, now));
                    *ticket = None;
                    return Ok(Attempt::Taken(lock, note));
                }
                // Free, but it is someone else's turn; dropping lets go of it.
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    let note = queue::read_note(&queue::slot_note(&self.folder, number));
                    holders.push(self.describe(note.as_ref(), now));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        if ticket.is_none() {
            *ticket = Some(Ticket::join(&self.folder, &self.note(request, now))?);
        }
        Ok(Attempt::Busy { holders, ahead })
    }

    /// Who runs and who waits.
    pub(crate) async fn state(&self) -> io::Result<QueueState> {
        let slots = self.clone();
        blocking(move || slots.read_state(now_millis())).await?
    }

    fn read_state(&self, now: u64) -> io::Result<QueueState> {
        let mut state = QueueState::default();
        if !self.folder.is_dir() {
            return Ok(state);
        }
        let Some(_line) = queue::lock_queue(&self.folder)? else {
            return Err(io::Error::other("the build queue is busy; ask again"));
        };
        for number in 1..=SLOTS {
            let Ok(lock) = OpenOptions::new()
                .read(true)
                .write(true)
                .open(queue::slot_lock(&self.folder, number))
            else {
                continue;
            };
            if matches!(lock.try_lock(), Err(TryLockError::WouldBlock)) {
                let note = queue::read_note(&queue::slot_note(&self.folder, number));
                state.running.push(self.entry(note, now));
            }
        }
        state.waiting = queue::waiting(&self.folder)?
            .into_iter()
            .map(|number| self.entry(queue::ticket_note(&self.folder, number), now))
            .collect();
        Ok(state)
    }

    fn note(&self, request: &BuildRequest, now: u64) -> Note {
        Note {
            account: self.account.clone(),
            owner: self.owner.clone(),
            connection: self.connection.clone(),
            folder: request.folder.clone(),
            command: request.command.clone(),
            since: now,
        }
    }

    fn entry(&self, note: Option<Note>, now: u64) -> Entry {
        let note = note.unwrap_or_default();
        let who = if note.account.is_empty() {
            "an unknown account".to_owned()
        } else {
            self.who(&note)
        };
        Entry {
            who,
            is_own: !note.account.is_empty() && note.account == self.account,
            folder: shown(&note.folder, MAX_FOLDER_CHARS),
            command: shown(&note.command, MAX_FOLDER_CHARS),
            for_millis: age(note.since, now),
        }
    }

    fn who(&self, note: &Note) -> String {
        if note.owner == self.owner {
            "another command of this session".to_owned()
        } else if note.account == self.account {
            "another Claude session of this account".to_owned()
        } else {
            let name = shown(&note.account, MAX_NAME_CHARS);
            if name.is_empty() {
                "account (unnamed)".to_owned()
            } else {
                format!("account {name}")
            }
        }
    }

    fn describe(&self, note: Option<&Note>, now: u64) -> String {
        let Some(note) = note else {
            return "an unknown account".to_owned();
        };
        let who = self.who(note);
        match age(note.since, now) {
            Some(age) => format!("{who}, for {}", duration_text(age)),
            None => who,
        }
    }
}

fn open_slot(path: &std::path::Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn age(since: u64, now: u64) -> Option<u128> {
    now.checked_sub(since)
        .map(u128::from)
        .filter(|age| since > 0 && *age <= MAX_AGE.as_millis())
}

/// Text from a note, short and printable.
fn shown(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect()
}

/// "40 s", "3 min", "2 h".
pub(crate) fn duration_text(millis: u128) -> String {
    let seconds = millis / 1000;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..7200 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3600),
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| io::Error::other("the build slot task stopped"))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
