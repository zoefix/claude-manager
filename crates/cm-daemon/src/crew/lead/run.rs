//! One goal's task, from the moment someone opens it (or news wakes it) until it goes idle:
//! it picks a lead and starts the conversation there ([`super::start`]), follows it while it
//! runs ([`super::live`]), moves it to the next lead when that one cannot go on, and waits
//! while no lead can take it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{CrewGoalDelay, CrewGoalDelayReason, CrewGoalState};
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::live::Next;
use super::pending::{self, Handover, Left, Stood};
use super::pick::Lead;
use super::start::TakeUp;
use super::waiting::Again;
use super::{By, Leads, Slot, due, files};
use crate::chat::handle::ClaudeStuck;
use crate::crew::lead_port::{LeadGoal, LeadUpdate};

/// What a goal's task is asked.
pub(super) enum Command {
    /// Make sure a lead runs it; the sender hears once that is decided.
    Open(Option<oneshot::Sender<()>>),
    /// It was archived: its conversation ends after the turn under way.
    Archive,
    /// News of its tasks waits.
    News,
    /// Interrupt the turn under way, if any.
    Interrupt(oneshot::Sender<()>),
    /// Members, holds, sign-ins, limits or the pause changed: whoever runs it may have to
    /// change.
    Recheck,
    /// End now, for good.
    End(oneshot::Sender<()>),
    /// The person asked for a new conversation: what waits says so. An `Open` follows.
    Anew,
    /// How large the record of `session` is, as read meanwhile.
    Measured { session: String, bytes: u64 },
}

pub(super) fn spawn(
    leads: Arc<Leads>,
    goal: &LeadGoal,
    settled: Option<oneshot::Sender<()>>,
    by: By,
) -> Arc<Slot> {
    let (commands, received) = mpsc::unbounded_channel();
    let slot = Slot::new(goal, commands);
    slot.is_persons.store(by == By::Person, Ordering::SeqCst);
    tokio::spawn(run(
        leads,
        Arc::clone(&slot),
        received,
        settled.into_iter().collect(),
    ));
    slot
}

async fn run(
    leads: Arc<Leads>,
    slot: Arc<Slot>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    mut settled: Vec<oneshot::Sender<()>>,
) {
    // A change of leads under way when an earlier daemon stopped goes on.
    let mut handover = leads.pending(&slot.goal).await.handover;
    loop {
        let may_wake = leads
            .go(&slot, &mut commands, &mut settled, &mut handover)
            .await;
        let is_stopping = leads.is_stopping.load(Ordering::SeqCst)
            || leads
                .daemon
                .upgrade()
                .is_none_or(|daemon| daemon.shutdown.is_cancelled());
        // One that waits for a lead, or changes leads, as the daemon stops goes on once it
        // starts.
        let is_waiting = handover.is_some() || super::lock(&slot.waiting).is_some();
        if !(is_stopping && is_waiting) {
            leads.settle_idle(&slot).await;
        }
        // Opened, or woken by news, while it went idle: it goes on.
        let may_wake = may_wake && !is_stopping;
        if leads.release(&slot, &mut commands, &mut settled, may_wake) {
            handover = None;
            continue;
        }
        break;
    }
    for reply in settled.drain(..) {
        let _ = reply.send(());
    }
    slot.done.cancel();
}

