//! A start that took too long because its Linux has more to do than it can (`docs/crew.md`
//! 〈失敗〉): with a dozen tasks at once Claude Code, ready in seconds else, takes minutes. Nothing
//! is wrong with the task then: it is none of its few tries, and its conversation stays. Nor is
//! anything wrong with a goal whose 駕駛員 was not ready in time there: it is tried again alike.

use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::InstanceState;

use crate::crew::Crew;
use crate::crew::engine::{READY, is_slow_start, ready_wait};
use crate::mcp::session::TOOLS_LATE;

/// Waits before the next try; the last one again and again.
const WAITS: [Duration; 3] = [
    Duration::from_mins(1),
    Duration::from_mins(2),
    Duration::from_mins(5),
];
/// After this many, an hour or two, what fails counts: someone should look.
const TRIES: u32 = 12;
/// How long a Linux may take to say how it is.
const ANSWER: Duration = Duration::from_secs(5);

/// How long the `tries`th start in a row that was too slow waits for the next.
fn wait_after(tries: u32) -> Option<Duration> {
    let wait = WAITS[(tries.max(1) as usize - 1).min(WAITS.len() - 1)];
    (tries <= TRIES).then_some(wait)
}

impl Crew {
    /// How long Claude Code may take to get going in the account's Linux from now on.
    pub(in crate::crew) async fn ready_within(&self, account: InstanceId) -> Duration {
        // One that starts only now has nothing else to do.
        if self.linux.state(account) != InstanceState::Running {
            return READY;
        }
        ready_wait(self.linux.read_capacity(account).await)
    }

    /// How long a goal whose lead on `account` was not ready within `had`, now the `tries`th
    /// time in a row, waits for Linux; `None` when that is not why, or has been for too long.
    pub(in crate::crew) async fn lead_busy_wait(
        &self,
        account: InstanceId,
        had: Duration,
        tries: u32,
    ) -> Option<Duration> {
        // It had longer as Linux was busy when it started, even if it is not any more.
        let was_busy = had > READY;
        if !was_busy && !self.is_linux_busy(account).await {
            return None;
        }
        wait_after(tries)
    }

    /// How long a task whose start failed with `detail` waits for Linux; `None` when that is
    /// not what it failed for, or has been for too long.
    pub(super) async fn busy_wait(&self, id: &str, detail: &str) -> Option<Duration> {
        // Its tools can only be late as Linux, or this computer, had too much to do.
        let is_late = detail == TOOLS_LATE;
        if !is_late && !(is_slow_start(detail) && self.is_start_slowed(id, detail).await) {
            return None;
        }
        wait_after(self.count(id, |live| &mut live.busy_starts))
    }

    /// Whether the Linux that took too long is busy: the one the task's place is made in when
    /// `detail` is of a program that makes it, else its worker's.
    async fn is_start_slowed(&self, id: &str, detail: &str) -> bool {
        let found = self
            .state()
            .tasks
            .get(id)
            .map(|task| (task.worker.clone(), task.goal.clone()));
        let Some((worker, goal)) = found else {
            return false;
        };
        // `team/git.rs` says so of git and the scripts it runs, and nothing else does.
        let account = if detail.contains("took longer than") {
            match self.goal_git(&goal) {
                Ok(goal) => self.repos.account(goal).await,
                Err(_) => None,
            }
        } else {
            worker.account()
        };
        match account {
            Some(account) => self.is_linux_busy(account).await,
            None => false,
        }
    }

    /// Whether the account's Linux has more to do than it can, by its load or as it says
    /// nothing at all.
    async fn is_linux_busy(&self, account: InstanceId) -> bool {
        let is_running = || self.linux.state(account) == InstanceState::Running;
        if !is_running() {
            return false;
        }
        if let Some(now) = self.linux.read_capacity(account).await {
            return now.is_busy();
        }
        // Nobody may have asked for a while: its answer is on the way.
        tokio::time::sleep(ANSWER).await;
        match self.linux.read_capacity(account).await {
            Some(now) => now.is_busy(),
            None => is_running(),
        }
    }
}
