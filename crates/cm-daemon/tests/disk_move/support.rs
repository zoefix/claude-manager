//! A daemon with "Work", whose Linux disk moves between the data folder and two other disks.

use std::ops::{Deref, DerefMut};
use std::time::{Duration, Instant};

use cm_client::{Client, EventStream};
use cm_daemon::Endpoints;
use cm_daemon::testing::{MoveGate, MovePoint, copy_in_full, stop_moves_at};
use cm_instance::testing::SocksReply;
use cm_model::InstanceId;
use cm_proto::{
    ApiError, DeleteInstance, DiskMoveOutcome, DiskTarget, ErrorCode, Event, InstanceState,
    InstanceStatus, InstanceTarget, MoveDisk, method,
};

use super::files::Contents;
pub use super::places::{DATA, Disk, FIRST, PLACES, Place, Places, SECOND};
use crate::common::disks::{start_account, stop_account};
use crate::common::real::{RealDaemon, exit_ip_service};

/// Nothing here is measured, and builds beside the tests make everything slow.
const LIMIT: Duration = Duration::from_secs(60);

fn endpoints() -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    }
}

pub struct World {
    pub daemon: RealDaemon,
    pub client: Client,
    events: EventStream,
    /// An account that never started.
    pub other: InstanceId,
    places: Places,
}

impl Deref for World {
    type Target = Places;

    fn deref(&self) -> &Places {
        &self.places
    }
}

impl DerefMut for World {
    fn deref_mut(&mut self) -> &mut Places {
        &mut self.places
    }
}

impl World {
    /// "Work" has its disk in `place`, was used and is stopped. Every byte is written when it
    /// moves, as between two disks.
    pub async fn new(place: Place) -> Self {
        let world = Self::on_one_disk(place).await;
        copy_in_full(world.paths.data_dir());
        world
    }

    /// The places are on one disk, where a copy shares its room with the original if the file
    /// system can do that.
    pub async fn on_one_disk(place: Place) -> Self {
        let mut world = Self::unused(place).await;
        start_account(&world.client, "Work").await.unwrap();
        stop_account(&world.client, "Work").await;
        world.linux_writes(1);
        world
    }

    /// "Work" never started, so it has no Linux yet.
    pub async fn unused(place: Place) -> Self {
        let disks = [Disk::new(), Disk::new()];
        let location = match place {
            Place::Data => None,
            Place::Disk(index) => Some(disks[index].location.clone()),
        };
        let (daemon, accounts) =
            RealDaemon::start_with_disks_in(location, &["Work", "Other"], endpoints()).await;
        let (client, ids) = daemon.made_ready(accounts).await;
        let events = client.subscribe(None).await.unwrap();
        let places = Places {
            paths: daemon.daemon.paths.clone(),
            id: ids[0],
            disks,
            kept: Contents::new(),
            earlier: Vec::new(),
        };
        Self {
            daemon,
            client,
            events,
            other: ids[1],
            places,
        }
    }

    /// The daemon ends as when the computer shuts down: a move is left as it stands. Then the
    /// next one starts.
    pub async fn restarted(self) -> Self {
        self.restarted_after(Places::check_all).await
    }

    /// The same, with `change` made while no daemon runs.
    pub async fn restarted_after(self, change: impl FnOnce(&Places)) -> Self {
        let Self {
            daemon,
            client,
            events,
            other,
            places,
        } = self;
        drop((client, events));
        let daemon = daemon.restart_after(endpoints(), |_| change(&places)).await;
        let client = daemon.client().await;
        let events = client.subscribe(None).await.unwrap();
        Self {
            daemon,
            client,
            events,
            other,
            places,
        }
    }

