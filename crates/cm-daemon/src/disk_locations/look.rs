//! Looks at the folders on other disks. One may be on a disk that is asleep, broken or half
//! gone, where a read takes minutes or never ends. So each look has a thread of its own (the
//! daemon would wait for tokio's when it stops), there is one at a time for each location, and
//! who asks waits up to a limit and may stop waiting at any time.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use cm_instance::{DiskLocation, InstanceDir, InstanceError};
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_platform::{mounted_disk, read_disk_location};
use cm_proto::{ApiError, DiskMissing};
use jiff::Timestamp;
use tokio::sync::{oneshot, watch};

use super::away::{Away, reason};
use super::mounts::Mounts;
use super::{DiskLocations, Known};

/// How long a start waits: a hard disk that sleeps takes some seconds to spin up.
pub(super) const START_LIMIT: Duration = Duration::from_secs(30);

/// What `read` answers within `limit`; after that it goes on by itself and its answer is
/// dropped.
pub(super) async fn within<T, F>(limit: Duration, read: F) -> io::Result<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (answer, waiting) = oneshot::channel();
    spawn(move || {
        let _ = answer.send(read());
    })?;
    match tokio::time::timeout(limit, waiting).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) => Err(io::Error::other("the read ended without an answer")),
        Err(_) => Err(io::ErrorKind::TimedOut.into()),
    }
}

fn spawn(read: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name("disk-location".to_owned())
        .spawn(read)
        .map(drop)
}

/// What a look at a location found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Sight {
    /// Why nothing in it can be reached.
    place: Option<Away>,
    /// The accounts whose files are not in it.
    accounts: BTreeMap<InstanceId, Away>,
}

impl Sight {
    fn away(place: Away) -> Self {
        Self {
            place: Some(place),
            accounts: BTreeMap::new(),
        }
    }

    fn of(&self, account: InstanceId) -> Option<&Away> {
        self.place.as_ref().or_else(|| self.accounts.get(&account))
    }
}

/// Blocking: whether `location` is there and holds the files of `accounts`.
fn read(location: &DiskLocation, accounts: &[(InstanceId, InstanceDir)]) -> Sight {
    match read_disk_location(&location.root) {
        Ok(found) if found.id == location.id && found.profile == location.profile => {}
        Ok(_) => return Sight::away(Away::replaced()),
        Err(error) => return Sight::away(Away::at(&location.root, &error)),
    }
    let accounts = accounts
        .iter()
        .filter_map(|(account, dir)| {
            let away = match dir.check_location().err()? {
                InstanceError::DiskLocationMissing { source, .. }
                | InstanceError::Io { source, .. } => Away::at(&location.root, &source),
                other => Away::told_by(&io::Error::other(other)),
            };
            Some((*account, away))
        })
        .collect();
    Sight {
        place: None,
        accounts,
    }
}

/// The locations that can't be reached or lack an account's files, as last seen.
pub(super) type Missing = BTreeMap<DiskLocationId, Gaps>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Gaps {
    pub(super) place: Option<DiskMissing>,
    accounts: BTreeMap<InstanceId, DiskMissing>,
}

impl Gaps {
    /// `sight` at `root`, each gap since when it was first seen.
    fn new(sight: &Sight, root: &Path, before: Option<&Self>) -> Self {
        let now = Timestamp::now();
        let place_since = before
            .and_then(|before| before.place.as_ref())
            .map(|gap| gap.since);
        Self {
            place: sight
                .place
                .as_ref()
                .map(|away| away.missing(root, place_since.unwrap_or(now))),
            accounts: sight
                .accounts
                .iter()
                .map(|(account, away)| {
                    let since = before
                        .and_then(|before| before.accounts.get(account))
                        .map(|gap| gap.since)
                        .or(place_since);
                    (*account, away.missing(root, since.unwrap_or(now)))
                })
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.place.is_none() && self.accounts.is_empty()
    }
}

/// Whether the only change since `before` is that locations went away, which says nothing new of
/// those that are there.
pub(super) fn are_only_gone(before: &Missing, now: &Missing) -> bool {
    before != now
        && before.keys().chain(now.keys()).all(|id| {
            let gaps = now.get(id);
            gaps == before.get(id) || gaps.is_some_and(|gaps| gaps.place.is_some())
        })
}

type Read = dyn Fn(&DiskLocation, &[(InstanceId, InstanceDir)]) -> Sight + Send + Sync;

/// What a look is at: a location that was pointed at another path is looked at anew.
pub(super) type Key = (DiskLocationId, PathBuf);

/// Hears what a look finds.
type Answer = watch::Receiver<Option<Sight>>;

pub(super) struct Looks {
    known: Arc<Known>,
    missing: watch::Sender<Missing>,
    /// The looks that have not come back.
    pending: Mutex<HashMap<Key, Answer>>,
    read: Box<Read>,
    mounts: Mounts,
}

impl fmt::Debug for Looks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Looks")
            .field("missing", &*self.missing.borrow())
            .finish_non_exhaustive()
    }
}

