//! Asking how pending hand-ins stand: the status command, after 30 seconds and then less and
//! less often, up to every 5 minutes. A merged one that could not be taken in yet is tried again
//! the same way.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewHandInState, CrewTaskState};
use jiff::Timestamp;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::back::Rejecter;
use super::command::{Failed, MAX_STDOUT};
use super::settle::Settled;
use super::{is_pending, output};
use crate::crew::Crew;

const FIRST: Duration = Duration::from_secs(30);
const LAST: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_secs(5);
/// How long the status command may take.
const LIMIT: Duration = Duration::from_secs(60);

const INTERRUPTED: &str = "Claude Manager closed while the hand-in command ran: look at the project's queue, then mark it or withdraw it";

/// When a hand-in is looked at next.
#[derive(Debug, Clone, Copy)]
pub(super) struct Due {
    handed: Timestamp,
    at: Instant,
    every: Duration,
}

impl Due {
    fn new(handed: Timestamp, now: Instant) -> Self {
        Self {
            handed,
            at: now + FIRST,
            every: FIRST,
        }
    }

    /// After a look: sooner again once something changed, else half as often.
    fn looked(&mut self, has_changed: bool, now: Instant) {
        self.every = if has_changed {
            FIRST
        } else {
            (self.every * 2).min(LAST)
        };
        self.at = now + self.every;
    }
}

/// Which of the pending `(task, handed)` are due at `now`; what is not pending is forgotten.
fn due_now(
    due: &mut HashMap<String, Due>,
    pending: &[(String, Timestamp)],
    now: Instant,
) -> Vec<String> {
    due.retain(|task, _| pending.iter().any(|(found, _)| found == task));
    pending
        .iter()
        .filter(|(task, handed)| {
            let entry = due
                .entry(task.clone())
                .or_insert_with(|| Due::new(*handed, now));
            if entry.handed != *handed {
                *entry = Due::new(*handed, now);
            }
            entry.at <= now
        })
        .map(|(task, _)| task.clone())
        .collect()
}

