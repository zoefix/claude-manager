//! One conversation with Codex as a file of the daemon's own: a line that says which one it is,
//! one for each of its turns, oldest first, and after each writing one that says as of when all
//! that is the official history. What stands behind the last of those is from a writing that
//! never came to its end, and counts for nothing.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;

use cm_chat::codex::past::ShownTurn;
use jiff::Timestamp;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

/// A file of another format is not read, and is made anew.
const FORMAT: u32 = 1;
/// No line is longer, but for those of turns.
const SHORT_LINE: u64 = 64 * 1024;
/// A longer file is none that this module wrote.
const MAX_READ: u64 = 128 * 1024 * 1024;
/// What the name of a file begins with that is still being made.
pub(super) const STAGED: &str = ".copy-";

/// As of when a file is the official history, and how the conversation was listed then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Mark {
    /// When the history was read; where a turn went on, when that began.
    pub(super) at: Timestamp,
    /// When the conversation had last changed, by the word of Codex.
    pub(super) changed_at: Timestamp,
    /// A turn went on, which is not in the file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) is_running: bool,
    /// The folder it is in, as Linux names it.
    pub(super) cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    /// Since when Codex lists it no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) unlisted_at: Option<Timestamp>,
}

/// Which conversation a file is of.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Begin {
    format: u32,
    thread: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_cut: bool,
}

impl Begin {
    /// `is_cut`: it has older turns than the file, for which there was no room.
    pub(super) fn new(thread: &str, is_cut: bool) -> Self {
        Self {
            format: FORMAT,
            thread: thread.to_owned(),
            is_cut,
        }
    }

    fn is_of(&self, thread: &str) -> bool {
        self.format == FORMAT && self.thread == thread
    }
}

/// One line, a turn being read as a `T`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Written<T> {
    Copy(Begin),
    Turn(T),
    Mark(Mark),
}

/// Which turn it is, and nothing of what is in it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Ids {
    pub(super) ids: Vec<String>,
    /// It has no end of its own.
    #[serde(default)]
    is_broken_off: bool,
}

/// What a file holds, its turns read as `T`.
#[derive(Debug)]
pub(super) struct Found<T> {
    /// Oldest first, each with where its line is.
    pub(super) turns: Vec<(T, Range<u64>)>,
    pub(super) is_cut: bool,
    pub(super) mark: Mark,
    /// Where what counts of the file ends.
    pub(super) end: u64,
}

impl Found<Ids> {
    /// The turns that never change any more, by their ids: all but a newest one without an end,
    /// which a program in a terminal may have gone on with. Nothing does once another turn ran.
    pub(super) fn settled(&self) -> HashSet<&str> {
        let is_open = |(turn, _): &(Ids, _)| turn.is_broken_off && !self.mark.is_running;
        let settled = match self.turns.split_last() {
            Some((newest, others)) if is_open(newest) => others,
            _ => self.turns.as_slice(),
        };
        let ids = settled.iter().flat_map(|(turn, _)| &turn.ids);
        ids.map(String::as_str).collect()
    }
}

/// What the file at `path` holds of `thread`; `None` where there is none to go by. Blocking, as
/// all else here.
pub(super) fn read<T: DeserializeOwned>(path: &Path, thread: &str) -> io::Result<Option<Found<T>>> {
    let Some(file) = open(path)? else {
        return Ok(None);
    };
    let mut lines = BufReader::new(file.take(MAX_READ));
    let mut line = Vec::new();
    let mut at = 0;
    let mut turns = Vec::new();
    let (mut begun, mut marked) = (None, None);
    loop {
        line.clear();
        let from = at;
        at += lines.read_until(b'\n', &mut line)? as u64;
        match whole(&line) {
            Some(Written::Copy(begin)) if begun.is_none() && begin.is_of(thread) => {
                begun = Some(begin.is_cut);
            }
            Some(Written::Turn(turn)) if begun.is_some() => turns.push((turn, from..at)),
            Some(Written::Mark(mark)) if begun.is_some() => marked = Some((mark, turns.len(), at)),
            _ => break,
        }
    }
    let Some((is_cut, (mark, count, end))) = begun.zip(marked) else {
        return Ok(None);
    };
    turns.truncate(count);
    Ok(Some(Found {
        turns,
        is_cut,
        mark,
        end,
    }))
}

