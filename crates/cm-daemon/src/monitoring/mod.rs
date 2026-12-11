//! Reporting team-managed seats ("mailbox monitoring", `docs/monitoring.md`).
//!
//! The account server lists Claude sign-ins (as salted hashes) whose provider wants to see
//! that the seat is used in Claude Manager. For an account whose Linux is signed in with a
//! listed address, the daemon reports its Linux starting and stopping and, through a hook in
//! Linux, its Claude sessions' state, kind of work and folder name, never what is said or
//! done in them. A Claude Desktop session signed in to another account counts for that one's
//! seat, or for nobody's (`owners.rs`). Accounts signed in with any other address are left alone entirely.
//!
//! One loop owns all of it: it follows the accounts' statuses and sessions, the sign-in, the
//! list, the hook's lines, and sends the events (kept on disk until the server has them).
//! A monitored account's proxy becomes the company's (`crate::company_proxy`), and the
//! answers to the reports carry the proxies the company sets for the seats and which seats'
//! mailboxes are due for renewal.

mod event;
mod guest;
mod list;
mod offers;
mod owners;
mod plans;
pub(crate) mod plugins;
mod renewals;
mod run;
mod saved;
mod sending;
mod sessions;
mod versions;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;

use tokio::sync::{mpsc, oneshot};

use crate::daemon::Daemon;

/// The daemon's own hashing, for the fake server's tests to compare with.
#[cfg(all(test, feature = "fake"))]
pub(crate) fn seat_hash_for_tests(salt: &str, email: &str) -> String {
    seat_hash(salt, email)
}

/// How the list hashes `email`: normalized, then `sha256(salt:email)`.
pub(crate) fn seat_hash(salt: &str, email: &str) -> String {
    list::hash(salt, &list::normalize(email))
}

/// An address as the list compares it: trimmed and in lowercase.
pub(crate) fn normalize_seat(email: &str) -> String {
    list::normalize(email)
}

/// How long the daemon waits for the last reports to be saved when it stops.
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

pub(crate) struct Monitoring {
    settle: mpsc::UnboundedSender<oneshot::Sender<()>>,
    receiver: Mutex<Option<mpsc::UnboundedReceiver<oneshot::Sender<()>>>>,
    /// The accounts whose status says whether they are monitored; `None`: every account's
    /// does, as there is no account server to monitor any.
    evaluated: Mutex<Option<HashSet<InstanceId>>>,
}

impl Monitoring {
    pub(crate) fn new() -> Self {
        let (settle, receiver) = mpsc::unbounded_channel();
        Self {
            settle,
            receiver: Mutex::new(Some(receiver)),
            evaluated: Mutex::new(Some(HashSet::new())),
        }
    }

    /// Whether the account's status says yet whether it is monitored. Until it does, what
    /// crosses into accounts by itself (the crew board's routing) holds back.
    pub(crate) fn is_evaluated(&self, account: InstanceId) -> bool {
        let evaluated = self
            .evaluated
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        evaluated
            .as_ref()
            .is_none_or(|evaluated| evaluated.contains(&account))
    }

    fn evaluated(&self, account: InstanceId) {
        let mut evaluated = self
            .evaluated
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(evaluated) = evaluated.as_mut() {
            evaluated.insert(account);
        }
    }

    /// No account server: no account is monitored.
    fn none_monitored(&self) {
        *self
            .evaluated
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Once the accounts have stopped: reports their Linux down and saves what is unsent.
    pub(crate) async fn settle(&self) {
        let (done, settled) = oneshot::channel();
        if self.settle.send(done).is_err() {
            return;
        }
        if tokio::time::timeout(SETTLE_LIMIT, settled).await.is_err() {
            tracing::warn!("saving the last monitoring reports took too long");
        }
    }
}

/// Starts the loop, for daemons that talk to an account server.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let Some(settle) = daemon
        .monitoring
        .receiver
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    else {
        return;
    };
    match run::Monitor::new(Arc::clone(daemon)) {
        Some((monitor, inputs)) => {
            tokio::spawn(monitor.run(inputs, settle));
        }
        None => daemon.monitoring.none_monitored(),
    }
}

#[cfg(test)]
mod readiness_tests {
    use super::*;

    #[test]
    fn an_account_counts_as_monitored_until_its_status_says() {
        let monitoring = Monitoring::new();
        let (one, other) = (InstanceId::generate(), InstanceId::generate());
        assert!(!monitoring.is_evaluated(one), "not yet evaluated");
        monitoring.evaluated(one);
        assert!(monitoring.is_evaluated(one));
        assert!(!monitoring.is_evaluated(other), "each account on its own");
        monitoring.none_monitored();
        assert!(
            monitoring.is_evaluated(other),
            "no account server: none is monitored"
        );
    }
}
