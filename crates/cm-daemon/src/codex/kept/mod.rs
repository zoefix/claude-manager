//! What the daemon keeps of the conversations with an account's Codex, so that they can be read
//! while its Linux is off: the turns of each as viewers are shown them, in a file of its own
//! (`file`) in the account's folder. While Linux runs the official history is what is read, and
//! these follow it (`follow`).
//!
//! They hold what was said and done, never who is signed in. A copy goes with its conversation,
//! with the account, and with the account's Codex where that is taken out with its records.

mod file;
pub(super) mod follow;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_chat::codex::past::{ShownTurn, Since};
use cm_conversations::is_uuid;
use cm_store::CodexThreadRecord;
use jiff::{SignedDuration, Timestamp};

use self::file::{Begin, Found, Ids, Mark};

/// Where they are in an account's folder.
const FOLDER: &str = "codex-conversations";
/// The longest file of one conversation, and what is kept of one that would be longer: its
/// newest turns.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const ROOM: u64 = 24 * 1024 * 1024;
/// Codex tells in whole seconds when a conversation last changed: what was read less than this
/// after it may lack what came later in that second. This computer's clock and that of Linux may
/// differ by some of it.
const SAME_SECOND: SignedDuration = SignedDuration::from_secs(2);
/// How long one is kept that Codex lists no more and nobody is known to have deleted: a `codex
/// delete` in a terminal looks like a list that was lost.
const UNLISTED_FOR: SignedDuration = SignedDuration::from_hours(30 * 24);

/// A conversation as it was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptPast {
    /// Oldest first.
    pub(crate) turns: Vec<ShownTurn>,
    /// What came before these is not kept: there was too much of it.
    pub(crate) is_cut: bool,
    /// What came later is not in here, nor what a turn did that went on then.
    pub(crate) until: Timestamp,
    /// The folder it is in, as Linux names it.
    pub(crate) cwd: String,
    pub(crate) title: Option<String>,
}

/// What was kept of `thread` in the folder of its account; `None` where that is nothing.
/// Blocking.
pub(crate) fn read(account: &Path, thread: &str) -> Option<KeptPast> {
    let path = path_of(&account.join(FOLDER), thread)?;
    let found: Found<ShownTurn> = told(file::read(&path, thread))??;
    let turns = found.turns.into_iter().map(|(mut turn, _)| {
        turn.unpack();
        turn
    });
    Some(KeptPast {
        turns: turns.collect(),
        is_cut: found.is_cut,
        until: found.mark.at,
        cwd: found.mark.cwd,
        title: found.mark.title,
    })
}

/// How a copy stands, without what is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    /// As [`KeptPast::until`].
    pub(crate) until: Timestamp,
    /// Codex lists the conversation no more.
    pub(crate) is_unlisted: bool,
}

/// How the copy of `thread` stands; `None` where there is none. Blocking.
pub(crate) fn standing(account: &Path, thread: &str) -> Option<Standing> {
    let path = path_of(&account.join(FOLDER), thread)?;
    let (mark, _) = told(file::mark_of(&path, thread))??;
    Some(Standing {
        until: mark.at,
        is_unlisted: mark.unlisted_at.is_some(),
    })
}

/// `None` for what no conversation is called.
fn path_of(folder: &Path, thread: &str) -> Option<PathBuf> {
    is_uuid(thread).then(|| folder.join(format!("{thread}.jsonl")))
}

/// Tells the log why a copy could not be read.
fn told<T>(read: io::Result<T>) -> Option<T> {
    let warned = read.inspect_err(|error| {
        tracing::warn!(kind = ?error.kind(), "what was kept of a conversation could not be read");
    });
    warned.ok()
}

/// One account's, for whoever writes them. Its functions block.
pub(crate) struct Copies {
    folder: PathBuf,
    /// Held while a file is written or removed: none that was deleted comes back.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// How each stands; `None` before the files were looked at.
    seen: Option<HashMap<String, Seen>>,
    /// Conversations that were deleted: no other ever has the name of one.
    deleted: HashSet<String>,
    /// All of them were, for good.
    is_over: bool,
}

