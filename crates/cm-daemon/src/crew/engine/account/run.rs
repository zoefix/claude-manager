//! A member's conversation while it runs: following it, pausing and stopping.

mod agents;
mod heard;
mod held;
mod messages;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::chat::desktop::DesktopRateLimit;
use cm_proto::chat::{ChatOpened, ChatRef, ConversationState, OpenChat};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;

use super::super::ends::NOT_READY_DETAIL;
use super::super::program::process::until;
use super::super::{End, Input, Output, RunSpec, Start, TerminalHold};
use super::launch::Launched;
use super::sent::{Held, Sent};
use super::turns::{Question, Turns};
use super::{Accounts, program};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::RunnerEvent;
use crate::mcp::session::TOOLS_LATE;
use crate::team::watchdog::{Patience, Quiet, patience};

/// How often the run looks around: who watches, what still waits.
const TICK: Duration = Duration::from_millis(500);
/// How long after a turn ended another may begin by itself (with what Claude Code read meanwhile)
/// before the run is taken to wait for its next message.
const SETTLE: Duration = Duration::from_secs(1);
/// How long an interrupted turn may take to end before its program does.
const INTERRUPT_WAIT: Duration = Duration::from_secs(15);
/// How long one that is to make room for a message may take.
const MESSAGE_INTERRUPT_WAIT: Duration = Duration::from_mins(1);
/// How long pictures that do not attach are tried.
const PICTURES_WAIT: Duration = Duration::from_secs(8);
/// What a stop gives the turn under way to end in good order.
const STOP_WAIT: Duration = Duration::from_secs(3);
/// A message that left the queue this long ago went in, whatever its row says.
const TAKEN_AFTER: Duration = Duration::from_secs(10);

pub(super) struct Run<'a> {
    accounts: &'a dyn Accounts,
    account: InstanceId,
    /// Which of the account's two it is.
    provider: Provider,
    spec: &'a RunSpec,
    output: mpsc::Sender<Output>,
    launched: Launched,
    chat: ChatRef,
    /// The session was said: its conversation is there to resume.
    has_session: bool,
    /// Of the spec, until the conversation has what it begins with.
    carried: Vec<String>,
    /// Something went to the conversation.
    has_begun: bool,
    went_live: bool,
    /// Its program is busy: a turn, or words on their way into its box.
    is_turn_on: bool,
    /// A turn runs.
    is_in_turn: bool,
    /// When a turn last ran.
    turn_seen_at: Option<Instant>,
    /// What it was given begins a turn, which has not begun.
    owes_turn: bool,
    /// When it should have.
    turn_due: Option<Instant>,
    turns: Turns,
    /// On their way in.
    sent: Vec<Sent>,
    /// The CLI did not attach a message's pictures.
    is_picture_refused: bool,
    /// Not taken by the conversation's queue yet.
    held: VecDeque<Held>,
    asked: Option<Question>,
    /// The card only the person answers, in the app.
    waits_for: Option<String>,
    /// What holds the conversation in its terminal.
    hold: Option<TerminalHold>,
    /// When the run says its turn ended, and with what words, be they empty; none unless it was
    /// seen to end by itself.
    turn_over: Option<(Instant, Option<String>)>,
    /// A turn someone stopped by hand, said once nobody watches.
    is_stopped_by_hand: bool,
    /// Claude Manager interrupted the turn under way.
    is_interrupted: bool,
    interrupted_at: Option<Timestamp>,
    pause_at: Option<Instant>,
    /// Its turn did not end by then though it was interrupted.
    interrupt_until: Option<Instant>,
    is_watched: bool,
    limits: Vec<DesktopRateLimit>,
    quiet: Quiet,
    patience: Patience,
    /// What the conversation tells.
    events: Option<broadcast::Receiver<RunnerEvent>>,
    next_seq: Option<(String, u64)>,
    /// An end found among events that fell behind.
    late_end: Option<End>,
    /// The model and effort last said to the crew.
    settings: (Option<String>, Option<String>),
}