impl Crew {
    /// Polls pending hand-ins until `shutdown`.
    pub(in crate::crew) fn start_hand_ins(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            crew.recover_hand_ins().await;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.hand_ins.wake.notified() => {}
                    () = tokio::time::sleep(TICK) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.look_at_due_hand_ins(Instant::now()) => {}
                }
            }
        });
    }

    /// Hand-ins whose command ran when Claude Manager closed: nobody knows what came of it.
    pub(super) async fn recover_hand_ins(&self) {
        // First, so that nothing still runs once they are told of.
        self.end_left_commands();
        let sending: Vec<(String, Timestamp)> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| !self.hand_ins.is_running(&task.id))
                .filter_map(|task| {
                    let hand_in = task.hand_in.as_ref()?;
                    (is_pending(task) && hand_in.state == CrewHandInState::Sending)
                        .then(|| (task.id.clone(), hand_in.at))
                })
                .collect()
        };
        for (id, at) in sending {
            self.change_pending(&id, at, |hand_in| {
                hand_in.state = CrewHandInState::Queued;
                hand_in.reason = Some(INTERRUPTED.to_owned());
            })
            .await;
        }
    }

    pub(super) async fn look_at_due_hand_ins(self: &Arc<Self>, now: Instant) {
        if self.is_closing() || self.state().paused.is_some() {
            return;
        }
        let pending: Vec<(String, Timestamp)> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| is_pending(task) && task.state != CrewTaskState::Closed)
                .filter_map(|task| {
                    let hand_in = task.hand_in.as_ref()?;
                    (hand_in.state != CrewHandInState::Sending)
                        .then(|| (task.id.clone(), hand_in.at))
                })
                .collect()
        };
        let due = due_now(&mut self.hand_ins.track().due, &pending, now);
        for id in due {
            let has_changed = self.look_at_hand_in(&id).await;
            if let Some(entry) = self.hand_ins.track().due.get_mut(&id) {
                entry.looked(has_changed, Instant::now());
            }
        }
    }

    /// Looks at one pending hand-in now; whether it changed.
    pub(super) async fn look_at_hand_in(self: &Arc<Self>, id: &str) -> bool {
        let crew = Arc::clone(self);
        let task = id.to_owned();
        // What is kept of it and what its lead hears go together: a daemon that closes
        // meanwhile cuts neither.
        self.finish(async move { crew.look_now(&task).await })
            .await
            .unwrap_or(false)
    }

    /// Looks at one pending hand-in now, as someone asked; the next look comes as after any.
    pub(super) async fn check_hand_in(self: &Arc<Self>, id: &str) {
        let has_changed = self.look_now(id).await;
        if let Some(entry) = self.hand_ins.track().due.get_mut(id) {
            entry.looked(has_changed, Instant::now());
        }
    }

    async fn look_now(self: &Arc<Self>, id: &str) -> bool {
        let Some(hand_in) = self.hand_in_of(id) else {
            return false;
        };
        let status = self
            .hand_in_commands(id)
            .and_then(|commands| commands.status);
        match hand_in.state {
            CrewHandInState::Merged => {
                let _changing = self.hand_ins.changing(id).await;
                self.settle_polled(id).await == Settled::Closed
            }
            CrewHandInState::Queued | CrewHandInState::Verifying => {
                // The project may have given or taken away its status command since.
                let by_hand = status.is_none();
                if hand_in.by_hand != by_hand {
                    self.change_pending(id, hand_in.at, |found| found.by_hand = by_hand)
                        .await;
                }
                match status {
                    Some(status) => self.ask_status(id, hand_in.at, &status).await,
                    None => false,
                }
            }
            _ => false,
        }
    }

    async fn ask_status(self: &Arc<Self>, id: &str, at: Timestamp, command: &str) -> bool {
        let cancel = self.hand_ins.asking(id, &self.closing);
        let report = match self.run_for(id, command, LIMIT, &cancel).await {
            Ok(ran) if ran.code != Some(0) => Err(output::failure(&ran)),
            Ok(ran) if ran.is_stdout_cut => {
                Err(format!("it printed more than {} KiB", MAX_STDOUT / 1024))
            }
            Ok(ran) => output::status(&ran.stdout),
            Err(Failed::TooSlow) => Err("it did not answer within 60 seconds".into()),
            Err(Failed::Start(problem)) => Err(problem),
            Err(Failed::Cancelled) => return false,
        };
        let _changing = self.hand_ins.changing(id).await;
        let report = match report {
            Ok(report) => report,
            Err(problem) => {
                let reason = output::reason(&format!("the status command failed: {problem}"));
                return self
                    .keep_status(id, at, move |hand_in| {
                        hand_in.reason = Some(reason);
                    })
                    .await;
            }
        };
        if let Some(branch) = report.branch {
            self.branch_said(id, branch).await;
        }
        match report.state {
            CrewHandInState::Rejected => {
                let reason = report.reason.as_deref();
                self.reject_hand_in(id, at, reason, Rejecter::Queue).await;
                true
            }
            CrewHandInState::Merged => {
                self.keep_status(id, at, move |hand_in| {
                    hand_in.state = CrewHandInState::Merged;
                    hand_in.merged_commit = report.commit;
                    hand_in.position = None;
                    hand_in.reason = None;
                })
                .await;
                self.settle_polled(id).await;
                true
            }
            state => {
                self.keep_status(id, at, move |hand_in| {
                    hand_in.state = state;
                    hand_in.position = report.position;
                    hand_in.reason = None;
                })
                .await
            }
        }
    }

    /// Takes a merged hand-in in; while it cannot be, its lead hears why, once for each reason.
    async fn settle_polled(self: &Arc<Self>, id: &str) -> Settled {
        let reason = |crew: &Self| crew.hand_in_of(id).and_then(|hand_in| hand_in.reason);
        let before = reason(self);
        let settled = self.settle_merged(id, true).await;
        if let Settled::Waits(_) = &settled
            && let Some(why) = reason(self).filter(|why| before.as_ref() != Some(why))
        {
            self.tell_hand_in_note(id, Some(why)).await;
        }
        settled
    }

    /// Keeps what the status command said of a hand-in that still waits for the queue; whether
    /// anything but the time changed.
    async fn keep_status(
        &self,
        id: &str,
        at: Timestamp,
        change: impl FnOnce(&mut cm_proto::CrewHandIn) + Send,
    ) -> bool {
        let mut has_changed = false;
        self.change_pending(id, at, |hand_in| {
            if !matches!(
                hand_in.state,
                CrewHandInState::Queued | CrewHandInState::Verifying
            ) {
                return;
            }
            let before = hand_in.clone();
            change(hand_in);
            has_changed = before != *hand_in;
            hand_in.checked_at = Some(Timestamp::now());
        })
        .await;
        has_changed
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn it_is_looked_at_after_30_seconds_then_less_often_up_to_5_minutes() {
        let handed = Timestamp::now();
        let pending = vec![("t00001".to_owned(), handed)];
        let start = Instant::now();
        let mut due = HashMap::new();
        assert_eq!(due_now(&mut due, &pending, start), Vec::<String>::new());
        assert_eq!(due_now(&mut due, &pending, start + FIRST), ["t00001"]);
        let mut waits = Vec::new();
        for _ in 0..6 {
            let entry = due.get_mut("t00001").unwrap();
            entry.looked(false, start);
            waits.push(entry.every.as_secs());
        }
        assert_eq!(waits, [60, 120, 240, 300, 300, 300]);
        due.get_mut("t00001").unwrap().looked(true, start);
        assert_eq!(due["t00001"].every, FIRST);
        // Handed in again: from the start.
        let again = vec![(
            "t00001".to_owned(),
            handed + jiff::SignedDuration::from_secs(1),
        )];
        assert!(due_now(&mut due, &again, start + FIRST).is_empty());
        assert!(due_now(&mut due, &[], start).is_empty());
        assert!(due.is_empty());
    }
}