/// A conversation as Codex listed it last.
#[derive(Debug, Clone)]
struct Listed {
    row: CodexThreadRecord,
    /// When it last changed, by the word of Codex. The row says when somebody last spoke in it,
    /// which stays as it was when a turn ends or is taken back. `None` where Codex was not heard
    /// to say since the daemon began.
    changed_at: Option<Timestamp>,
}

/// How a conversation stood as it was last read for its copy.
#[derive(Debug, Clone, Copy)]
struct Seen {
    read_at: Timestamp,
    /// `None` where nobody knows.
    changed_at: Option<Timestamp>,
    is_running: bool,
    unlisted_at: Option<Timestamp>,
    /// How long its file is; 0 where there was nothing to keep.
    bytes: u64,
}

impl Copies {
    /// Of the account whose folder is `account`.
    pub(super) fn new(account: &Path) -> Self {
        Self {
            folder: account.join(FOLDER),
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change leaves it whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the files there are, the first time.
    fn seen<'a>(&self, state: &'a mut State) -> &'a mut HashMap<String, Seen> {
        state.seen.get_or_insert_with(|| look_at(&self.folder))
    }

    /// Whether what is kept of `one` may not be its history as that is by now.
    fn is_due(&self, one: &Listed) -> bool {
        let thread = &one.row.thread;
        let mut state = self.lock();
        let is_gone = state.is_over || state.deleted.contains(thread);
        let seen = self.seen(&mut state).get(thread);
        let is_as_it_was = seen.is_some_and(|seen| {
            let is_same = match one.changed_at {
                Some(at) => {
                    let is_after = seen.read_at.duration_since(at) >= SAME_SECOND;
                    seen.changed_at == Some(at) && is_after
                }
                None => seen.changed_at.is_some(),
            };
            is_same && !seen.is_running && seen.unlisted_at.is_none()
        });
        !is_gone && !is_as_it_was
    }

    fn bytes(&self, thread: &str) -> u64 {
        let mut state = self.lock();
        let seen = self.seen(&mut state).get(thread);
        seen.map_or(0, |seen| seen.bytes)
    }

    /// Takes in what `read` finds behind the turns there are of `one`: it is told which those
    /// are, by their ids. Where it finds nothing they stay as they are.
    fn read_on<E>(
        &self,
        one: &Listed,
        read: impl FnOnce(&dyn Fn(&str) -> bool) -> Result<Since, E>,
    ) -> Result<(), E> {
        let row = &one.row;
        let Some(path) = path_of(&self.folder, &row.thread) else {
            return Ok(());
        };
        let held: Option<Found<Ids>> = told(file::read(&path, &row.thread)).flatten();
        let settled = held.as_ref().map(Found::settled).unwrap_or_default();
        let read_at = Timestamp::now();
        let since = read(&|turn: &str| settled.contains(turn))?;
        let mark = Mark {
            // Of a turn that goes on nothing is in it yet.
            at: since.running_since.unwrap_or(read_at).min(read_at),
            changed_at: one.changed_at.unwrap_or(row.updated_at),
            is_running: since.is_running,
            cwd: row.cwd.clone(),
            title: [&row.title, &row.preview]
                .into_iter()
                .flatten()
                .find(|title| !title.is_empty())
                .cloned(),
            unlisted_at: None,
        };
        let mut state = self.lock();
        if state.is_over || state.deleted.contains(&row.thread) {
            return Ok(());
        }
        let length = make_folder(&self.folder)
            .and_then(|()| written(&path, &row.thread, held.as_ref(), since, &mark));
        let bytes = length.unwrap_or_else(|error| {
            tracing::warn!(kind = ?error.kind(), "a conversation with Codex could not be kept");
            std::fs::metadata(&path).map_or(0, |file| file.len())
        });
        let seen = Seen {
            read_at,
            changed_at: Some(mark.changed_at),
            is_running: mark.is_running,
            unlisted_at: None,
            bytes,
        };
        self.seen(&mut state).insert(row.thread.clone(), seen);
        Ok(())
    }

