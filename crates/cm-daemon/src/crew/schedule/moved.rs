//! Tasks that stopped because the disk of a Linux they need was on its way to another place
//! (`docs/crew.md`〈停下的原因〉): once that is over they go on by themselves, in their
//! conversations, each once for every move that ends.

use std::collections::{HashMap, HashSet};

use cm_model::InstanceId;
use cm_proto::{
    CrewEventKind, CrewStop, CrewStopCause, CrewStopReason, CrewTaskState, Event, InstanceState,
};
use jiff::Timestamp;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;

use crate::crew::actions::By;
use crate::crew::board::Task;
use crate::crew::board::state::Event as Move;
use crate::crew::workers::SignIn;
use crate::crew::{Crew, State, handin};

const OVER: &str = "the move of a Linux disk it needs is over; it goes on in its conversation";

/// What the scheduler knows of the moves of the accounts' disks.
pub(super) struct Moves {
    events: Receiver<Event>,
    /// Accounts whose disk was on its way when last looked at.
    moving: HashSet<InstanceId>,
    /// Tasks looked at since a move last ended: one that stops for the same again waits for the
    /// next to end.
    seen: HashSet<String>,
}

impl Moves {
    pub(super) fn new(events: Receiver<Event>) -> Self {
        Self {
            events,
            moving: HashSet::new(),
            seen: HashSet::new(),
        }
    }

    /// Answers once a move ended, however it did.
    pub(super) async fn ended(&mut self) {
        loop {
            match self.events.recv().await {
                Ok(Event::InstanceStatus(change)) => {
                    if is_moving(&change.status.state) {
                        self.moving.insert(change.instance);
                    } else if self.moving.contains(&change.instance) {
                        return;
                    }
                }
                Ok(_) => {}
                // It may be among what was missed.
                Err(RecvError::Lagged(_)) => {
                    self.seen.clear();
                    return;
                }
                Err(RecvError::Closed) => std::future::pending().await,
            }
        }
    }

    /// Has the tasks that stopped for a move go on, unless a disk they need is on its way now.
    pub(super) async fn go_on(&mut self, crew: &Crew) {
        if crew.is_closing() {
            return;
        }
        let known = self.moving.len();
        self.moving
            .retain(|account| is_moving(&crew.linux.state(*account)));
        if self.moving.len() < known {
            self.seen.clear();
        }
        let over = self.over(crew).await;
        if over.is_empty() {
            return;
        }
        let mut gone_on = Vec::new();
        let mut back: HashMap<SignIn, HashSet<String>> = HashMap::new();
        {
            let mut state = crew.state();
            let now = Timestamp::now();
            for id in over {
                let found = state
                    .tasks
                    .get(&id)
                    .filter(|task| may_go_on(&state, task))
                    .map(|task| (state.sign_in(task).base(), task.goal.clone()));
                self.seen.insert(id.clone());
                if let Some((sign_in, goal)) = found
                    && let Some(task) = state.tasks.get_mut(&id)
                    && task.apply(Move::Wait, now).is_ok()
                {
                    back.entry(sign_in).or_default().insert(goal);
                    gone_on.push(id);
                }
            }
        }
        for id in &gone_on {
            crew.keep(id).await;
            crew.verify_follows(id).await;
            crew.publish_dependents(id);
            crew.note(id, CrewEventKind::Retried, None, Some(OVER.into()))
                .await;
        }
        if !gone_on.is_empty() {
            tracing::info!(
                count = gone_on.len(),
                "tasks go on after the move of a disk"
            );
        }
        for (sign_in, goals) in back {
            crew.tell_back(&sign_in, goals).await;
        }
    }

    /// The tasks not looked at yet that no move holds any more. Which Linux it was is not kept:
    /// it is the member's, or the one that makes the task's place.
    async fn over(&mut self, crew: &Crew) -> Vec<String> {
        let stopped: Vec<(String, String, Option<InstanceId>)> = {
            let state = crew.state();
            state
                .tasks
                .values()
                .filter(|task| stopped_for_move(task) && !self.seen.contains(&task.id))
                .map(|task| {
                    let account = task.worker.account();
                    (task.id.clone(), task.goal.clone(), account)
                })
                .collect()
        };
        if stopped.is_empty() {
            return Vec::new();
        }
        let goals = stopped.iter().map(|(_, goal, _)| goal.clone()).collect();
        let git = crew.git_accounts(goals).await;
        let mut over = Vec::new();
        for (id, goal, account) in stopped {
            let on_their_way: Vec<InstanceId> = account
                .into_iter()
                .chain(git.get(&goal).copied())
                .filter(|account| is_moving(&crew.linux.state(*account)))
                .collect();
            if on_their_way.is_empty() {
                over.push(id);
            }
            self.moving.extend(on_their_way);
        }
        over
    }
}

fn is_moving(state: &InstanceState) -> bool {
    matches!(state, InstanceState::Moving { .. })
}

/// Whoever stops a task leaves no cause.
fn stopped_for_move(task: &Task) -> bool {
    task.state == CrewTaskState::Stopped
        && task
            .stop
            .as_ref()
            .is_some_and(|stop| stop.cause == Some(CrewStopCause::DiskMoving))
}

/// Whether nobody took the task up otherwise, or put it away, while it waited.
fn may_go_on(state: &State, task: &Task) -> bool {
    stopped_for_move(task)
        && !task.live.is_closing
        && !handin::is_pending(task)
        && state.card(task).is_some()
        && state
            .goals
            .get(&task.goal)
            .is_some_and(|goal| !goal.is_archived)
}

impl Crew {
    /// The goal is stopped whole: what a move stopped there before does not go on once the move
    /// is over, as if `by` had stopped it.
    pub(in crate::crew) async fn stop_after_moves(&self, goal: &str, by: &By) {
        let reason = match by {
            By::Lead => CrewStopReason::ByLead,
            By::You | By::YouQuietly => CrewStopReason::ByYou,
            By::Plugin(_) | By::PluginQuietly(_) => CrewStopReason::ByPlugin,
        };
        let stop = CrewStop {
            reason,
            detail: None,
            cause: None,
            plugin: by.plugin().cloned(),
        };
        let stopped: Vec<String> = {
            let mut state = self.state();
            state
                .tasks
                .values_mut()
                .filter(|task| task.goal == goal && stopped_for_move(task))
                .map(|task| {
                    task.stop = Some(stop.clone());
                    task.live.stop_as_kept = None;
                    task.id.clone()
                })
                .collect()
        };
        for id in stopped {
            self.keep(&id).await;
            self.note_by(&id, CrewEventKind::Stopped, by, None).await;
            self.tell_stopped_quietly(&id).await;
        }
    }
}