impl Leads {
    /// Runs the goal until it goes idle (true: it may be woken again) or ends for good.
    async fn go(
        &self,
        slot: &Arc<Slot>,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<oneshot::Sender<()>>,
        handover: &mut Option<Handover>,
    ) -> bool {
        // Starts in a row that were too slow in a busy Linux.
        let mut slow_starts = 0;
        loop {
            let Some(daemon) = self.daemon.upgrade() else {
                return false;
            };
            let outcome = self.take_up(&daemon, slot, handover).await;
            drop(daemon);
            for reply in settled.drain(..) {
                let _ = reply.send(());
            }
            match outcome {
                TakeUp::Started(started) => {
                    *handover = None;
                    slot.persons_is_over();
                    let next = super::live::follow(self, slot, *started, commands, settled).await;
                    if !matches!(next, Next::NotReady { .. }) {
                        slow_starts = 0;
                    }
                    match next {
                        Next::Idle => return true,
                        Next::End => return false,
                        Next::Switch(next) => {
                            self.keep_stood(&slot.goal, Stood::Waiting, Some(next.clone()))
                                .await;
                            if !self.core.is_paused() && !self.guard.is_held(&slot.goal) {
                                self.update(&slot.goal, changing_hands(&next)).await;
                            }
                            *handover = Some(next);
                        }
                        // The same lead, at once.
                        Next::Again(again) => {
                            if again.is_some() {
                                self.keep_stood(&slot.goal, Stood::Waiting, again.clone())
                                    .await;
                            }
                            *handover = again;
                        }
                        Next::NotReady {
                            lead,
                            stuck,
                            ready_within,
                            session,
                            unfinished,
                        } => {
                            *handover = unfinished;
                            // One too large to ever get going on is left at once.
                            if self.leave_too_large(&slot.goal, &lead, &session).await {
                                continue;
                            }
                            slow_starts += 1;
                            let stuck = (stuck, ready_within);
                            // One the person stopped meanwhile is not started again by itself.
                            let again = if self.guard.is_held(&slot.goal) {
                                Again::Never
                            } else {
                                self.starts_again(&lead, stuck, slow_starts).await
                            };
                            let started = self
                                .wait_to_start(
                                    slot,
                                    (&lead, &mut *handover),
                                    stuck,
                                    again,
                                    commands,
                                    settled,
                                )
                                .await;
                            match started {
                                Some(Again::In(_)) => {}
                                Some(Again::OnceUp | Again::Never) => slow_starts = 0,
                                None => return false,
                            }
                        }
                    }
                }
                TakeUp::Waiting(until) => {
                    let tick = self.timing().tick;
                    if !wait(commands, settled, until, tick).await {
                        return false;
                    }
                }
                TakeUp::Over => return false,
            }
        }
    }

    /// Waits until `lead`, whose Claude Code could not get going (`stuck`), is to start again:
    /// what it waited for by then, `None` once the goal is to end. An account that stops
    /// meanwhile is not started for it, and a goal the person stops waits for them alone, its
    /// `unfinished` turn stopped too.
    async fn wait_to_start(
        &self,
        slot: &Slot,
        (lead, unfinished): (&Lead, &mut Option<Handover>),
        stuck: (ClaudeStuck, Duration),
        mut again: Again,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<oneshot::Sender<()>>,
    ) -> Option<Again> {
        let mut stopped_by: Option<oneshot::Sender<()>> = None;
        loop {
            self.wait_not_ready(slot, lead, unfinished.as_ref(), stuck, again)
                .await;
            if let Some(reply) = stopped_by.take() {
                let _ = reply.send(());
            }
            let waited = self
                .wait_for_open(lead.account, again, commands, settled)
                .await;
            again = match waited {
                Waited::GoesOn => return Some(again),
                Waited::Off => Again::OnceUp,
                Waited::Stopped(reply) => {
                    stopped_by = Some(reply);
                    *unfinished = None;
                    self.change_pending(&slot.goal, pending::Pending::stop_going_on)
                        .await;
                    Again::Never
                }
                Waited::Ends => return None,
            };
        }
    }

    /// Waits until someone opens the goal, or what starts its lead on `account` `again` came:
    /// its Claude Code could not get going, and news or a recheck would only start it to stall
    /// again.
    async fn wait_for_open(
        &self,
        account: InstanceId,
        again: Again,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<oneshot::Sender<()>>,
    ) -> Waited {
        let at = match again {
            Again::In(wait) => Some(Instant::now() + wait),
            Again::OnceUp | Again::Never => None,
        };
        loop {
            let command = tokio::select! {
                command = commands.recv() => command,
                () = due(at) => {
                    return if self.is_off(account) { Waited::Off } else { Waited::GoesOn };
                }
            };
            match command {
                Some(Command::Open(reply)) => {
                    settled.extend(reply);
                    return Waited::GoesOn;
                }
                Some(Command::Interrupt(reply)) => return Waited::Stopped(reply),
                Some(Command::Recheck) => match again {
                    Again::In(_) if self.is_off(account) => return Waited::Off,
                    Again::OnceUp if self.is_back(account) => return Waited::GoesOn,
                    _ => {}
                },
                Some(Command::News | Command::Anew | Command::Measured { .. }) => {}
                Some(Command::Archive) | None => return Waited::Ends,
                Some(Command::End(reply)) => {
                    let _ = reply.send(());
                    return Waited::Ends;
                }
            }
        }
    }

