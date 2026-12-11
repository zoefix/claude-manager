//! Looking, every few seconds, at what each pending watch waits for.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use cm_platform::ProcessIdentity;
use cm_proto::{CrewCondition, CrewWatchState};
use cm_store::CrewWatchRecord;
use jiff::Timestamp;
use memchr::memmem;
use tokio_util::sync::CancellationToken;

use super::condition::{Kept, Mark, words};
use super::paths::{self, Looked};
use crate::crew::Crew;
use crate::crew::jobs::how_it_ended;
use crate::crew::news::News;
use crate::mcp::{HostJobKey, HostJobState};

const EVERY: Duration = Duration::from_secs(3);
/// Most of one log read in a look; the rest comes in the next.
const LOG_STEP: u64 = 8 * 1024 * 1024;

/// How far a log was read, while it is the same file.
#[derive(Debug, Clone, Copy)]
pub(super) struct ReadTo {
    identity: (u64, u64),
    upto: u64,
}

impl Crew {
    /// The checking loop, until `shutdown`.
    pub(in crate::crew) fn start_waits(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(EVERY) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.check_waits() => {}
                }
            }
        });
    }

    /// One look at every pending watch.
    pub(in crate::crew) async fn check_waits(self: &Arc<Self>) {
        self.check_waits_at(Timestamp::now()).await;
    }

    pub(in crate::crew) async fn check_waits_at(self: &Arc<Self>, now: Timestamp) {
        let read = self.store.call(|store| store.pending_crew_watches()).await;
        let records = match read {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the crew's watches");
                return;
            }
        };
        self.waits
            .read()
            .retain(|watch, _| records.iter().any(|record| record.id == *watch));
        self.waits
            .answer_left()
            .retain(|watch, _| records.iter().any(|record| record.id == *watch));
        for record in records {
            if self.is_closing() {
                return;
            }
            self.check_watch(record, now).await;
        }
    }

    async fn check_watch(self: &Arc<Self>, record: CrewWatchRecord, now: Timestamp) {
        let Some(kept) = Kept::read(&record.condition) else {
            let why = Some("it could not be read");
            self.end_watch(&record.id, CrewWatchState::Cancelled, why)
                .await;
            return;
        };
        if let Some(task) = &record.task
            && !self.still_waits(task, &record.id, &kept)
        {
            self.drop_wait(task, &record.id).await;
            return;
        }
        if let CrewCondition::Answer { thread, .. } = &kept.condition {
            // What it waits for is read from the board: an answer that came while the wait was
            // being kept, or while the daemon was down, still ends it.
            if let Some(task) = &record.task
                && let Some(answer) = self.answer_in(task, thread).await
            {
                self.answer_came(task, &answer).await;
                return;
            }
            if !self.answer_time_is_up(&record, &kept, now).await {
                return;
            }
            let crew = Arc::clone(self);
            self.finish(async move {
                crew.end_and_tell(record, CrewWatchState::Expired, None)
                    .await;
            })
            .await;
            return;
        }
        let roots = self
            .watched_roots(&record.project, &record.goal, record.task.as_deref())
            .await;
        let (state, seen) = match self.look(&record.id, &roots, &kept, now).await {
            Some(seen) => (CrewWatchState::Met, Some(seen)),
            None if now >= record.deadline => (CrewWatchState::Expired, None),
            None => return,
        };
        let crew = Arc::clone(self);
        // Ended and told together: a daemon that closes meanwhile cuts neither.
        self.finish(async move { crew.end_and_tell(record, state, seen).await })
            .await;
    }

    async fn end_and_tell(
        &self,
        record: CrewWatchRecord,
        state: CrewWatchState,
        seen: Option<String>,
    ) {
        let Some(ended) = self.end_watch(&record.id, state, seen.as_deref()).await else {
            return;
        };
        let is_met = state == CrewWatchState::Met;
        match &record.task {
            Some(task) => self.wake(task, &ended, is_met).await,
            None => {
                let news = News::Watch {
                    watch: ended.id,
                    what: words(&ended.condition),
                    met: is_met,
                    is_cancelled: false,
                    detail: ended.detail,
                    note: ended.note,
                };
                self.tell(&ended.goal, news, true).await;
            }
        }
    }

    /// What shows that the condition holds by `now`, when it does.
    pub(super) async fn look(
        &self,
        watch: &str,
        roots: &[PathBuf],
        kept: &Kept,
        now: Timestamp,
    ) -> Option<String> {
        match &kept.condition {
            CrewCondition::Time { at } => (now >= *at).then(|| "the time came".to_owned()),
            CrewCondition::File { path } => {
                let (path, roots, mark) = (PathBuf::from(path), roots.to_vec(), kept.mark);
                blocking(move || file_news(&path, &roots, mark)).await
            }
            CrewCondition::Files { paths } => {
                let (paths, roots, marks) = (paths.clone(), roots.to_vec(), kept.marks.clone());
                blocking(move || {
                    paths.iter().enumerate().find_map(|(index, path)| {
                        let before = marks.get(index).copied().flatten();
                        let news = file_news(Path::new(path), &roots, before)?;
                        Some(format!("{news}: {path}"))
                    })
                })
                .await
            }
            CrewCondition::Log { path, contains } => {
                let before = self.waits.read().get(watch).copied();
                let (path, roots) = (PathBuf::from(path), roots.to_vec());
                let needle = contains.clone();
                let (is_found, read) =
                    blocking(move || search(&path, &roots, before, needle.as_bytes())).await?;
                self.waits.read().insert(watch.to_owned(), read);
                is_found.then(|| "it holds that now".to_owned())
            }
            CrewCondition::Process { pid } => process_news(*pid, kept.mark),
            CrewCondition::Job { job } => {
                let host = self.host_jobs()?;
                let found = match job.parse::<HostJobKey>() {
                    Ok(key) => host.job(&key).await,
                    Err(_) => None,
                };
                match found {
                    Some(job) if job.state == HostJobState::Running => None,
                    Some(job) => Some(how_it_ended(&job)),
                    None => Some("its record is gone".to_owned()),
                }
            }
            // The board delivers the answer itself (`crew::threads`).
            CrewCondition::Answer { .. } => None,
        }
    }
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok().flatten()
}

