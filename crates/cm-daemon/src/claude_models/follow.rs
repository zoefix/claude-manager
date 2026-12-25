//! When an account's lists are read: once it started, when its Claude Code or a sign-in of it is
//! another, once a list is twelve hours old, and behind the back of whoever looks at an old one.
//! Claude Code updates itself while the account runs, which the account's status does not notice:
//! its conversations say so as they link. An account reads one at a time; a reading that fails
//! leaves the list as it was, and is tried again within minutes, or much later when Claude Code
//! did answer and has no list to give.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_instance::EnginePlace;
use cm_model::{InstanceId, Provider};
use cm_proto::{ClaudeEngineStanding, Event, InstanceState, InstanceStatus, SetupState};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::read::{self, Unread};
use super::{ClaudeLists, keep};
use crate::daemon::Daemon;

/// A list older than this is read again.
const OLD_AFTER: SignedDuration = SignedDuration::from_hours(12);
/// How often the lists' age is looked at while nobody else does.
const TICK: Duration = Duration::from_mins(10);
/// After a reading, how long the account's lists are left alone, whoever looks at an old one.
const NOT_AGAIN: Duration = Duration::from_mins(1);
/// As long when Claude Code answered that it has no list to give.
const AFTER_NONE: Duration = Duration::from_hours(1);
/// An account that just changed is let settle: its version and its sign-ins come one by one.
const SETTLE: Duration = Duration::from_secs(1);
/// The versions kept of those an account's conversations said.
const MAX_SAID: usize = 16;

/// What a list depends on. An account that changes any of it reads its lists again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sight {
    version: Option<String>,
    own: Option<String>,
    /// Whom the second place is signed in as, while conversations can work there.
    second: Option<Option<String>>,
}

impl Sight {
    /// `None` while Claude Code cannot be asked: Linux does not run, or is being set up.
    fn of(status: &InstanceStatus) -> Option<Self> {
        let version = status
            .claude_code
            .as_ref()
            .and_then(|claude_code| claude_code.version.clone());
        let is_set_up = version.is_some() || matches!(status.setup, Some(SetupState::Done));
        if status.state != InstanceState::Running || !is_set_up {
            return None;
        }
        let second = status
            .engines
            .as_deref()
            .filter(|engines| !engines.is_one_sign_in)
            .map(|engines| &engines.desktop)
            .filter(|desktop| desktop.state == ClaudeEngineStanding::Ready)
            .map(|desktop| desktop.email.clone());
        Some(Self {
            version,
            own: status.signed_in_as.clone(),
            second,
        })
    }

    fn places(&self) -> impl Iterator<Item = EnginePlace> {
        let second = self.second.is_some().then_some(EnginePlace::Second);
        std::iter::once(EnginePlace::Own).chain(second)
    }
}

/// The last time an account's lists were read, or tried to be.
#[derive(Debug)]
struct Tried {
    /// The account as it stood.
    sight: Sight,
    at: Instant,
    /// Wherever it was asked and gave no list, Claude Code answered: this version has none.
    has_none: bool,
}