impl Looks {
    pub(super) fn new(known: Arc<Known>) -> Self {
        Self::with_read(known, read)
    }

    pub(super) fn with_read(
        known: Arc<Known>,
        read: impl Fn(&DiskLocation, &[(InstanceId, InstanceDir)]) -> Sight + Send + Sync + 'static,
    ) -> Self {
        Self {
            known,
            missing: watch::Sender::new(Missing::new()),
            pending: Mutex::default(),
            read: Box::new(read),
            mounts: Mounts::new(mounted_disk),
        }
    }

    /// Looks at `location` and the files of its `accounts`, or waits with whoever asked before
    /// for the look under way. What it finds is noted even when nobody waits any longer; that it
    /// did not come back within `limit` is noted too.
    async fn look(
        self: &Arc<Self>,
        location: DiskLocation,
        accounts: Vec<(InstanceId, InstanceDir)>,
        limit: Duration,
    ) -> Sight {
        let key = (DiskLocationId::from(location.id), location.root.clone());
        let mut answer = match self.begin(&key, location, accounts) {
            Ok(answer) => answer,
            Err(error) => {
                tracing::warn!(%error, "could not look at the folder with accounts' disks");
                return self.unanswered(&key);
            }
        };
        let _ = tokio::time::timeout(limit, answer.wait_for(Option::is_some)).await;
        // Under the lock an answer comes before this or after it, and the last one stays.
        let _pending = self.pending();
        let sight = answer.borrow().clone();
        sight.unwrap_or_else(|| self.unanswered(&key))
    }

    fn unanswered(&self, (id, root): &Key) -> Sight {
        let sight = Sight::away(Away::unanswered());
        self.note(*id, root, &sight);
        sight
    }

    fn begin(
        self: &Arc<Self>,
        key: &Key,
        location: DiskLocation,
        accounts: Vec<(InstanceId, InstanceDir)>,
    ) -> io::Result<Answer> {
        let mut pending = self.pending();
        // One whose thread ended without an answer has no sender any more.
        if let Some(answer) = pending
            .get(key)
            .filter(|answer| answer.has_changed().is_ok())
        {
            return Ok(answer.clone());
        }
        let (tell, answer) = watch::channel(None);
        let (looks, looked_at) = (Arc::clone(self), key.clone());
        spawn(move || {
            looks.mounts.note(&looked_at);
            let sight = (looks.read)(&location, &accounts);
            let mut pending = looks.pending();
            looks.note(looked_at.0, &looked_at.1, &sight);
            pending.remove(&looked_at);
            let _ = tell.send(Some(sight));
        })?;
        pending.insert(key.clone(), answer.clone());
        Ok(answer)
    }

    fn pending(&self) -> MutexGuard<'_, HashMap<Key, Answer>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Remembers what a look at `root` found, unless the location is elsewhere by now.
    fn note(&self, id: DiskLocationId, root: &Path, sight: &Sight) {
        let is_current = self.known.read(|known| {
            known
                .iter()
                .any(|location| location.id == id && Path::new(&location.path) == root)
        });
        if !is_current {
            return;
        }
        self.missing.send_if_modified(|missing| {
            let before = missing.get(&id);
            let now = Gaps::new(sight, root, before);
            if before.map_or_else(|| now.is_empty(), |before| *before == now) {
                return false;
            }
            log(root, before, &now);
            if now.is_empty() {
                missing.remove(&id);
            } else {
                missing.insert(id, now);
            }
            true
        });
    }

    /// Drops what was seen of `id`, which is no longer known.
    fn forget(&self, id: DiskLocationId) {
        self.missing
            .send_if_modified(|missing| missing.remove(&id).is_some());
    }

    /// Hears of every change, and at once of what is away already.
    fn missing(&self) -> watch::Receiver<Missing> {
        let mut missing = self.missing.subscribe();
        if !missing.borrow().is_empty() {
            missing.mark_changed();
        }
        missing
    }
}

/// Says once that a location went away, why, and that it is back.
fn log(root: &Path, before: Option<&Gaps>, now: &Gaps) {
    let cause = |gaps: Option<&Gaps>| gaps.and_then(|gaps| Some(gaps.place.as_ref()?.cause));
    let folder = root.display();
    match (cause(before), cause(Some(now))) {
        (before, Some(cause)) if before != Some(cause) => {
            tracing::warn!(%folder, reason = reason(cause), "the folder with accounts' disks can't be reached");
        }
        (Some(_), None) => tracing::info!(%folder, "the folder with accounts' disks is back"),
        _ => {}
    }
    if !now.accounts.is_empty() {
        tracing::warn!(%folder, accounts = now.accounts.len(), "accounts' disks are not in their folder");
    }
}

