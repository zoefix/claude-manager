//! Whether anything that could change a list happened in the folders it is read from on this
//! computer (`docs/conversation-sync.md` 〈對話列表〉). Each folder is watched while lists are
//! read from it (`cm_platform::folder_events`), and every change to its project folders or the
//! transcripts right in them is counted, so a list built again while none came can reuse what
//! was read last. A folder that cannot be watched is read every time, as before. Blocking.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
use cm_platform::folder_events::Handler;
use cm_platform::folder_events::{
    KERNEL_DROPPED, MUST_SCAN_SUBDIRS, ROOT_CHANGED, RawEvent, Stream, USER_DROPPED,
};

/// How long the system gathers events before handing them over. A list first asks for those
/// still waiting, so this only spaces the deliveries while transcripts are being written.
const LATENCY: Duration = Duration::from_millis(500);
/// How far below a watched folder a change can matter: a list reads its project folders and
/// the transcripts right in them, never what is further down (sub-agents, tool output).
const DEEPEST: usize = 2;

/// The folders lists are read from, each watched while lists use it.
#[derive(Default)]
pub(super) struct FolderChanges {
    watched: Mutex<HashMap<PathBuf, Watched>>,
    /// Folders that could not be watched, so that is said once.
    refused: Mutex<HashSet<PathBuf>>,
    streams: AtomicU64,
    #[cfg(test)]
    is_refusing: bool,
    /// Every event told so far, by its path and flags; one in here is counted.
    #[cfg(test)]
    told: Arc<Mutex<Vec<(PathBuf, u32)>>>,
}

struct Watched {
    /// The folder with its links resolved, where its stream watches.
    resolved: PathBuf,
    stream: Stream,
    seen: Arc<Seen>,
    used_at: Instant,
}

/// What one stream counted.
struct Seen {
    stream: u64,
    changes: AtomicU64,
    /// The folder itself was moved, deleted or replaced: it is watched anew at the next mark.
    is_moved: AtomicBool,
}

/// Where the folders of a list stood at one point: for each, missing, or which stream watched
/// it and how many changes it had counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mark(Vec<Option<(u64, u64)>>);