/// What a file is now, to tell later whether it changed.
pub(super) fn file_mark(file: &File) -> Option<Mark> {
    let metadata = file.metadata().ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Mark::File {
        len: metadata.len(),
        modified_ns: u64::try_from(modified.as_nanos()).ok()?,
    })
}

fn file_news(path: &Path, roots: &[PathBuf], before: Option<Mark>) -> Option<String> {
    let Looked::File(file) = paths::look(path, roots) else {
        return None;
    };
    match before {
        None => Some("the file appeared".to_owned()),
        Some(before) => (file_mark(&file)? != before).then(|| "the file changed".to_owned()),
    }
}

/// Whether what is new of the log holds `needle`, and how far it was read.
fn search(
    path: &Path,
    roots: &[PathBuf],
    before: Option<ReadTo>,
    needle: &[u8],
) -> Option<(bool, ReadTo)> {
    let Looked::File(mut file) = paths::look(path, roots) else {
        return None;
    };
    let identity = cm_platform::file_identity(&file).ok()?;
    let len = file.metadata().ok()?.len();
    // Another file, or one cut down: from its start.
    let from = before
        .filter(|read| read.identity == identity && read.upto <= len)
        .map_or(0, |read| read.upto);
    // Read again what a match across two looks would start in.
    let overlap = needle.len().saturating_sub(1) as u64;
    let start = from.saturating_sub(overlap);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(LOG_STEP + overlap).read_to_end(&mut bytes).ok()?;
    let upto = start + bytes.len() as u64;
    // Linear whatever the log holds: members write it, so a naive search could be made slow.
    let is_found = memmem::find(&bytes, needle).is_some();
    Some((is_found, ReadTo { identity, upto }))
}

/// A process ended once none has its number that started when it did.
fn process_news(pid: u32, mark: Option<Mark>) -> Option<String> {
    let started = match mark {
        Some(Mark::Process { start_us }) => Some(start_us),
        _ => None,
    };
    match ProcessIdentity::of(pid) {
        Ok(Some(now)) if started.is_none_or(|started| started == now.start_time_us) => None,
        Ok(_) => Some("the process ended".to_owned()),
        // Not to be looked at now.
        Err(_) => None,
    }
}
