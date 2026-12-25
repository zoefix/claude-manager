//! Moving an account's Linux disk to another place and back (`docs/vm.md`,〈搬到另一個位置〉).
//!
//! The disk the database names is complete at every moment, and the original goes only once
//! Linux started from the copy. Each step is saved before it is taken (`disk_moves`), and every
//! folder a move makes or leaves behind says which move that was. So whatever cuts a move
//! short, the next daemon undoes or finishes it ([`recover`]), and what it cannot tell for its
//! own stays.

mod back;
mod files;
mod gate;
mod late;
mod leftovers;
mod marker;
mod mover;
mod place;
mod progress;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_instance::{InstanceError, KeptStopped};
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_proto::{
    ApiError, DiskMoveEnded, DiskMoveOutcome, DiskTarget, ErrorCode, Event, InstanceState,
    InstanceTarget, MoveDisk, Notice, NoticeCode,
};
use cm_store::{DiskMoveRecord, DiskMoveStep};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

#[cfg(all(feature = "fake", unix))]
pub use gate::{
    FlushFault, Impatience, MoveGate, MovePoint, copy_in_full, fail_flushes_of, give_up_soon,
    stop_moves_at,
};
pub(crate) use leftovers::{is_original, is_unused_copy, look_again, recover};
pub(crate) use marker::{is_copy_of, is_in_use, is_made_by, is_marker, is_unused};

use self::late::Outlasting;
use self::mover::Move;
use self::place::Place;
use crate::daemon::Daemon;
use crate::disk_locations::DiskLocations;
use crate::errors::{Chain, api};
use crate::instance::InstanceHandle;
use crate::runtime::Account;
use crate::runtime::real::mapping;
use crate::store_handle::StoreHandle;
use crate::{disk_locations, resolve, views};

/// How long the daemon waits for its moves to come to a halt when it ends.
const HALT_LIMIT: Duration = Duration::from_secs(20);
/// How long a disk may take to wake up.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);

/// The moves of this daemon, one at a time.
#[derive(Debug, Default)]
pub(crate) struct DiskMoves {
    /// Held by the move under way; the others wait in line.
    turn: tokio::sync::Mutex<()>,
    /// To call off the moves that have begun.
    cancels: Mutex<HashMap<InstanceId, CancellationToken>>,
    outlasting: Outlasting,
    tasks: TaskTracker,
    /// Moves an earlier daemon did not finish, and where they went.
    unfinished: Mutex<Vec<(InstanceId, String)>>,
    /// Cancelled once a client was told of those.
    told: CancellationToken,
}

impl DiskMoves {
    fn cancels(&self) -> MutexGuard<'_, HashMap<InstanceId, CancellationToken>> {
        self.cancels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// File work of the account that was given up on and still goes on: it may yet change the
    /// folders of its last move, so nobody else touches them before this is cancelled. Only sure
    /// for who holds the account's update lock.
    fn late_work(&self, id: InstanceId) -> Option<CancellationToken> {
        self.outlasting.of(id)
    }

    fn unfinished(&self) -> MutexGuard<'_, Vec<(InstanceId, String)>> {
        self.unfinished
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `task` until it ends; [`Self::halt`] waits for it.
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.tasks.spawn(task);
    }

    /// What to tell the first client about moves an earlier daemon did not finish.
    pub(crate) fn take_notices(&self) -> Vec<Notice> {
        self.told.cancel();
        std::mem::take(&mut *self.unfinished())
            .into_iter()
            .map(|(instance, path)| {
                let mut notice = Notice::new(NoticeCode::DiskMoveUnfinished, Some(instance));
                notice.params.insert("path".to_owned(), path);
                notice
            })
            .collect()
    }

    /// Waits, once the daemon ends, until no move touches a file or the database any more.
    pub(crate) async fn halt(&self) {
        self.tasks.close();
        if tokio::time::timeout(HALT_LIMIT, self.tasks.wait())
            .await
            .is_err()
        {
            tracing::warn!("a disk move did not come to a halt in time");
        }
    }
}

/// `instance.moveDisk`: answers once the move waits its turn; the account's state and events
/// tell how it goes.
pub(crate) async fn start(daemon: &Arc<Daemon>, params: MoveDisk) -> Result<(), ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let status = handle.status();
    match status.state {
        InstanceState::Moving { .. } => return Err(in_progress(instance.name.as_str())),
        InstanceState::Stopped | InstanceState::Failed { .. } if status.sessions == 0 => {}
        _ => return Err(stop_first()),
    }
    let bytes = room_for(daemon, &instance, &params.to).await?;
    let to = disk_locations::choose(daemon, params.to, bytes).await?;
    queue(daemon, instance.id, to).await
}