    /// A goal whose task ended is idle: nothing runs it and nothing waits for a lead for it.
    async fn settle_idle(&self, slot: &Slot) {
        slot.set_running(None);
        *super::lock(&slot.waiting) = None;
        self.change_pending(&slot.goal, |pending| {
            pending.stood = None;
            pending.handover = None;
        })
        .await;
        if self.core.goal(&slot.goal).is_none() {
            return;
        }
        self.update(&slot.goal, idle()).await;
        self.tell_waiting(&slot.goal, &[]).await;
        tracing::info!(goal = slot.goal, "a goal's main conversation is idle");
    }

    /// `goal`'s first message, while it waits, and what else does.
    pub(super) async fn kept(&self, goal: &str) -> (Option<String>, pending::Pending) {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        tokio::task::spawn_blocking(move || {
            (files::first(&folder, &goal), pending::read(&folder, &goal))
        })
        .await
        .unwrap_or_default()
    }

    /// What waits for `goal`.
    pub(super) async fn pending(&self, goal: &str) -> pending::Pending {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        tokio::task::spawn_blocking(move || pending::read(&folder, &goal))
            .await
            .unwrap_or_default()
    }

    /// Changes what waits for `goal`.
    pub(super) async fn change_pending(
        &self,
        goal: &str,
        edit: impl FnOnce(&mut pending::Pending) + Send + 'static,
    ) {
        let _writing = self.writing.lock().await;
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        let _ = tokio::task::spawn_blocking(move || pending::change(&folder, &goal, edit)).await;
    }

    /// Keeps how the goal stands, for a daemon that starts again.
    pub(super) async fn keep_stood(&self, goal: &str, stood: Stood, handover: Option<Handover>) {
        self.change_pending(goal, move |pending| {
            pending.stood = Some(stood);
            pending.handover = handover;
        })
        .await;
    }
}

/// How a goal nothing runs stands.
pub(super) fn idle() -> LeadUpdate {
    LeadUpdate {
        state: Some(CrewGoalState::Idle),
        waiting: Some(None),
        ..not_running()
    }
}

/// How a goal stands while a lead is chosen for it, or starts.
pub(super) fn starting() -> LeadUpdate {
    LeadUpdate {
        state: Some(CrewGoalState::Starting),
        waiting: Some(None),
        ..LeadUpdate::default()
    }
}

/// The goal starts on another lead, for the reason it left the last, if it left one.
pub(super) fn handover_delay(handover: &Handover) -> Option<CrewGoalDelay> {
    let is_change = handover.from.is_some() || handover.cause.is_some();
    is_change.then(|| CrewGoalDelay {
        reason: CrewGoalDelayReason::Handover,
        since: Timestamp::now(),
        worker: handover.from.as_ref().map(Left::named),
        cause: handover.cause,
    })
}

fn changing_hands(handover: &Handover) -> LeadUpdate {
    LeadUpdate {
        delay: Some(handover_delay(handover)),
        ..starting()
    }
}

/// Nowhere to watch it.
pub(super) fn not_running() -> LeadUpdate {
    LeadUpdate {
        delay: Some(None),
        goes_on_at: Some(None),
        chat: Some(None),
        host: Some(None),
        menu_since: Some(None),
        ..LeadUpdate::default()
    }
}

/// What came of a wait for someone to open the goal.
enum Waited {
    GoesOn,
    /// Its account stopped before its lead was started again.
    Off,
    /// The person stopped it before that; who did hears once the goal says so.
    Stopped(oneshot::Sender<()>),
    Ends,
}

/// Waits while no lead can take the goal: until someone opens or stops it, news comes, something
/// changes, `until` comes or a tick passed. False once it is to end.
async fn wait(
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
    until: Option<Timestamp>,
    tick: Duration,
) -> bool {
    let wake = until
        .map(|until| {
            let left = until.duration_since(Timestamp::now()).as_millis().max(0);
            Duration::from_millis(u64::try_from(left).unwrap_or(u64::MAX))
        })
        .map_or(tick, |left| left.min(tick));
    let due = Instant::now() + wake;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Open(reply)) => {
                    settled.extend(reply);
                    return true;
                }
                // Whoever stopped it hears once the goal says that it waits for the person.
                Some(Command::Interrupt(reply)) => {
                    settled.push(reply);
                    return true;
                }
                Some(Command::News | Command::Recheck) => return true,
                Some(Command::Anew | Command::Measured { .. }) => {}
                Some(Command::Archive) | None => return false,
                Some(Command::End(reply)) => {
                    let _ = reply.send(());
                    return false;
                }
            },
            () = tokio::time::sleep_until(due) => return true,
        }
    }
}
