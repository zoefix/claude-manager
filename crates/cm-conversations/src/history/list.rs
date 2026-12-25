//! A page of accounts' recent conversations (`chat.list`'s `recent`): the transcripts on this
//! computer, and those the daemon knows of only inside an account's Linux, newest first by
//! when the record last changed. A transcript is read (its head and tail, as `history.py`'s
//! list does) only when its page is asked for. The cursor is the last conversation a page
//! looked at, so pages stay in step while new conversations come in at the top.
//!
//! As in the daemon's own list and in `history.py`'s, a conversation only given a name counts.
//! Unlike in the latter, only session ids in Claude Code's lower case are listed, and one whose
//! folder names no working directory anywhere is listed under the folder itself.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use cm_chat_proto::limits::{LIST_PAGE, MAX_LIST_PAGE};
use cm_chat_proto::{ChatListEntry, ChatRef, ConversationState, InstanceId, is_session_id};
use jiff::Timestamp;

use super::error::HistoryError;
use super::storage::Storage;
use crate::transcript::{HEAD_SCAN, MAX_RECORD, Transcript, TranscriptScan, head_record, one_line};
use crate::{Judge, MAX_TITLE, Rules, person_prompt, transcript_cwd};

const PREFIX: &str = "l1";
const MAX_CURSOR: usize = 128;
/// Entries listed per folder, and transcripts looked at in all.
const MAX_FILES: usize = 10_000;
const MAX_CANDIDATES: usize = 50_000;
/// Transcripts of a folder tried for its working directory.
const MAX_CWD_TRIES: usize = 20;

/// One account's conversations.
#[derive(Debug, Clone)]
pub struct ListSource {
    pub instance: InstanceId,
    /// Its project folders on this computer.
    pub folders: Vec<PathBuf>,
    /// How a working directory is listed, as `Rules::place` says.
    pub rules: Rules,
    /// Conversations the daemon knows of whose record is only in the account's Linux.
    pub linux_only: Vec<LinuxOnly>,
}

/// A conversation listed from what the daemon learned inside Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxOnly {
    pub session: String,
    pub title: String,
    pub project: String,
    pub worktree: Option<String>,
    pub updated_at: Timestamp,
    pub is_headless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListPage {
    /// Newest first.
    pub recent: Vec<ChatListEntry>,
    /// More are older: the cursor for the next page.
    pub cursor: Option<String>,
    /// Time ran out before the page was full; the cursor goes on from where it stopped.
    pub is_partial: bool,
}

type Key = (Reverse<i64>, InstanceId, String);

enum Found {
    Host { source: usize, folder: usize },
    Linux { source: usize, at: usize },
}

/// The page of conversations after `cursor` (a page's own), at most `limit` of them
/// ([`LIST_PAGE`] when none is given). Transcripts are read until the page is full or
/// `deadline` passes, at least one each time.
pub fn list(
    sources: &[ListSource],
    cursor: Option<&str>,
    limit: Option<u32>,
    deadline: Instant,
) -> Result<ListPage, HistoryError> {
    let limit = match limit {
        None => LIST_PAGE,
        Some(limit) if (1..=MAX_LIST_PAGE).contains(&limit) => limit,
        Some(_) => return Err(HistoryError::BadLimit),
    } as usize;
    let after = cursor.map(parse).transpose()?;
    let mut found = candidates(sources);
    found.sort_by(|left, right| left.0.cmp(&right.0));
    let mut page = ListPage {
        recent: Vec::new(),
        cursor: None,
        is_partial: false,
    };
    let mut folder_cwds = HashMap::new();
    let mut last: Option<&Key> = None;
    let start = after
        .as_ref()
        .map_or(0, |after| found.partition_point(|(key, _)| key <= after));
    for (key, place) in &found[start..] {
        if page.recent.len() == limit {
            page.cursor = last.map(encode);
            return Ok(page);
        }
        if last.is_some() && Instant::now() > deadline {
            page.is_partial = true;
            page.cursor = last.map(encode);
            return Ok(page);
        }
        last = Some(key);
        page.recent
            .extend(entry(sources, key, place, &mut folder_cwds));
    }
    Ok(page)
}

fn candidates(sources: &[ListSource]) -> Vec<(Key, Found)> {
    let mut newest: HashMap<(InstanceId, String), (i64, Found)> = HashMap::new();
    for (source_at, source) in sources.iter().enumerate() {
        for (folder_at, folder) in source.folders.iter().enumerate() {
            for (session, at) in transcripts(folder) {
                if newest.len() >= MAX_CANDIDATES {
                    break;
                }
                let found = Found::Host {
                    source: source_at,
                    folder: folder_at,
                };
                let key = (source.instance, session);
                // The same conversation twice: the newer record.
                if newest.get(&key).is_none_or(|(known, _)| *known < at) {
                    newest.insert(key, (at, found));
                }
            }
        }
        for (at, known) in source.linux_only.iter().enumerate() {
            if !is_session_id(&known.session) || newest.len() >= MAX_CANDIDATES {
                continue;
            }
            let key = (source.instance, known.session.clone());
            newest.entry(key).or_insert((
                known.updated_at.as_millisecond(),
                Found::Linux {
                    source: source_at,
                    at,
                },
            ));
        }
    }
    newest
        .into_iter()
        .map(|((instance, session), (at, found))| ((Reverse(at), instance, session), found))
        .collect()
}