/// The same for the daemon itself, such as after an import: whatever keeps the move from
/// beginning is told as its end. Not while holding the account's update lock or
/// `pause_lifecycle`.
pub(crate) async fn begin(daemon: &Arc<Daemon>, id: InstanceId, to: Option<DiskLocationId>) {
    let Err(error) = queue(daemon, id, to).await else {
        return;
    };
    tracing::warn!(instance = %id, code = %error.code, "an account's disk could not start moving");
    let Ok(instance) = read_instance(&daemon.store, id).await else {
        return;
    };
    let shown = |place| Place::of(daemon, &instance, place).shown();
    daemon
        .events
        .publish(Event::DiskMoveEnded(Box::new(DiskMoveEnded {
            instance: id,
            from: shown(instance.disk_location),
            to: shown(to),
            outcome: DiskMoveOutcome::Failed { error },
        })));
}

/// Once this answers, the account counts as moving.
async fn queue(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    to: Option<DiskLocationId>,
) -> Result<(), ApiError> {
    let daemon = Arc::clone(daemon);
    // A task of its own: a client that hangs up must not leave the account half marked.
    tokio::spawn(async move {
        let planned = Move::plan(&daemon, id, to).await?;
        daemon.disk_moves.spawn(planned.run());
        Ok(())
    })
    .await
    .map_err(api)?
}

/// Calls the move off. Once the copy is about to become the account's disk it goes on; so does
/// an account that is not moving.
pub(crate) async fn cancel(daemon: &Arc<Daemon>, params: InstanceTarget) -> Result<(), ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    if let Some(cancel) = daemon.disk_moves.cancels().get(&instance.id) {
        cancel.cancel();
    }
    Ok(())
}

/// Goes back to the original while Linux has not started from the copy.
pub(crate) async fn back(daemon: &Arc<Daemon>, params: InstanceTarget) -> Result<(), ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move { back::go_back(&daemon, instance.id, &handle).await })
        .await
        .map_err(api)?
}

/// Deletes the original without waiting for the account to start from the copy.
pub(crate) async fn remove_old(
    daemon: &Arc<Daemon>,
    params: InstanceTarget,
) -> Result<(), ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move { back::remove_now(&daemon, instance.id, &handle).await })
        .await
        .map_err(api)?
}

/// Forgets an original that another computer used since, and leaves its files alone.
pub(crate) async fn keep_old(daemon: &Arc<Daemon>, params: InstanceTarget) -> Result<(), ApiError> {
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move { back::keep_theirs(&daemon, instance.id, &handle).await })
        .await
        .map_err(api)?
}

/// What [`in_progress`] says, and Linux itself of a start meanwhile. A task that stopped for it is
/// known by these words, here and on phones: they never change.
pub(crate) const IN_PROGRESS: &str = KeptStopped::REASON;

/// What needs the disk of `account` to stay where it is cannot go on now.
pub(crate) fn in_progress(account: &str) -> ApiError {
    ApiError::new(ErrorCode::DiskMoveInProgress, IN_PROGRESS).with_param("account", account)
}

fn stop_first() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "stop the account before moving its Linux disk",
    )
}

/// Has nothing start or make the account's Linux from either disk while the answer is kept, not
/// even an app that was opening already. `None` for an account without a real Linux.
async fn keep_stopped(handle: &InstanceHandle) -> Result<Option<KeptStopped>, ApiError> {
    let Some(account) = handle.account() else {
        return Ok(None);
    };
    match account.keep_stopped().await {
        Err(error) if error.code == ErrorCode::Busy => Err(stop_first()),
        kept => kept,
    }
}

/// Linux is about to start from the account's disk. On another disk the folder may be one that a
/// move of another computer made or left behind, and says from now on that it is in use
/// ([`marker::note_start`]). Linux starts all the same when that cannot be written.
pub(crate) async fn note_starting(
    store: &StoreHandle,
    locations: &DiskLocations,
    id: InstanceId,
) -> Result<(), ApiError> {
    let instance = read_instance(store, id).await?;
    let dir = locations.dir(&instance);
    // The data folder is this computer's alone.
    let Some(location) = dir.location().cloned() else {
        return Ok(());
    };
    let own = record_of(store, id).await?.map(|record| record.move_id);
    let noted = in_time(move || {
        location.check().map_err(io::Error::other)?;
        marker::note_start(&dir.vm(), id, own)
    });
    if let Err(error) = noted.await {
        tracing::warn!(instance = %id, error = %Chain(&error), "an account's disk does not say that it is in use");
    }
    Ok(())
}

/// Linux came up from the account's disk. What a move left where the disk was is out of date
/// from then on: nothing goes back to it any more, so this is saved before anyone uses Linux.
pub(crate) async fn note_started(store: &StoreHandle, id: InstanceId) -> Result<(), ApiError> {
    let Some(record) = record_of(store, id).await? else {
        return Ok(());
    };
    let (step, error) = match record.step {
        DiskMoveStep::RemovingOld => return Ok(()),
        DiskMoveStep::Confirming => (DiskMoveStep::RemovingOld, None),
        // Something was written to the database after the switch failed.
        _ if record.error.is_some() => return Ok(()),
        // A switch that was reported as failed may be in the database's log all the same, and
        // give the account the copy after a restart. Once this is written, it cannot.
        step => (step, Some(leftovers::INTERRUPTED)),
    };
    let (move_id, total_bytes) = (record.move_id, record.total_bytes);
    let noted = store
        .call(move |store| store.save_disk_move(id, move_id, step, total_bytes, error))
        .await;
    if noted.is_err() && matches!(record_of_move(store, id, move_id).await, Ok(None)) {
        // The move is over by now, which was written too.
        return Ok(());
    }
    noted
}