    /// Codex does not give the history of `one`: it is not asked again before that changes.
    fn pass_over(&self, one: &Listed) {
        let thread = &one.row.thread;
        let mut state = self.lock();
        let seen = self.seen(&mut state);
        let as_it_is = Seen {
            read_at: Timestamp::now(),
            changed_at: Some(one.changed_at.unwrap_or(one.row.updated_at)),
            is_running: false,
            unlisted_at: None,
            bytes: seen.get(thread).map_or(0, |seen| seen.bytes),
        };
        seen.insert(thread.clone(), as_it_is);
    }

    /// Of those that Codex lists no more, `listed` being the ones it does: they are kept for a
    /// while yet, unless they were deleted.
    fn settle_unlisted(&self, listed: &HashSet<&str>, now: Timestamp) {
        let mut state = self.lock();
        self.seen(&mut state);
        let State { seen, deleted, .. } = &mut *state;
        let mut gone = Vec::new();
        for (thread, seen) in seen.iter_mut().flatten() {
            if deleted.contains(thread) {
                // Its file could not be removed then.
                gone.push(thread.clone());
                continue;
            }
            if listed.contains(thread.as_str()) || seen.bytes == 0 {
                continue;
            }
            let Some(since) = seen.unlisted_at else {
                seen.unlisted_at = Some(now);
                if let Err(error) = self.mark_unlisted(thread, now) {
                    tracing::warn!(kind = ?error.kind(), "could not note that Codex lists a conversation no more");
                }
                continue;
            };
            if now.duration_since(since) >= UNLISTED_FOR {
                gone.push(thread.clone());
            }
        }
        for thread in gone {
            self.remove(&mut state, &thread);
        }
    }

    fn mark_unlisted(&self, thread: &str, now: Timestamp) -> io::Result<()> {
        let Some(path) = path_of(&self.folder, thread) else {
            return Ok(());
        };
        if let Some((mark, end)) = file::mark_of(&path, thread)? {
            let mark = Mark {
                unlisted_at: Some(now),
                ..mark
            };
            file::append(&path, end, &[], &mark)?;
        }
        Ok(())
    }

    /// There is no room for this one.
    fn let_go(&self, thread: &str) {
        if self.bytes(thread) > 0 {
            self.remove(&mut self.lock(), thread);
        }
    }

    /// The conversation was deleted: its copy goes, and never comes back.
    pub(crate) fn delete(&self, thread: &str) {
        let thread = thread.to_ascii_lowercase();
        let mut state = self.lock();
        self.remove(&mut state, &thread);
        state.deleted.insert(thread);
    }

    fn remove(&self, state: &mut State, thread: &str) {
        let Some(path) = path_of(&self.folder, thread) else {
            return;
        };
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(kind = ?error.kind(), "what was kept of a conversation could not be removed");
            }
            _ => {
                self.seen(state).remove(thread);
            }
        }
    }

    /// The account's Codex goes with all its records: so do these, and none is kept any more.
    pub(super) fn delete_all(&self) -> io::Result<()> {
        let mut state = self.lock();
        match std::fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        state.seen = Some(HashMap::new());
        state.is_over = true;
        Ok(())
    }
}