impl DiskLocations {
    /// Fails unless the account's disk is where it should be: nothing may be downloaded or made
    /// in place of a disk that is only away.
    pub(crate) async fn find(&self, instance: &Instance) -> Result<(), ApiError> {
        let Some(location) = self.of(instance) else {
            return Ok(());
        };
        let root = location.root.clone();
        let accounts = self.accounts_at(DiskLocationId::from(location.id)).await?;
        let sight = self.look_with(location, &accounts, START_LIMIT).await;
        match sight.of(instance.id) {
            Some(away) => Err(away.error(&instance.command(), &root)),
            None => Ok(()),
        }
    }

    /// [`Self::find`] for who waits no longer than `limit`. A disk that has not answered by then
    /// counts as there, unless it did not answer an earlier look either.
    pub(super) async fn find_soon(
        &self,
        instance: &Instance,
        limit: Duration,
    ) -> Result<(), ApiError> {
        if let Ok(found) = tokio::time::timeout(limit, self.find(instance)).await {
            return found;
        }
        self.missing_of(instance).map_or(Ok(()), |missing| {
            let root = Path::new(&missing.path);
            Err(Away::seen(&missing).error(&instance.command(), root))
        })
    }

    /// Looks at the location `id` now, for no longer than `limit`.
    pub(super) async fn look(&self, id: DiskLocationId, limit: Duration) -> Result<(), ApiError> {
        let Some(record) = self.record(id) else {
            self.looks.forget(id);
            return Ok(());
        };
        let accounts = self.accounts_at(id).await?;
        let location = self.located(id, record.path.into());
        self.look_with(location, &accounts, limit).await;
        Ok(())
    }

    /// Looks at all of `ids` at the same time.
    pub(super) async fn look_at(&self, ids: Vec<DiskLocationId>, limit: Duration) {
        let looks = ids.into_iter().map(|id| self.look(id, limit));
        for looked in futures::future::join_all(looks).await {
            if let Err(error) = looked {
                tracing::warn!(code = %error.code, "could not read whose disks are elsewhere");
            }
        }
    }

    /// Looks for no longer than `limit` at what is away, and at what is on another disk than
    /// when it was last looked at. Everything else is left alone, so that its disk can sleep.
    pub(super) async fn look_again(&self, limit: Duration) {
        let away = self.missing_ids();
        let mut changed = self.changed().await;
        changed.retain(|id| !away.contains(id));
        // Its disk may be back already, and only slow to answer so soon.
        tokio::join!(
            self.look_at(away, limit),
            self.look_at(changed, START_LIMIT),
        );
    }

    /// The locations that are on another disk than when they were last looked at.
    async fn changed(&self) -> Vec<DiskLocationId> {
        let looks = Arc::clone(&self.looks);
        let known: Vec<Key> = self.known.read(|known| {
            known
                .iter()
                .map(|location| (location.id, PathBuf::from(&location.path)))
                .collect()
        });
        tokio::task::spawn_blocking(move || looks.mounts.changed(&known))
            .await
            .unwrap_or_default()
    }

    async fn look_with(
        &self,
        location: DiskLocation,
        accounts: &[Instance],
        limit: Duration,
    ) -> Sight {
        let accounts = accounts
            .iter()
            .map(|account| (account.id, self.dir_at(account.id, Some(location.clone()))))
            .collect();
        self.looks.look(location, accounts, limit).await
    }

    pub(super) async fn accounts_at(&self, id: DiskLocationId) -> Result<Vec<Instance>, ApiError> {
        let instances = self.store.call(|store| store.list_instances()).await?;
        Ok(instances
            .into_iter()
            .filter(|instance| instance.disk_location == Some(id))
            .collect())
    }

    /// Why the account's disk can't be reached, as last seen.
    pub(super) fn missing_of(&self, instance: &Instance) -> Option<DiskMissing> {
        let missing = self.looks.missing.borrow();
        let gaps = missing.get(&instance.disk_location?)?;
        gaps.place
            .clone()
            .or_else(|| gaps.accounts.get(&instance.id).cloned())
    }

    /// Why the location can't be reached, as last seen.
    pub(crate) fn missing_place(&self, id: DiskLocationId) -> Option<DiskMissing> {
        self.looks.missing.borrow().get(&id)?.place.clone()
    }

    pub(super) fn missing(&self) -> watch::Receiver<Missing> {
        self.looks.missing()
    }

    pub(super) fn ids(&self) -> Vec<DiskLocationId> {
        self.known
            .read(|known| known.iter().map(|location| location.id).collect())
    }

    /// The locations with something missing, as last seen.
    pub(super) fn missing_ids(&self) -> Vec<DiskLocationId> {
        self.looks.missing.borrow().keys().copied().collect()
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