async fn record_of(
    store: &StoreHandle,
    id: InstanceId,
) -> Result<Option<DiskMoveRecord>, ApiError> {
    let moves = store.call(|store| store.disk_moves()).await?;
    Ok(moves.into_iter().find(|record| record.instance == id))
}

/// The record of this very move, as long as it is not over.
async fn record_of_move(
    store: &StoreHandle,
    id: InstanceId,
    move_id: Uuid,
) -> Result<Option<DiskMoveRecord>, ApiError> {
    let record = record_of(store, id).await?;
    Ok(record.filter(|record| record.move_id == move_id))
}

async fn read_instance(store: &StoreHandle, id: InstanceId) -> Result<Instance, ApiError> {
    store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))
}

/// How much room the account's disk needs in the place it goes to.
async fn room_for(daemon: &Daemon, instance: &Instance, to: &DiskTarget) -> Result<u64, ApiError> {
    // A disk that is away shows with the account too, as when it starts.
    daemon.disk_locations.find(instance).await?;
    let here = Place::of(daemon, instance, instance.disk_location);
    let there = match to {
        DiskTarget::Default => Some(daemon.paths.data_dir().to_owned()),
        DiskTarget::Location { id } => daemon
            .disk_locations
            .all()
            .into_iter()
            .find(|location| location.id == *id)
            .map(|location| PathBuf::from(location.path)),
        DiskTarget::Folder { path } => Some(PathBuf::from(path)),
    };
    let original = here.clone();
    let bytes = in_time(move || {
        if !original.is_created()? {
            return Ok(0);
        }
        original.holds_disk()?;
        Ok(files::total_allocated(&files::survey(&original.home())?))
    })
    .await
    .map_err(|error| away(instance, &here, error))?;
    let Some(there) = there else {
        return Ok(bytes);
    };
    let data = daemon.paths.data_dir().to_owned();
    let shares = in_time(move || Ok(gate::clones_for_free(&data, &here.home(), &there)));
    // What is wrong with the place is found when it is chosen.
    Ok(if shares.await.unwrap_or(false) {
        0
    } else {
        bytes
    })
}

/// The account's disk cannot be reached at `place`.
fn away(instance: &Instance, place: &Place, source: io::Error) -> ApiError {
    let missing = InstanceError::DiskLocationMissing {
        root: PathBuf::from(place.shown()),
        source,
    };
    mapping::instance_error(missing, &instance.command())
}

/// The database says by now that the account's disk is at `place`, and that is where its Linux
/// starts from once `kept` is gone.
async fn follow_switch(daemon: &Arc<Daemon>, place: &Place, kept: Option<&KeptStopped>) {
    if let Some(kept) = kept {
        kept.set_disk_location(place.location());
    }
    follow_database(daemon, place.account()).await;
}

/// Everyone goes by where the database says the account's disk is by now.
async fn follow_database(daemon: &Arc<Daemon>, id: InstanceId) {
    let Ok(instance) = read_instance(&daemon.store, id).await else {
        return;
    };
    if let Some(handle) = daemon.instances.get(id) {
        // Its next start looks again; this one only makes what is shown until then right.
        if let Some(Account::Real(account)) = handle.account()
            && let Err(error) = account.find_disk().await
        {
            tracing::warn!(instance = %id, code = %error.code, "an account's disk is not where it moved to");
        }
        handle.config_changed(instance.clone(), false);
    }
    let view = views::instance_view(daemon, instance).await;
    daemon
        .events
        .publish(Event::InstanceChanged(Box::new(view)));
    tell_later(daemon);
}

/// Clients hear where every account's disk is, which takes a while to measure. An account that
/// still moves is left out, so this comes again once it does not.
fn tell_later(daemon: &Arc<Daemon>) {
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move {
        tokio::select! {
            () = owned.shutdown.cancelled() => {}
            () = disk_locations::tell(&owned) => {}
        }
    });
}

/// Whether `place` is there, as far as its disk answers. One that does not only keeps a thread
/// that looks.
async fn answers(place: &Place) -> bool {
    let place = place.clone();
    in_time(move || place.check()).await.is_ok()
}

/// [`blocking`], for no longer than a disk may take to wake up.
async fn in_time<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    within(ANSWER_LIMIT, work).await
}

/// [`blocking`], for no longer than `limit`.
async fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::time::timeout(limit, blocking(work))
        .await
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

/// Runs what waits for a disk on a thread of its own. A disk that never answers then does not
/// keep the daemon from ending, as one of the runtime's threads would.
async fn blocking<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, E>
where
    T: Send + 'static,
    E: From<io::Error> + Send + 'static,
{
    let (done, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("disk-move".to_owned())
        .spawn(move || {
            let _ = done.send(work());
        })?;
    result
        .await
        .unwrap_or_else(|_| Err(io::Error::other("the file work of a disk move broke off").into()))
}