/// How the files in `folder` stand.
fn look_at(folder: &Path) -> HashMap<String, Seen> {
    let mut found = HashMap::new();
    let entries = match std::fs::read_dir(folder) {
        // Made with the first of them.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return found,
        entries => told(entries).into_iter().flatten().flatten(),
    };
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with(file::STAGED) {
            // From a writing that never came to its end.
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        let Some(thread) = name.strip_suffix(".jsonl").filter(|id| is_uuid(id)) else {
            continue;
        };
        let seen = match told(file::mark_of(&entry.path(), thread)).flatten() {
            Some((mark, bytes)) => Seen {
                read_at: mark.at,
                changed_at: Some(mark.changed_at),
                is_running: mark.is_running,
                unlisted_at: mark.unlisted_at,
                bytes,
            },
            None => Seen {
                read_at: Timestamp::UNIX_EPOCH,
                changed_at: None,
                is_running: false,
                unlisted_at: None,
                bytes: entry.metadata().map_or(0, |file| file.len()),
            },
        };
        found.insert(thread.to_owned(), seen);
    }
    found
}

/// The account's own folder has to be there: a copy is no reason to make one again.
fn make_folder(folder: &Path) -> io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    cm_platform::create_private_dir_new(folder).map_err(io::Error::other)
}

/// Puts what came `since` where it belongs in the file at `path`, which `held` was read from.
/// How long that is then.
fn written(
    path: &Path,
    thread: &str,
    held: Option<&Found<Ids>>,
    since: Since,
    mark: &Mark,
) -> io::Result<u64> {
    let turns: Vec<Vec<u8>> = since
        .turns
        .into_iter()
        .map(|mut turn| {
            turn.pack();
            file::line(&turn)
        })
        .collect::<io::Result<_>>()?;
    let known = held.and_then(|held| {
        let after = since.after.as_ref()?;
        let last = held
            .turns
            .iter()
            .position(|(turn, _)| turn.ids.contains(after))?;
        Some((held, last))
    });
    let Some((held, last)) = known else {
        if turns.is_empty() {
            // It keeps no index of the conversation, or nobody spoke in it yet.
            return Ok(held.map_or(0, |held| held.end));
        }
        return file::replace(path, Begin::new(thread, since.is_cut), 0..0, &turns, mark);
    };
    let new: u64 = turns.iter().map(|turn| turn.len() as u64).sum();
    if last + 1 == held.turns.len() && held.end + new <= MAX_BYTES {
        let is_as_it_was = Mark {
            changed_at: held.mark.changed_at,
            ..mark.clone()
        } == held.mark;
        if turns.is_empty() && is_as_it_was {
            // The same turn still goes on.
            return Ok(held.end);
        }
        return file::append(path, held.end, &turns, mark);
    }
    // What came after `last` is no more, or it is all too long by now.
    let (start, end) = (held.turns[0].1.start, held.turns[last].1.end);
    let is_too_long = end - start + new > MAX_BYTES;
    let room = if is_too_long { ROOM } else { MAX_BYTES };
    let mut starts = held.turns[..=last].iter().map(|(_, line)| line.start);
    let first = starts.find(|from| end - from + new <= room).unwrap_or(end);
    let begin = Begin::new(thread, held.is_cut || first > start);
    file::replace(path, begin, first..end, &turns, mark)
}

/// Copies for the tests of whoever reads them.
#[cfg(test)]
pub(crate) mod testing {
    use cm_chat::codex::past::Past;
    use serde_json::Value;

    use super::*;
    use crate::codex::official::Turns;

    /// Keeps the conversation that is listed as `row` in the folder of its account, as far as
    /// `room` goes in bytes, `turns` being its official history.
    pub(crate) fn keep(account: &Path, row: &CodexThreadRecord, turns: &Turns, room: usize) {
        let one = Listed {
            row: row.clone(),
            changed_at: Some(row.updated_at),
        };
        let mut ask = |method: &str, params: Value| {
            let answer = turns.answer(method, &params);
            answer.expect("the history alone is asked for")
        };
        let kept = Copies::new(account).read_on(&one, |is_known| {
            Past::new(&row.thread).since(is_known, room, &mut ask)
        });
        kept.expect("an answer");
    }

    /// Codex lists none of the conversations kept in `account` any more.
    pub(crate) fn unlist(account: &Path) {
        Copies::new(account).settle_unlisted(&HashSet::new(), Timestamp::now());
    }
}

#[cfg(test)]
mod tests;