pub(super) fn is_turn(provider: Provider, state: ConversationState) -> bool {
    match state {
        ConversationState::Replying
        | ConversationState::NeedsApproval
        | ConversationState::NeedsAnswer => true,
        ConversationState::NeedsPlanReview => match provider {
            Provider::Claude => true,
            // The turn that came to the plan is over before the person is asked about it.
            Provider::Codex => false,
        },
        _ => false,
    }
}

fn key() -> String {
    format!("crew-{}", uuid::Uuid::new_v4().simple())
}

impl<'a> Run<'a> {
    pub(super) fn new(
        accounts: &'a dyn Accounts,
        account: InstanceId,
        spec: &'a RunSpec,
        output: mpsc::Sender<Output>,
        mut launched: Launched,
    ) -> Self {
        let held = std::mem::take(&mut launched.waiting)
            .into_iter()
            .map(|message| Held::message(message, false))
            .collect();
        let provider = spec.worker.provider().unwrap_or_default();
        Self {
            // As it was started: Codex may have named it since, which the run sees to first.
            chat: ChatRef {
                session: launched.session.clone(),
                ..launched.live.chat()
            },
            accounts,
            account,
            provider,
            spec,
            output,
            launched,
            has_session: matches!(spec.start, Start::Resume { .. }),
            carried: spec.carried.clone(),
            has_begun: false,
            went_live: false,
            is_turn_on: false,
            is_in_turn: false,
            turn_seen_at: None,
            owes_turn: false,
            turn_due: None,
            turns: Turns::new(provider),
            sent: Vec::new(),
            is_picture_refused: false,
            held,
            asked: None,
            waits_for: None,
            hold: None,
            turn_over: None,
            is_stopped_by_hand: false,
            is_interrupted: false,
            interrupted_at: None,
            pause_at: None,
            interrupt_until: None,
            is_watched: false,
            limits: Vec::new(),
            quiet: Quiet::new(),
            patience: patience(),
            events: None,
            next_seq: None,
            late_end: None,
            settings: (None, None),
        }
    }

    async fn say(&mut self, output: Output) {
        let _ = self.output.send(output).await;
    }

    pub(super) async fn follow(&mut self, input: &mut mpsc::Receiver<Input>) -> End {
        let live = Arc::clone(&self.launched.live);
        let mut status = live.runner.status();
        self.events = self.subscribe().await;
        let started = Output::Started {
            session: self.has_session.then(|| self.launched.session.clone()),
            chat: Some(self.chat.clone()),
            host: Some(live.host.id.clone()),
            model: None,
        };
        self.say(started).await;
        if let Some(end) = self.begin().await {
            return end;
        }
        let finished = live.runner.finished();
        tokio::pin!(finished);
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let first = status.borrow_and_update().clone();
        if let Some(end) = self.status(&first).await {
            return end;
        }
        loop {
            let quiet_at = self.silence_due();
            let pause_at = self.pause_at.filter(|_| !self.is_interrupted);
            let interrupt_until = self.interrupt_until;
            let turn_over_at = self.turn_over.as_ref().map(|(at, _)| *at);
            let ended = tokio::select! {
                received = recv(&mut self.events) => match received {
                    Ok(event) => self.runner_event(&event).await,
                    Err(RecvError::Lagged(_) | RecvError::Closed) => {
                        self.events = self.subscribe().await;
                        self.late_end.take()
                    }
                },
                changed = status.changed() => {
                    if changed.is_err() {
                        return self.ended_by_itself().await;
                    }
                    let now = status.borrow_and_update().clone();
                    self.status(&now).await
                }
                given = input.recv() => match given {
                    Some(Input::Message { message, interrupt }) => {
                        self.message(message, interrupt).await
                    }
                    Some(Input::PauseSoon { deadline }) => self.pause(deadline).await,
                    Some(Input::CloseMenu(reply)) => {
                        let _ = reply.send(self.close_menu().await);
                        None
                    }
                    Some(Input::Stop) | None => {
                        self.stop_turn().await;
                        Some(End::Stopped)
                    }
                },
                () = &mut finished => Some(self.ended_by_itself().await),
                () = until(turn_over_at) => self.turn_is_over().await,
                () = until(pause_at) => {
                    self.interrupt().await;
                    None
                }
                () = until(interrupt_until) => {
                    self.interrupt_until = None;
                    self.would_not_stop()
                }
                () = until(quiet_at) => {
                    let minutes = self.quiet.tell();
                    self.say(Output::Silent { minutes }).await;
                    None
                }
                _ = tick.tick() => self.look_around().await,
            };
            if let Some(end) = ended {
                return end;
            }
        }
    }

