//! The person stopping a goal, against what its 駕駛員 still does: what it has begun is finished
//! first, and nothing it asked for before it was stopped begins after.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::ApiError;
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};

#[derive(Default)]
pub(super) struct Stops(Mutex<HashMap<String, Arc<Gate>>>);

#[derive(Default)]
struct Gate {
    count: AtomicU64,
    turn: Arc<RwLock<()>>,
}

/// One call of a lead's tool, from when it came; a clone is the same call.
#[derive(Clone)]
pub(super) struct Call {
    gate: Arc<Gate>,
    count: u64,
}

impl Stops {
    fn gate(&self, goal: &str) -> Arc<Gate> {
        let mut gates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(gates.entry(goal.to_owned()).or_default())
    }

    pub(super) fn call(&self, goal: &str) -> Call {
        let gate = self.gate(goal);
        Call {
            count: gate.count.load(Ordering::Acquire),
            gate,
        }
    }

    /// Nothing more of what was asked before begins; what has begun is done once this is held.
    pub(super) async fn stop(&self, goal: &str) -> OwnedRwLockWriteGuard<()> {
        let gate = self.gate(goal);
        gate.count.fetch_add(1, Ordering::AcqRel);
        Arc::clone(&gate.turn).write_owned().await
    }

    /// A call that came as `before` did.
    #[cfg(test)]
    #[cfg(unix)]
    pub(super) fn same(&self, before: &Call) -> Call {
        Call {
            gate: Arc::clone(&before.gate),
            count: before.count,
        }
    }

    pub(super) fn forget(&self, goal: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(goal);
    }
}

impl Call {
    /// Held while one thing is done; refused once the person stopped the goal.
    pub(super) async fn begin(&self) -> Result<OwnedRwLockReadGuard<()>, ApiError> {
        let turn = Arc::clone(&self.gate.turn).read_owned().await;
        if self.gate.count.load(Ordering::Acquire) == self.count {
            Ok(turn)
        } else {
            Err(ApiError::invalid_request(
                "the person stopped the goal and everything of it: end your turn now",
            )
            .with_param("reason", "stopped"))
        }
    }
}