#[derive(Debug, Default)]
struct Reader {
    /// The account as its status has it; `None` while it cannot be asked.
    status: Option<Sight>,
    /// The versions its conversations said since that status named its own, the last first.
    said: Vec<String>,
    tried: Option<Tried>,
    /// Held while a reading runs.
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl Reader {
    /// The account as it stands, its version the last one heard of.
    fn now(&self) -> Option<Sight> {
        let status = self.status.clone()?;
        let said = self.said.first().cloned();
        Some(Sight {
            version: said.or(status.version),
            ..status
        })
    }

    fn rested(&self) -> bool {
        self.tried.as_ref().is_none_or(|tried| {
            let rest = if tried.has_none {
                AFTER_NONE
            } else {
                NOT_AGAIN
            };
            tried.at.elapsed() >= rest
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Readers(Mutex<HashMap<InstanceId, Reader>>);

impl Readers {
    fn all(&self) -> MutexGuard<'_, HashMap<InstanceId, Reader>> {
        // Plain values; whole after any panic.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The account's status has it as `status` now: whether that is worth a reading.
    fn saw(&self, instance: InstanceId, status: Option<Sight>) -> bool {
        let mut all = self.all();
        let reader = all.entry(instance).or_default();
        let before = reader.now();
        let version = |sight: &Option<Sight>| sight.as_ref().map(|sight| sight.version.clone());
        if version(&status) != version(&reader.status) {
            reader.said.clear();
        }
        if status.is_none() {
            // Its next start reads again.
            reader.tried = None;
        }
        reader.status = status;
        let now = reader.now();
        now.is_some() && now != before
    }

    /// A conversation of the account runs Claude Code `version`: whether that is worth a reading,
    /// which each version is once, as one that runs on from before an update says the old one
    /// again.
    fn said(&self, instance: InstanceId, version: &str) -> bool {
        let mut all = self.all();
        let Some(reader) = all.get_mut(&instance) else {
            return false;
        };
        let Some(status) = &reader.status else {
            return false;
        };
        let mut known = status.version.iter().chain(&reader.said);
        if known.any(|known| known == version) {
            return false;
        }
        reader.said.insert(0, version.to_owned());
        reader.said.truncate(MAX_SAID);
        true
    }

    /// The account as it stands; `None` while it cannot be asked.
    fn now(&self, instance: InstanceId) -> Option<Sight> {
        self.all().get(&instance)?.now()
    }

    /// Begins a reading: the account as it stands, and whether it stood so at the last one.
    fn begin(&self, instance: InstanceId) -> Option<(Sight, bool)> {
        let mut all = self.all();
        let reader = all.get_mut(&instance)?;
        let sight = reader.now()?;
        let was_tried = reader
            .tried
            .as_ref()
            .is_some_and(|tried| tried.sight == sight);
        reader.tried = Some(Tried {
            sight: sight.clone(),
            at: Instant::now(),
            has_none: false,
        });
        Some((sight, was_tried))
    }

    /// The reading that runs is over, and did not bring the lists of `unread`.
    fn ended(&self, instance: InstanceId, unread: &[Unread]) {
        if let Some(reader) = self.all().get_mut(&instance)
            && let Some(tried) = &mut reader.tried
        {
            tried.has_none = !unread.is_empty() && unread.iter().all(|unread| unread.is_answer);
        }
    }

    pub(super) fn forget(&self, instance: InstanceId) {
        self.all().remove(&instance);
    }

    #[cfg(all(feature = "fake", unix))]
    pub(super) fn forget_tries(&self, instance: InstanceId) {
        if let Some(reader) = self.all().get_mut(&instance) {
            reader.tried = None;
        }
    }
}

impl ClaudeLists {
    /// Whether a list the account needs as it stands is missing, old, or another version's.
    fn is_old(&self, instance: InstanceId, sight: &Sight, now: Timestamp) -> bool {
        let kept = self.kept();
        sight.places().any(|place| {
            kept.get(&(instance, place)).is_none_or(|kept| {
                kept.version != sight.version || now.duration_since(kept.read_at) >= OLD_AFTER
            })
        })
    }

    /// The accounts whose lists are old and rested since they were read, or tried to be.
    fn due(&self) -> Vec<InstanceId> {
        let now = Timestamp::now();
        let waiting: Vec<(InstanceId, Sight)> = self
            .readers
            .all()
            .iter()
            .filter(|(_, reader)| reader.rested())
            .filter_map(|(id, reader)| Some((*id, reader.now()?)))
            .collect();
        waiting
            .into_iter()
            .filter(|(id, sight)| self.is_old(*id, sight, now))
            .map(|(id, _)| id)
            .collect()
    }
}

/// Reads the accounts' lists as they come due, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    for (instance, handle) in daemon.instances.all_with_ids() {
        saw(daemon, instance, &handle.status());
    }
    let shutdown = daemon.shutdown.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(TICK);
        loop {
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => Some(event),
                _ = ticks.tick() => None,
            };
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            match event {
                Some(Ok(Event::InstanceStatus(changed))) => {
                    saw(&daemon, changed.instance, &changed.status);
                }
                Some(Ok(Event::InstanceRemoved(removed))) => {
                    daemon.claude_models.forget(removed.id);
                }
                Some(Ok(_)) => {}
                Some(Err(RecvError::Lagged(_))) => {
                    for (instance, handle) in daemon.instances.all_with_ids() {
                        saw(&daemon, instance, &handle.status());
                    }
                }
                Some(Err(RecvError::Closed)) => return,
                None => {
                    for instance in daemon.claude_models.due() {
                        tokio::spawn(read_lists(Arc::clone(&daemon), instance));
                    }
                }
            }
        }
    });
}

fn saw(daemon: &Arc<Daemon>, instance: InstanceId, status: &InstanceStatus) {
    let readers = &daemon.claude_models.readers;
    let handle = daemon.instances.get(instance);
    let has_claude = handle.is_some_and(|handle| handle.has(Provider::Claude));
    if readers.saw(instance, Sight::of(status).filter(|_| has_claude)) {
        read_settled(daemon, instance);
    }
}

/// A conversation of the account says it runs Claude Code `version`.
pub(crate) fn runs(daemon: &Arc<Daemon>, instance: InstanceId, version: &str) {
    if daemon.claude_models.readers.said(instance, version) {
        read_settled(daemon, instance);
    }
}

/// Reads the account's lists once it stood as it does now for a moment.
fn read_settled(daemon: &Arc<Daemon>, instance: InstanceId) {
    let Some(sight) = daemon.claude_models.readers.now(instance) else {
        return;
    };
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        if let Some(daemon) = daemon.upgrade()
            && daemon.claude_models.readers.now(instance) == Some(sight)
        {
            read_lists(daemon, instance).await;
        }
    });
}

/// Someone looks at the account's list.
pub(super) fn looked_at(daemon: &Arc<Daemon>, instance: InstanceId) {
    if daemon.claude_models.due().contains(&instance) {
        tokio::spawn(read_lists(Arc::clone(daemon), instance));
    }
}

/// Reads the account's lists, after the reading that runs; not again when that one read all.
async fn read_lists(daemon: Arc<Daemon>, instance: InstanceId) {
    let lists = &daemon.claude_models;
    let turn = {
        let mut all = lists.readers.all();
        Arc::clone(&all.entry(instance).or_default().turn)
    };
    let _turn = turn.lock().await;
    let Some((sight, was_tried)) = lists.readers.begin(instance) else {
        return;
    };
    if was_tried && !lists.is_old(instance, &sight, Timestamp::now()) {
        return;
    }
    let account = daemon
        .instances
        .get(instance)
        .and_then(|handle| handle.account().cloned());
    let Some(account) = account else { return };
    let mut unread = Vec::new();
    for place in sight.places() {
        match read::read(&account, place, &lists.own_runs).await {
            Ok(reading) => {
                keep(&daemon, (instance, place), reading, sight.version.clone()).await;
            }
            Err(error) => {
                tracing::warn!(%instance, ?place, why = error.why, "what an account's Claude Code offers could not be read");
                unread.push(error);
            }
        }
    }
    lists.readers.ended(instance, &unread);
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
