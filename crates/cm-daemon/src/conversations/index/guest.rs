//! An account's conversations while Linux keeps them on its own disk (conversation sync off,
//! or its view not mounted): listed by Linux while it runs (at most every few seconds, reading
//! only what changed since), and the last good list kept in
//! `instances/<id>/conversation-index.json` to serve while Linux is stopped or cannot be asked.
//! The file is written only when the list in it changed, and a deleted conversation leaves it
//! at once, also when a listing begun before the delete lands after it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_instance::{KnownTranscript, ListedTranscript, TranscriptFile, TranscriptListing};
use cm_proto::MAX_INDEXED_CONVERSATIONS;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::found::{Found, fill_unknown_folders, from_millis};

const SAVED_FILE: &str = "conversation-index.json";
/// Largest saved list read back; written lists stay well under it.
const MAX_SAVED_BYTES: u64 = 16 * 1024 * 1024;

/// The last list Linux gave, as kept on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub(super) read_at: Timestamp,
    pub(super) is_partial: bool,
    pub(super) conversations: Vec<Found>,
}

impl Saved {
    /// The same list, whenever it was read.
    fn is_same_list(&self, other: &Self) -> bool {
        self.is_partial == other.is_partial && self.conversations == other.conversations
    }
}

#[derive(Debug, Default)]
pub(super) struct GuestState {
    inner: Mutex<Inner>,
    /// Held while the saved list is written, so the file ends with the newest list.
    writing: Mutex<()>,
}

#[derive(Debug, Default)]
struct Inner {
    /// Every transcript of the last listing, read or not a conversation.
    transcripts: HashMap<String, Listed>,
    /// The last good listing, as it was saved or would be.
    answer: Option<Saved>,
    /// What the saved file holds, as far as known: as read back or last written.
    on_disk: Option<Saved>,
    /// Whether the last try failed, and when it was.
    tried: Option<(Instant, bool)>,
    is_saved_loaded: bool,
    /// While Linux lists, the conversations deleted since it began: what it saw of them is
    /// gone.
    deleted_while_listing: Option<HashSet<String>>,
}

#[derive(Debug, Clone)]
struct Listed {
    file: TranscriptFile,
    /// `None` for a transcript that is no conversation.
    found: Option<Found>,
}

impl Inner {
    /// Reads the saved list the first time it is needed. Blocking.
    fn load_once(&mut self, folder: &Path) {
        if !self.is_saved_loaded {
            self.is_saved_loaded = true;
            self.on_disk = load(&saved_path(folder));
            self.answer.clone_from(&self.on_disk);
        }
    }
}

impl GuestState {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether Linux was asked within `every`.
    pub(super) fn was_tried_within(&self, every: Duration) -> bool {
        self.lock()
            .tried
            .is_some_and(|(at, _)| at.elapsed() < every)
    }

    /// A listing begins: what it need not read again. Listings take turns, each ending with
    /// [`Self::answered`].
    pub(super) fn start(&self) -> Vec<KnownTranscript> {
        let mut inner = self.lock();
        inner.deleted_while_listing = Some(HashSet::new());
        inner
            .transcripts
            .values()
            .map(|listed| KnownTranscript {
                session: listed.file.session.clone(),
                mtime_ms: listed.file.mtime_ms,
                size: listed.file.size,
            })
            .collect()
    }

    /// Takes in what Linux answered to the listing that began last, or that it could not.
    /// Blocking: reads the saved list the first time.
    pub(super) fn answered(
        &self,
        listing: Option<TranscriptListing>,
        now: Timestamp,
        folder: &Path,
    ) {
        let mut inner = self.lock();
        let deleted = inner.deleted_while_listing.take().unwrap_or_default();
        let Some(listing) = listing else {
            inner.tried = Some((Instant::now(), true));
            return;
        };
        inner.load_once(folder);
        inner.tried = Some((Instant::now(), false));
        let mut earlier = std::mem::take(&mut inner.transcripts);
        for listed in listing.transcripts {
            match listed {
                ListedTranscript::Same { session }
                | ListedTranscript::Unread {
                    file: TranscriptFile { session, .. },
                } => {
                    if let Some(kept) = earlier.remove(&session) {
                        inner.transcripts.insert(session, kept);
                    }
                }
                ListedTranscript::Read { file, transcript } => {
                    if deleted.contains(&file.session) {
                        continue;
                    }
                    let found = Found::of(
                        &file.session,
                        &transcript,
                        from_millis(file.mtime_ms),
                        false,
                    );
                    inner
                        .transcripts
                        .insert(file.session.clone(), Listed { file, found });
                }
            }
        }
        let conversations = fill_unknown_folders(
            inner
                .transcripts
                .values()
                .filter_map(|listed| Some((listed.file.project.clone(), listed.found.clone()?)))
                .collect(),
        );
        inner.answer = Some(Saved {
            read_at: now,
            is_partial: listing.is_partial,
            conversations: newest(conversations),
        });
    }