/// The `<session>.jsonl` plain files of a folder, with when each last changed.
fn transcripts(folder: &std::path::Path) -> Vec<(String, i64)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .take(MAX_FILES)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let session = name.strip_suffix(".jsonl")?;
            if !is_session_id(session) || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((session.to_owned(), millis(modified)))
        })
        .collect()
}

fn millis(time: SystemTime) -> i64 {
    Timestamp::try_from(time).map_or(0, |at| at.as_millisecond())
}

fn entry(
    sources: &[ListSource],
    key: &Key,
    found: &Found,
    folder_cwds: &mut HashMap<(usize, usize), Option<String>>,
) -> Option<ChatListEntry> {
    let (Reverse(at), instance, session) = key;
    let updated_at = Timestamp::from_millisecond(*at).unwrap_or(Timestamp::UNIX_EPOCH);
    let base = |title, project, worktree, is_linux_only, is_headless| ChatListEntry {
        chat: ChatRef {
            instance: *instance,
            session: session.clone(),
        },
        provider: cm_chat_proto::Provider::Claude,
        title,
        project,
        worktree,
        updated_at,
        state: ConversationState::Finished,
        need: None,
        is_unseen: false,
        is_linux_only,
        parent: None,
        is_headless,
        previous: Vec::new(),
    };
    match *found {
        Found::Linux { source, at } => {
            let known = sources.get(source)?.linux_only.get(at)?;
            Some(base(
                known.title.clone(),
                known.project.clone(),
                known.worktree.clone(),
                true,
                known.is_headless,
            ))
        }
        Found::Host { source, folder } => {
            let list = sources.get(source)?;
            let path = list.folders.get(folder)?;
            let storage = Storage::new(path, session).ok()?;
            let mut file = storage.transcript().ok()?;
            let len = file.metadata().ok()?.len();
            let transcript = TranscriptScan::read(&mut file, len).ok()?.transcript;
            if !transcript.is_conversation() {
                return None;
            }
            let cwd = match &transcript.cwd {
                Some(cwd) => Some(cwd.clone()),
                None => folder_cwds
                    .entry((source, folder))
                    .or_insert_with(|| folder_cwd(path))
                    .clone(),
            };
            // Without a working directory anywhere in its folder, the folder names the project.
            let (project, worktree) = match cwd {
                Some(cwd) => {
                    let cwd = Judge::new(&list.rules).listed(path, cwd);
                    let place = list.rules.place(&cwd);
                    (place.project, place.worktree)
                }
                None => (path.to_string_lossy().into_owned(), None),
            };
            let title = title_of(&transcript, &storage);
            Some(base(
                title,
                project,
                worktree,
                false,
                transcript.is_headless(),
            ))
        }
    }
}

/// Claude Code's title, else the first message's, else its first line as it is.
fn title_of(transcript: &Transcript, storage: &Storage) -> String {
    if let (Some(title), _) = transcript.titles.best() {
        return title.to_owned();
    }
    if let Some(title) = transcript
        .prompt
        .as_ref()
        .and_then(|prompt| prompt.title.clone())
    {
        return title;
    }
    first_prompt(storage).map_or_else(String::new, |prompt| one_line(&prompt, MAX_TITLE))
}

/// The first message a person wrote, within the head.
fn first_prompt(storage: &Storage) -> Option<String> {
    use std::io::{BufRead, BufReader, Read};
    let file = storage.transcript().ok()?;
    let mut lines = BufReader::new(file.take(HEAD_SCAN + MAX_RECORD)).split(b'\n');
    let mut read = 0;
    while read < HEAD_SCAN {
        let line = lines.next()?.ok()?;
        read += line.len() as u64 + 1;
        if let Some(prompt) = person_prompt(&head_record(&line)) {
            return Some(prompt);
        }
    }
    None
}

/// The working directory the folder's newest transcripts name, for one that names none.
fn folder_cwd(folder: &std::path::Path) -> Option<String> {
    let mut found = transcripts(folder);
    found.sort_by_key(|(_, at)| Reverse(*at));
    found
        .into_iter()
        .take(MAX_CWD_TRIES)
        .find_map(|(session, _)| {
            let storage = Storage::new(folder, &session).ok()?;
            transcript_cwd(storage.transcript().ok()?, HEAD_SCAN)
        })
}

fn encode(key: &Key) -> String {
    let (Reverse(at), instance, session) = key;
    format!("{PREFIX}.{at}.{instance}.{session}")
}

fn parse(cursor: &str) -> Result<Key, HistoryError> {
    if cursor.len() > MAX_CURSOR {
        return Err(HistoryError::BadCursor);
    }
    let mut parts = cursor.split('.');
    let (Some(PREFIX), Some(at), Some(instance), Some(session), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(HistoryError::BadCursor);
    };
    let at = at.parse::<i64>().map_err(|_| HistoryError::BadCursor)?;
    let instance = instance
        .parse::<InstanceId>()
        .map_err(|_| HistoryError::BadCursor)?;
    if !is_session_id(session) {
        return Err(HistoryError::BadCursor);
    }
    Ok((Reverse(at), instance, session.to_owned()))
}