impl FolderChanges {
    /// Watches nothing, as when no folder can be watched.
    #[cfg(test)]
    pub(super) fn refusing() -> Self {
        Self {
            is_refusing: true,
            ..Self::default()
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, Watched>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where `folders` stand now, every change made in them so far counted; `None` when one of
    /// them cannot be watched, and a list must be read anew. A folder is watched from its
    /// first mark on.
    pub(super) fn mark(&self, folders: &[&Path], now: Instant) -> Option<Mark> {
        let mut watched = self.lock();
        let mut mark = Vec::with_capacity(folders.len());
        for folder in folders {
            let resolved = match fs::canonicalize(folder) {
                Ok(resolved) => resolved,
                Err(error) => {
                    watched.remove(*folder);
                    if error.kind() != io::ErrorKind::NotFound {
                        return None;
                    }
                    mark.push(None);
                    continue;
                }
            };
            let is_current = watched.get(*folder).is_some_and(|known| {
                known.resolved == resolved && !known.seen.is_moved.load(Ordering::Acquire)
            });
            if !is_current {
                watched.remove(*folder);
                let started = self.start(resolved, now)?;
                watched.insert(folder.to_path_buf(), started);
            }
            let known = watched.get_mut(*folder)?;
            known.used_at = now;
            // What happened before now is counted once the stream has handed it over.
            known.stream.flush();
            mark.push(Some((
                known.seen.stream,
                known.seen.changes.load(Ordering::Acquire),
            )));
        }
        Some(Mark(mark))
    }

    fn start(&self, resolved: PathBuf, now: Instant) -> Option<Watched> {
        #[cfg(test)]
        if self.is_refusing {
            return None;
        }
        let seen = Arc::new(Seen {
            stream: self.streams.fetch_add(1, Ordering::Relaxed),
            changes: AtomicU64::new(0),
            is_moved: AtomicBool::new(false),
        });
        let counted = Arc::clone(&seen);
        let root = resolved.clone();
        let handler = Box::new(move |events: &[RawEvent<'_>]| {
            if events.iter().any(|event| event.flags & ROOT_CHANGED != 0) {
                counted.is_moved.store(true, Ordering::Release);
            }
            if events.iter().any(|event| counts(&root, event)) {
                counted.changes.fetch_add(1, Ordering::Release);
            }
        });
        #[cfg(test)]
        let handler = self.noting(handler);
        match Stream::start(&resolved, LATENCY, handler) {
            Ok(stream) => {
                self.refused
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&resolved);
                Some(Watched {
                    resolved,
                    stream,
                    seen,
                    used_at: now,
                })
            }
            Err(error) => {
                let is_new = self
                    .refused
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(resolved);
                if is_new {
                    tracing::info!(%error, "a conversation folder cannot be watched; its list is read every time");
                }
                None
            }
        }
    }

    /// Counts a change in every watched folder: the daemon made one itself, and the system may
    /// tell of it late.
    pub(super) fn count_own(&self) {
        for known in self.lock().values() {
            known.seen.changes.fetch_add(1, Ordering::Release);
        }
    }

    /// Stops watching folders no list used in the last `unused`.
    pub(super) fn forget_unused(&self, unused: Duration, now: Instant) {
        self.lock()
            .retain(|_, known| now.saturating_duration_since(known.used_at) < unused);
    }

    /// Stops watching `folder` now. On Windows a stream keeps its folder open, and nothing
    /// above an open folder can be moved. Blocking: the stream's thread is joined.
    pub(super) fn forget(&self, folder: &Path) {
        // Taken out first, so the stream stops after the lock is let go.
        let stopped = self.lock().remove(folder);
        drop(stopped);
    }

    #[cfg(test)]
    pub(super) fn is_watching(&self, folder: &Path) -> bool {
        self.lock().contains_key(folder)
    }

    #[cfg(test)]
    pub(super) fn told(&self) -> Vec<(PathBuf, u32)> {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `handler`, with what it is given kept in `told`: locked while it counts, so a test sees
    /// an event and its count together.
    #[cfg(test)]
    fn noting(&self, handler: Handler) -> Handler {
        let told = Arc::clone(&self.told);
        Box::new(move |events: &[RawEvent<'_>]| {
            let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
            handler(events);
            told.extend(events.iter().map(|event| {
                let path = String::from_utf8_lossy(event.path).into_owned();
                (PathBuf::from(path), event.flags)
            }));
        })
    }
}

/// Whether an event may change a list read from `root`: one about a project folder, a
/// transcript right in one or the folder itself, and every report of lost events.
fn counts(root: &Path, event: &RawEvent<'_>) -> bool {
    if event.flags & (MUST_SCAN_SUBDIRS | USER_DROPPED | KERNEL_DROPPED | ROOT_CHANGED) != 0 {
        return true;
    }
    let Ok(path) = std::str::from_utf8(event.path) else {
        return true;
    };
    depth_below(Path::new(path), root).is_none_or(|depth| depth <= DEEPEST)
}

/// How many names `path` is below `root`, names compared regardless of ASCII case; `None` when
/// it is not below it.
fn depth_below(path: &Path, root: &Path) -> Option<usize> {
    let mut parts = path.components();
    for expected in root.components() {
        let part = parts.next()?;
        let is_same = match (expected, part) {
            (Component::Normal(expected), Component::Normal(part)) => {
                expected.eq_ignore_ascii_case(part)
            }
            (expected, part) => expected == part,
        };
        if !is_same {
            return None;
        }
    }
    Some(parts.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(path: &str, flags: u32) -> bool {
        counts(
            Path::new("/Users/me/.claude/projects"),
            &RawEvent {
                path: path.as_bytes(),
                flags,
            },
        )
    }

    #[test]
    fn only_project_folders_and_their_transcripts_count() {
        assert!(event("/Users/me/.claude/projects", 0));
        assert!(event("/Users/me/.claude/projects/-Users-me-app", 0));
        assert!(event("/Users/me/.claude/projects/-Users-me-app/a.jsonl", 0));
        assert!(event("/USERS/me/.Claude/projects/-Users-me-app/a.jsonl", 0));
        assert!(!event(
            "/Users/me/.claude/projects/-Users-me-app/a/subagents/agent-1.jsonl",
            0
        ));
        assert!(!event(
            "/Users/me/.claude/projects/-Users-me-app/a/tool-results",
            0
        ));
        // Elsewhere is no project folder, but a stream says nothing it was not asked for.
        assert!(event("/Users/me/other/a.jsonl", 0));
    }

    #[test]
    fn lost_events_always_count() {
        let deep = "/Users/me/.claude/projects/-Users-me-app/a/subagents/agent-1.jsonl";
        for flag in [
            MUST_SCAN_SUBDIRS,
            USER_DROPPED,
            KERNEL_DROPPED,
            ROOT_CHANGED,
        ] {
            assert!(event(deep, flag));
            assert!(event("", flag));
        }
    }

    #[test]
    #[cfg_attr(target_os = "linux", ignore = "macOS only: Linux watches no folder")]
    fn forgetting_a_folder_stops_only_its_watch() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let changes = FolderChanges::default();
        assert!(changes.mark(&[&first, &second], Instant::now()).is_some());

        changes.forget(&first);

        assert!(!changes.is_watching(&first));
        assert!(changes.is_watching(&second));
        assert!(changes.mark(&[&first], Instant::now()).is_some());
        assert!(changes.is_watching(&first), "a later list watches it again");
    }

    #[cfg(windows)]
    #[test]
    fn a_watched_folder_keeps_the_folder_above_it_from_moving_until_forgotten() {
        let directory = tempfile::tempdir().unwrap();
        let account = directory.path().join("account");
        let conversations = account.join("conversations");
        fs::create_dir_all(&conversations).unwrap();
        let trashed = directory.path().join("trashed");
        let changes = FolderChanges::default();
        assert!(changes.mark(&[&conversations], Instant::now()).is_some());

        let refused = fs::rename(&account, &trashed).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(5), "access denied: {refused}");

        changes.forget(&conversations);
        fs::rename(&account, &trashed).unwrap();
    }
}
