//! The commands accounts' sessions run on this computer through the `host` server, as
//! cm-hostctl records them: listed for the jobs panel, reported when they end, stopped on
//! request, and stopped with their connection when cm-hostctl could not.

mod alive;
mod cleanup;
mod connection;
mod own;
#[cfg(unix)]
mod own_follow;
mod queue;
mod record;
mod state;
mod tail;
#[cfg(all(test, unix))]
mod tests;
mod types;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cm_model::InstanceId;
use cm_platform::ProcessIdentity;
use jiff::Timestamp;
use tokio::sync::OnceCell;

use self::alive::Alive;
use self::cleanup::is_expired;
use self::connection::{Live, caller_key, persist_owner};
pub(crate) use self::own::{MAX_OWN_RUNNING, OwnStart, OwnStartError};
use self::record::{
    CONNECTION_FILE, ConnectionNote, Marker, Record, has_marker, note_told_to_stop, read_json,
    record_path, records, set_marker,
};
use self::state::{Around, describe, timestamp};
use self::types::is_connection_id;
pub(crate) use self::types::{
    BUILD_SLOTS, BuildEntry, BuildQueue, EndCause, HostJob, HostJobKey, HostJobKind, HostJobState,
    JobOwner, StopJobError,
};

/// How long a command asked to stop may take before it is forced.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// How long cm-hostctl is given to record how a stopped command ended.
const SETTLE: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(50);
/// Most connection folders looked at, newest first.
const MAX_CONNECTIONS: usize = 2000;
/// Longest text taken from a build slot note.
const MAX_NOTE_CHARS: usize = 300;

pub(crate) struct HostJobs {
    /// The accounts' folders; records go in `<id>/hostctl/jobs/<connection>`.
    instances: Option<PathBuf>,
    /// The build slot folder every account's cm-hostctl shares.
    build_slots: Option<PathBuf>,
    /// What the daemon starts itself (`own.rs`): records in `jobs/<connection>`, output in
    /// `logs`, as in an account's folder.
    own: Option<PathBuf>,
    /// Held while one of those starts, so that each gets a name of its own.
    starting: Mutex<()>,
    /// Process ids are taken again after this computer restarts, so shells that ended before
    /// the daemon started are not matched by their group alone.
    started_ms: u64,
    live: Mutex<Live>,
    /// Set once the connections of the run before were ended.
    recovered: OnceCell<()>,
}

/// One connection's folder on disk.
struct Folder {
    /// `None` for the daemon's own.
    instance: Option<InstanceId>,
    connection: String,
    path: PathBuf,
}

impl HostJobs {
    pub(crate) fn new(instances: Option<PathBuf>, build_slots: Option<PathBuf>) -> Arc<Self> {
        let own = instances
            .as_deref()
            .and_then(Path::parent)
            .map(|data| data.join("crew-jobs"));
        Arc::new(Self {
            instances,
            build_slots,
            own,
            starting: Mutex::default(),
            started_ms: now_ms(),
            live: Mutex::default(),
            recovered: OnceCell::new(),
        })
    }