    /// Waits until nothing is left of any move but the disk the account uses.
    pub async fn settles(&self) {
        let limit = Instant::now() + LIMIT;
        loop {
            let left = self.left();
            if left.is_empty() {
                break;
            }
            assert!(Instant::now() < limit, "still there: {left:#?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.check();
    }

    pub async fn status(&self) -> InstanceStatus {
        let shown = self.client.call::<method::InstanceGet>(self.account());
        shown.await.unwrap().status
    }

    /// The account's status once it is `as_wanted`.
    pub async fn becomes(&self, as_wanted: impl Fn(&InstanceStatus) -> bool) -> InstanceStatus {
        let limit = Instant::now() + LIMIT;
        loop {
            let status = self.status().await;
            if as_wanted(&status) {
                return status;
            }
            assert!(Instant::now() < limit, "{status:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Waits until the daemon has seen that the account's disk is there again: a look that began
    /// before could still say that it is away.
    pub async fn sees_its_disk(&self) {
        self.becomes(|status| status.disk_missing.is_none()).await;
    }

    /// The next event that `pick` takes something from.
    pub async fn event<T>(&mut self, pick: impl Fn(Event) -> Option<T>) -> T {
        let picked = async {
            loop {
                let event = self.events.next_event().await;
                if let Some(picked) = pick(event.expect("the event stream stays open")) {
                    return picked;
                }
            }
        };
        let picked = tokio::time::timeout(LIMIT, picked).await;
        picked.expect("the event comes")
    }

    /// The account starts from the disk the database names, with everything on it.
    pub async fn starts(&self) {
        let status = start_account(&self.client, "Work").await.unwrap();
        assert_eq!(status.state, InstanceState::Running);
        let used = self.daemon.last_vm().state_dir.canonicalize().unwrap();
        let named = self.folder(self.in_use()).canonicalize().unwrap();
        assert_eq!(used, named);
        stop_account(&self.client, "Work").await;
        self.check();
    }

    fn account(&self) -> InstanceTarget {
        InstanceTarget {
            instance: self.id.to_string(),
        }
    }

    /// Asks for a move, which goes on by itself.
    pub async fn ask(&self, to: Place) -> Result<(), ApiError> {
        self.ask_for(self.id, to).await
    }

    pub async fn ask_for(&self, account: InstanceId, to: Place) -> Result<(), ApiError> {
        let to = match to {
            Place::Data => DiskTarget::Default,
            Place::Disk(index) => DiskTarget::Folder {
                path: self.disks[index].mounted.to_str().unwrap().to_owned(),
            },
        };
        let instance = account.to_string();
        self.client
            .call::<method::InstanceMoveDisk>(MoveDisk { instance, to })
            .await
    }

    /// How the move under way ends.
    pub async fn outcome(&mut self) -> DiskMoveOutcome {
        self.outcome_of(self.id).await
    }

    pub async fn outcome_of(&mut self, account: InstanceId) -> DiskMoveOutcome {
        self.event(|event| match event {
            Event::DiskMoveEnded(ended) if ended.instance == account => Some(ended.outcome),
            _ => None,
        })
        .await
    }

    /// Moves the account's disk, and answers how that ended.
    pub async fn moves(&mut self, to: Place) -> DiskMoveOutcome {
        self.ask(to).await.unwrap();
        self.outcome().await
    }

    /// Asks for a move and waits until it stands still at `point`.
    pub async fn stopped_at(&self, to: Place, point: MovePoint) -> MoveGate {
        let gate = stop_moves_at(self.paths.data_dir(), point);
        self.ask(to).await.unwrap();
        reached(&gate).await;
        gate
    }

    pub async fn cancel(&self) {
        let cancelled = self
            .client
            .call::<method::InstanceMoveDiskCancel>(self.account());
        cancelled.await.unwrap();
    }

    pub async fn back(&self) -> Result<(), ApiError> {
        self.client
            .call::<method::InstanceMoveDiskBack>(self.account())
            .await
    }

    pub async fn remove_old(&self) -> Result<(), ApiError> {
        self.client
            .call::<method::InstanceMoveDiskRemoveOld>(self.account())
            .await
    }

    pub async fn keep_old(&self) -> Result<(), ApiError> {
        self.client
            .call::<method::InstanceMoveDiskKeepOld>(self.account())
            .await
    }

    /// Deletes the account.
    pub async fn delete(&self) -> Result<(), ApiError> {
        let shown = self.client.call::<method::InstanceGet>(self.account());
        let confirm = shown.await?.instance.command();
        self.client
            .call::<method::InstanceDelete>(DeleteInstance {
                id: self.id,
                confirm,
                delete_proxy: false,
            })
            .await
    }

    /// Whether the proxy lets the account start. A broken one connects to nothing at all.
    pub fn proxy_works(&self, works: bool) {
        let reply = if works {
            SocksReply::Echo
        } else {
            SocksReply::Refuse(0x07)
        };
        self.daemon.socks.reply("8.8.8.8", 53, reply);
    }

    /// Moves the account's disk while its proxy keeps it from starting once: the original stays.
    pub async fn moves_unchecked(&mut self, to: Place) {
        self.proxy_works(false);
        let outcome = self.moves(to).await;
        assert!(
            matches!(outcome, DiskMoveOutcome::NotChecked { .. }),
            "{outcome:?}"
        );
        self.proxy_works(true);
        assert_eq!(self.in_use(), to);
    }
}

pub async fn until(condition: impl Fn() -> bool) {
    let limit = Instant::now() + LIMIT;
    while !condition() {
        assert!(Instant::now() < limit, "it does not come to that");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn reached(gate: &MoveGate) {
    let reached = tokio::time::timeout(LIMIT, gate.reached()).await;
    reached.expect("the move gets there");
}

#[track_caller]
pub fn assert_moved(outcome: &DiskMoveOutcome) {
    assert!(
        matches!(outcome, DiskMoveOutcome::Moved { .. }),
        "{outcome:?}"
    );
}

/// The move failed for `reason`, and says which account and place it was about.
#[track_caller]
pub fn assert_failed<'a>(outcome: &'a DiskMoveOutcome, reason: &str) -> &'a ApiError {
    let DiskMoveOutcome::Failed { error } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(error.code, ErrorCode::DiskMoveFailed, "{error:?}");
    assert_eq!(error.param("reason"), Some(reason), "{error:?}");
    assert_eq!(error.param("account"), Some("Work"));
    assert!(error.param("path").is_some(), "{error:?}");
    error
}