/// As of when the file at `path` is the history of `thread`, and how long it is, by its first
/// and its last line alone; `None` where those do not say.
pub(super) fn mark_of(path: &Path, thread: &str) -> io::Result<Option<(Mark, u64)>> {
    let Some(mut file) = open(path)? else {
        return Ok(None);
    };
    let mut first = Vec::new();
    BufReader::new(Read::by_ref(&mut file).take(SHORT_LINE)).read_until(b'\n', &mut first)?;
    let begun = whole::<IgnoredAny>(&first);
    if !matches!(begun, Some(Written::Copy(begin)) if begin.is_of(thread)) {
        return Ok(None);
    }
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(SHORT_LINE)))?;
    let mut end = Vec::new();
    file.take(SHORT_LINE).read_to_end(&mut end)?;
    let last = end.split_inclusive(|byte| *byte == b'\n').next_back();
    Ok(match last.and_then(whole::<IgnoredAny>) {
        Some(Written::Mark(mark)) => Some((mark, length)),
        _ => None,
    })
}

/// `None` for a line that was not written to its end, or by somebody else.
fn whole<T: DeserializeOwned>(line: &[u8]) -> Option<Written<T>> {
    serde_json::from_slice(line.strip_suffix(b"\n")?).ok()
}

fn open(path: &Path) -> io::Result<Option<File>> {
    match cm_platform::open_without_links(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        file => file.map(Some),
    }
}

/// `turn`, packed, as a line of a file.
pub(super) fn line(turn: &ShownTurn) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    write(&mut line, &Written::Turn(turn))?;
    Ok(line)
}

/// Puts `turns`, which are lines, behind the first `end` bytes of the file, and `mark` behind
/// them. How long the file is then.
pub(super) fn append(path: &Path, end: u64, turns: &[Vec<u8>], mark: &Mark) -> io::Result<u64> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    file.set_len(end)?;
    file.seek(SeekFrom::Start(end))?;
    let mut out = BufWriter::new(&mut file);
    finish(&mut out, turns, mark)?;
    drop(out);
    file.sync_data()?;
    Ok(file.metadata()?.len())
}

/// Makes the file anew, in one step: after `begin` with those lines of the one there is that are
/// at `old`, then `turns`, then `mark`. How long it is then.
pub(super) fn replace(
    path: &Path,
    begin: Begin,
    old: Range<u64>,
    turns: &[Vec<u8>],
    mark: &Mark,
) -> io::Result<u64> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("a copy has a folder"))?;
    let mut staged = tempfile::Builder::new()
        .prefix(STAGED)
        .tempfile_in(folder)?;
    #[cfg(windows)]
    cm_platform::protect_private_file(staged.path(), staged.as_file())?;
    cm_platform::check_private_file(staged.as_file())?;
    let mut out = BufWriter::new(staged.as_file_mut());
    write(&mut out, &Written::<()>::Copy(begin))?;
    if !old.is_empty() {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(old.start))?;
        io::copy(&mut file.take(old.end - old.start), &mut out)?;
    }
    finish(&mut out, turns, mark)?;
    drop(out);
    staged.as_file().sync_all()?;
    let length = staged.as_file().metadata()?.len();
    staged.persist(path).map_err(|error| error.error)?;
    Ok(length)
}

fn finish(out: &mut impl Write, turns: &[Vec<u8>], mark: &Mark) -> io::Result<()> {
    for turn in turns {
        out.write_all(turn)?;
    }
    write(out, &Written::<()>::Mark(mark.clone()))?;
    out.flush()
}

fn write<T: Serialize>(out: &mut impl Write, line: &Written<T>) -> io::Result<()> {
    serde_json::to_writer(&mut *out, line).map_err(io::Error::other)?;
    out.write_all(b"\n")
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