    /// Every command still recorded, newest first; ended ones stay listed for a week.
    pub(crate) async fn list(self: &Arc<Self>) -> Vec<HostJob> {
        self.recover().await;
        self.blocking(|jobs| jobs.scan().into_iter().map(|(job, _)| job).collect())
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn job(self: &Arc<Self>, key: &HostJobKey) -> Option<HostJob> {
        self.recover().await;
        let key = key.clone();
        self.blocking(move |jobs| {
            let folder = jobs.folder_of(&key.connection)?;
            let record = read_json(&record_path(&folder.path, &key.name))?;
            Some(jobs.describe_in(&folder, &key.name, &record))
        })
        .await?
    }

    /// The owner's command its sessions call `id` (or the daemon's id of one), newest first.
    pub(crate) async fn find(self: &Arc<Self>, owner: &JobOwner, id: &str) -> Option<HostJob> {
        self.list().await.into_iter().find(|job| {
            job.owner.as_ref() == Some(owner) && (job.id == id || job.key.to_string() == id)
        })
    }

    /// The command of `owner` that `process` is part of: its shell, or what that started.
    pub(crate) async fn job_of_process(
        self: &Arc<Self>,
        owner: &JobOwner,
        process: &ProcessIdentity,
    ) -> Option<HostJob> {
        self.recover().await;
        let (owner, process) = (owner.clone(), process.clone());
        self.blocking(move |jobs| jobs.holding(&owner, &process))
            .await?
    }

    fn holding(&self, owner: &JobOwner, process: &ProcessIdentity) -> Option<HostJob> {
        for folder in self.folders() {
            let (is_open, found) = self.surroundings(&folder);
            if found.as_ref() != Some(owner) {
                continue;
            }
            for (name, record) in records(&folder.path) {
                let alive = Alive::of_record(&record, folder.instance.is_none(), self.started_ms);
                if alive.holds(process) {
                    let around = self.around(&folder, is_open, Some(owner));
                    return Some(describe(&around, &name, &record));
                }
            }
        }
        None
    }

    /// Crew jobs that ended and were not passed on yet; confirm each with
    /// [`HostJobs::mark_reported`]. Kept on disk, so nothing is missed across restarts.
    pub(crate) async fn unreported_ends(self: &Arc<Self>) -> Vec<HostJob> {
        self.recover().await;
        self.blocking(|jobs| {
            jobs.scan()
                .into_iter()
                .filter(|(job, is_reported)| {
                    !is_reported
                        && job.owner.is_some()
                        && job.kind != HostJobKind::Run
                        && job.state != HostJobState::Running
                })
                .map(|(job, _)| job)
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    pub(crate) async fn mark_reported(self: &Arc<Self>, key: &HostJobKey) {
        let key = key.clone();
        self.blocking(move |jobs| {
            if let Some(folder) = jobs.folder_of(&key.connection)
                && let Err(error) = set_marker(&folder.path, &key.name, Marker::Reported)
            {
                tracing::warn!(%error, "could not note a reported host job");
            }
        })
        .await;
    }

    /// Stops a command and everything it started, each process verified first.
    pub(crate) async fn stop(self: &Arc<Self>, key: &HostJobKey) -> Result<HostJob, StopJobError> {
        let key = key.clone();
        self.blocking(move |jobs| jobs.stop_now(&key))
            .await
            .unwrap_or(Err(StopJobError::NotFound))
    }

    /// Who holds and who waits for the build slots.
    pub(crate) async fn build_queue(self: &Arc<Self>) -> BuildQueue {
        self.blocking(Self::queue_now).await.unwrap_or_default()
    }

    fn stop_now(&self, key: &HostJobKey) -> Result<HostJob, StopJobError> {
        let folder = self
            .folder_of(&key.connection)
            .ok_or(StopJobError::NotFound)?;
        let path = record_path(&folder.path, &key.name);
        let record: Record = read_json(&path).ok_or(StopJobError::NotFound)?;
        let job = self.describe_in(&folder, &key.name, &record);
        if job.state != HostJobState::Running && !job.is_lingering {
            return Err(StopJobError::NotRunning);
        }
        // Not once the command ended: one that an earlier stop did end would then read as having
        // ended before it was stopped, by itself. What a `run` left running is all there is of it.
        if job.ended_at.is_none() || job.kind == HostJobKind::Run {
            set_marker(&folder.path, &key.name, Marker::Stopped)?;
        }
        if job.state == HostJobState::Running && folder.instance.is_some() {
            note_told_to_stop(&folder.path, &record);
        }
        let alive = Alive::of_record(&record, folder.instance.is_none(), self.started_ms);
        if !alive.is_empty() && !alive.end(STOP_GRACE) {
            return Err(StopJobError::StillRunning);
        }
        let deadline = Instant::now() + SETTLE;
        loop {
            let latest = read_json(&path).unwrap_or_else(|| record.clone());
            let job = self.describe_in(&folder, &key.name, &latest);
            if job.state != HostJobState::Running || Instant::now() >= deadline {
                return Ok(job);
            }
            std::thread::sleep(POLL);
        }
    }

    /// Every recorded command with whether its end was passed on, newest first. Forgets old
    /// records of ended connections on the way.
    fn scan(&self) -> Vec<(HostJob, bool)> {
        let now = Timestamp::now();
        let mut found = Vec::new();
        for folder in self.folders() {
            let (is_open, owner) = self.surroundings(&folder);
            let mut is_empty = true;
            for (name, record) in records(&folder.path) {
                let job = describe(
                    &self.around(&folder, is_open, owner.as_ref()),
                    &name,
                    &record,
                );
                if !is_open && is_expired(&job, now) {
                    self.forget_record(&folder, &name, &record);
                    continue;
                }
                is_empty = false;
                // A `run` call is a job only for what it left running.
                if job.kind == HostJobKind::Run && !job.is_lingering {
                    continue;
                }
                let is_reported = has_marker(&folder.path, &name, Marker::Reported);
                found.push((job, is_reported));
            }
            if is_empty && !is_open {
                self.forget_if_empty(&folder.connection, &folder.path);
            }
        }
        found.sort_by(|(first, _), (second, _)| {
            second
                .started_at
                .cmp(&first.started_at)
                .then_with(|| second.key.connection.cmp(&first.key.connection))
        });
        found
    }

    fn describe_in(&self, folder: &Folder, name: &str, record: &Record) -> HostJob {
        let (is_open, owner) = self.surroundings(folder);
        describe(&self.around(folder, is_open, owner.as_ref()), name, record)
    }

    fn around<'a>(
        &self,
        folder: &'a Folder,
        is_open: bool,
        owner: Option<&'a JobOwner>,
    ) -> Around<'a> {
        Around {
            instance: folder.instance,
            connection: &folder.connection,
            folder: &folder.path,
            is_open,
            owner,
            daemon_started_ms: self.started_ms,
        }
    }

    /// Whether the connection is live, and whose it is.
    fn surroundings(&self, folder: &Folder) -> (bool, Option<JobOwner>) {
        let live = self.lock();
        if let Some(open) = live.open.get(&folder.connection) {
            return (true, open.owner.clone());
        }
        let note: ConnectionNote =
            read_json(&folder.path.join(CONNECTION_FILE)).unwrap_or_default();
        if note.owner.is_some() {
            return (false, note.owner);
        }
        let owner = folder
            .instance
            .and_then(|instance| caller_key(instance, note.caller_pid, note.session.as_deref()))
            .and_then(|key| live.callers.get(&key).cloned());
        if let Some(owner) = &owner {
            persist_owner(&folder.path, owner);
        }
        (false, owner)
    }

    fn jobs_folder(&self, instance: InstanceId) -> Option<PathBuf> {
        Some(jobs_in(
            &self.instances.as_ref()?.join(instance.to_string()),
        ))
    }

    /// Every connection's folder, newest first (their ids sort by time).
    fn folders(&self) -> Vec<Folder> {
        let Some(instances) = &self.instances else {
            return Vec::new();
        };
        let mut folders: Vec<Folder> = subfolders(instances)
            .into_iter()
            .filter_map(|(name, path)| Some((name.parse::<InstanceId>().ok()?, path)))
            .flat_map(|(instance, path)| {
                subfolders(&jobs_in(&path))
                    .into_iter()
                    .filter(|(name, _)| is_connection_id(name))
                    .map(move |(connection, path)| Folder {
                        instance: Some(instance),
                        connection,
                        path,
                    })
            })
            .collect();
        if let Some(own) = &self.own {
            folders.extend(self::own::folders(own));
        }
        folders.sort_by(|first, second| second.connection.cmp(&first.connection));
        folders.truncate(MAX_CONNECTIONS);
        folders
    }

    fn folder_of(&self, connection: &str) -> Option<Folder> {
        self.folders()
            .into_iter()
            .find(|folder| folder.connection == connection)
    }

    fn queue_now(&self) -> BuildQueue {
        let Some(folder) = &self.build_slots else {
            return BuildQueue::default();
        };
        let (running, queued) = queue::read(folder).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read the build queue");
            Default::default()
        });
        let entry = |note: queue::Note| {
            let (instance, owner) = note.connection.and_then(|id| self.behind(&id)).unzip();
            BuildEntry {
                account: shown(&note.account),
                instance,
                owner: owner.flatten(),
                command: shown(&note.command),
                since: (note.since > 0).then(|| timestamp(note.since)),
            }
        };
        BuildQueue {
            running: running.into_iter().map(entry).collect(),
            queued: queued.into_iter().map(entry).collect(),
        }
    }

    /// The account and the conversation of a connection. One that ended is looked up on disk: a
    /// detached build goes on without its connection.
    fn behind(&self, connection: &str) -> Option<(InstanceId, Option<JobOwner>)> {
        if let Some(open) = self.lock().open.get(connection) {
            return Some((open.instance, open.owner.clone()));
        }
        let folder = self.folder_of(connection)?;
        let (_, owner) = self.surroundings(&folder);
        Some((folder.instance?, owner))
    }

    async fn blocking<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> T + Send + 'static,
    ) -> Option<T> {
        let jobs = Arc::clone(self);
        tokio::task::spawn_blocking(move || work(&jobs)).await.ok()
    }

    fn lock(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn jobs_in(instance: &Path) -> PathBuf {
    instance.join("hostctl").join("jobs")
}

/// The folders directly inside `folder`, not following links.
fn subfolders(folder: &Path) -> Vec<(String, PathBuf)> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect()
}

fn shown(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .take(MAX_NOTE_CHARS)
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