    /// Ends the conversation's program and removes its host; its record stays.
    pub(super) async fn finish(self) {
        let Launched { hosted, _seat, .. } = self.launched;
        hosted.end().await;
    }

    /// The interrupted turn did not end in time: its program does.
    fn would_not_stop(&self) -> Option<End> {
        if self.pause_at.is_some() {
            return Some(End::Paused);
        }
        self.is_in_turn.then(|| End::Transient {
            detail: "its turn did not end when it was interrupted for a message".into(),
        })
    }

    async fn interrupt(&mut self) {
        self.interrupted(INTERRUPT_WAIT);
        let chat = Arc::clone(&self.launched.chat);
        if let Err(error) = chat.interrupt_as_daemon(&self.launched.live, key()).await {
            tracing::warn!(task = self.spec.task, code = %error.code, "a member's turn could not be interrupted");
        }
    }

    /// The turn under way is to end within `wait`.
    fn interrupted(&mut self, wait: Duration) {
        self.is_interrupted = true;
        self.interrupted_at = Some(Timestamp::now());
        self.interrupt_until = Some(Instant::now() + wait);
    }

    /// Before a stop: the turn under way gets a moment to end in good order.
    async fn stop_turn(&mut self) {
        if !self.is_turn_on {
            return;
        }
        self.interrupt().await;
        let mut status = self.launched.live.runner.status();
        let ended = async {
            while is_turn(self.provider, status.borrow_and_update().status.state) {
                if status.changed().await.is_err() {
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(STOP_WAIT, ended).await;
    }

    async fn pause(&mut self, deadline: Instant) -> Option<End> {
        if !self.is_turn_on {
            return Some(End::Paused);
        }
        self.pause_at = Some(self.pause_at.map_or(deadline, |at| at.min(deadline)));
        self.pause_if_free().await;
        None
    }

    async fn pause_if_free(&mut self) {
        if self.pause_at.is_some()
            && self.is_turn_on
            && !self.is_interrupted
            && (!self.turns.steps.is_mid_step() || self.waits())
        {
            self.interrupt().await;
        }
    }

    /// It asks, and goes on once someone answers.
    fn waits(&self) -> bool {
        self.asked.is_some() || self.waits_for.is_some()
    }

    /// The same of a card in the conversation, which only the person answers.
    fn waits_on_card(&self) -> bool {
        let card = self.waits_for.as_deref();
        card.is_some_and(|card| card != held::IN_TERMINAL)
    }

    /// When the silence of the turn under way is to be told; `None` while it waits on anybody.
    fn silence_due(&self) -> Option<Instant> {
        if !self.is_turn_on || self.waits() || self.is_interrupted {
            return None;
        }
        self.quiet
            .tell_at(&self.patience, self.turns.steps.is_mid_step())
    }

    async fn subscribe(&mut self) -> Option<broadcast::Receiver<RunnerEvent>> {
        let (epoch, after) = self.next_seq.clone().unzip();
        let request = OpenChat {
            chat: self.launched.live.chat(),
            epoch,
            after: after.map(|seq| seq.saturating_sub(1)),
        };
        let opened = self.launched.live.runner.open(request).await.ok()?;
        match opened.opened {
            ChatOpened::Events { events, next, .. } => {
                for event in events {
                    if self.late_end.is_none()
                        && event.seq >= self.next_seq.as_ref().map_or(0, |(_, seq)| *seq)
                    {
                        self.late_end = self.happened(&event.body).await;
                    }
                }
                if let Some((_, seq)) = &mut self.next_seq {
                    *seq = next;
                }
            }
            ChatOpened::Snapshot(snapshot) => {
                self.controls(&snapshot.controls).await;
                let is_again = self.next_seq.is_some();
                self.next_seq = Some((snapshot.epoch.clone(), snapshot.next));
                if is_again && self.is_turn_on && !is_turn(self.provider, snapshot.status.state) {
                    // Its turn's end is among what fell behind.
                    self.turns.steps.clear();
                    self.turn_over = Some((Instant::now() + SETTLE, None));
                }
            }
            ChatOpened::Unknown => {}
        }
        Some(opened.events)
    }

    async fn look_around(&mut self) -> Option<End> {
        let is_watched = self
            .launched
            .chat
            .watchers
            .unwatched_since(&self.chat, Instant::now())
            .is_none()
            || self.launched.live.host.lock().has_window();
        if is_watched != self.is_watched {
            self.is_watched = is_watched;
            self.say(Output::Watched(is_watched)).await;
        }
        if let Some(end) = self.deliver().await {
            return Some(end);
        }
        if self.is_in_turn {
            self.turn_seen_at = Some(Instant::now());
        }
        self.settle_sent().await;
        self.turn_overdue()
    }

    /// Its program has words of ours and nothing is in its way, yet it began no turn with them in
    /// time (a box that does not take them, a hook that turns them away).
    fn turn_overdue(&mut self) -> Option<End> {
        let owes = self.owes_turn || !self.sent.is_empty() || !self.held.is_empty();
        let is_free = self.went_live
            && !self.is_in_turn
            && !self.waits()
            && !self.is_watched
            && !self.launched.live.runner.status().borrow().is_compacting;
        if !owes || !is_free {
            self.turn_due = None;
            return None;
        }
        let wait = self.accounts.turn_wait();
        let due = *self.turn_due.get_or_insert_with(|| Instant::now() + wait);
        if Instant::now() < due {
            return None;
        }
        let detail = format!(
            "{} began no turn within {} seconds of what it was given",
            program(self.provider),
            wait.as_secs()
        );
        tracing::info!(
            task = self.spec.task,
            detail,
            "ending a member's conversation"
        );
        Some(if self.turn_seen_at.is_some() {
            End::Transient { detail }
        } else {
            End::CannotStart { detail }
        })
    }

    /// A turn runs, begun then: one that began since the interrupt is not the one it was for.
    fn turn_runs_since(&mut self, began: Timestamp) {
        if self.interrupted_at.is_some_and(|at| began > at) {
            self.is_interrupted = false;
            self.interrupted_at = None;
            self.interrupt_until = None;
        }
        self.turn_runs();
    }

    fn turn_runs(&mut self) {
        self.is_in_turn = true;
        self.owes_turn = false;
        self.turn_seen_at = Some(Instant::now());
    }
}

fn not_ready(stuck: ClaudeStuck) -> End {
    let detail = match stuck {
        ClaudeStuck::TrustPrompt => {
            "Claude Code asks whether to trust the folder in a way Claude Manager could not answer"
        }
        ClaudeStuck::CodeMode => {
            "Claude Code asks whether to turn on Code Mode: open a conversation of that account and choose there"
        }
        ClaudeStuck::NotReady => NOT_READY_DETAIL,
        ClaudeStuck::NoTools => TOOLS_LATE,
    };
    End::CannotStart {
        detail: detail.into(),
    }
}

async fn recv(
    events: &mut Option<broadcast::Receiver<RunnerEvent>>,
) -> Result<RunnerEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}