    /// Takes a deleted conversation out of the list, and out of a listing under way; whether
    /// the list had it. Blocking: reads the saved list the first time.
    pub(super) fn forget(&self, session: &str, folder: &Path) -> bool {
        let mut inner = self.lock();
        inner.load_once(folder);
        if let Some(deleted) = &mut inner.deleted_while_listing {
            deleted.insert(session.to_owned());
        }
        inner.transcripts.remove(session);
        let Some(answer) = &mut inner.answer else {
            return false;
        };
        let before = answer.conversations.len();
        answer
            .conversations
            .retain(|conversation| conversation.session != session);
        answer.conversations.len() != before
    }

    /// Every one of them was deleted: takes them all out as [`Self::forget`] does, and the saved
    /// list away. Answers which they were. Blocking.
    pub(super) fn forget_all(&self, folder: &Path) -> io::Result<HashSet<String>> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut inner = self.lock();
        inner.load_once(folder);
        match fs::remove_file(saved_path(folder)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => inner.on_disk = None,
        }
        let listed = std::mem::take(&mut inner.transcripts).into_keys();
        let mut sessions: HashSet<String> = listed.collect();
        let answered = inner.answer.take().into_iter();
        sessions.extend(
            answered
                .flat_map(|saved| saved.conversations)
                .map(|found| found.session),
        );
        if let Some(deleted) = &mut inner.deleted_while_listing {
            deleted.extend(sessions.iter().cloned());
        }
        Ok(sessions)
    }

    /// Writes the list to `folder` when it is not what the saved file holds; whether it
    /// wrote. Blocking.
    pub(super) fn keep(&self, folder: &Path) -> io::Result<bool> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = {
            let inner = self.lock();
            match &inner.answer {
                Some(answer)
                    if !inner
                        .on_disk
                        .as_ref()
                        .is_some_and(|on_disk| on_disk.is_same_list(answer)) =>
                {
                    answer.clone()
                }
                _ => return Ok(false),
            }
        };
        save(folder, &answer)?;
        self.lock().on_disk = Some(answer);
        Ok(true)
    }

    /// The last good list, and whether it came from Linux just now (rather than a saved one or
    /// one from before a failed try). Blocking: reads the saved list the first time.
    pub(super) fn answer(&self, folder: &Path, is_running: bool) -> Option<(Saved, bool)> {
        let mut inner = self.lock();
        inner.load_once(folder);
        let is_live = is_running && inner.tried.is_some_and(|(_, is_failed)| !is_failed);
        inner.answer.clone().map(|answer| (answer, is_live))
    }
}

fn newest(mut conversations: Vec<Found>) -> Vec<Found> {
    conversations.sort_unstable_by(|first, second| {
        second
            .updated_at
            .cmp(&first.updated_at)
            .then_with(|| first.session.cmp(&second.session))
    });
    conversations.truncate(MAX_INDEXED_CONVERSATIONS);
    conversations
}

/// The saved list, without anything a list could not hold; `None` when there is none or it is
/// unreadable. Blocking.
fn load(path: &Path) -> Option<Saved> {
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_SAVED_BYTES {
        tracing::warn!("the saved conversation list is too large to read");
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_SAVED_BYTES).read_to_end(&mut bytes).ok()?;
    let mut saved: Saved = match serde_json::from_slice(&bytes) {
        Ok(saved) => saved,
        Err(error) => {
            tracing::warn!(error = %error, "the saved conversation list is unreadable");
            return None;
        }
    };
    saved.conversations.retain(Found::is_valid);
    saved.conversations.truncate(MAX_INDEXED_CONVERSATIONS);
    Some(saved)
}

/// Replaces the saved list in one step, readable by this user only. Blocking.
fn save(folder: &Path, saved: &Saved) -> io::Result<()> {
    let json = serde_json::to_vec(saved).map_err(io::Error::other)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".conversation-index.")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    staged.write_all(&json)?;
    staged.as_file().sync_all()?;
    staged
        .persist(folder.join(SAVED_FILE))
        .map_err(|error| error.error)?;
    Ok(())
}

/// Where an account's saved list is.
fn saved_path(instance_folder: &Path) -> PathBuf {
    instance_folder.join(SAVED_FILE)
}

#[cfg(test)]
#[path = "guest_tests.rs"]
mod tests;
