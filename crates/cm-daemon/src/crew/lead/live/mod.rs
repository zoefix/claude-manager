//! A goal's conversation while a lead runs it, with Claude Code or its account's Codex: whether
//! it got going, how each turn ended (a usage limit or a sign-in moves it to the next lead at
//! once), its tasks' news, the idle rule, archiving, and its lead leaving the lead cards.
//!
//! Only a limit, a sign-in that ended, the lead's card going or being held, or a switch planned
//! ahead ([`planned`]) moves the goal to another lead. Its program ending because the account or
//! the daemon stops, or for no reason it says, leaves it idle on the same lead. The person's
//! messages still waiting in the conversation go along whenever it moves or stops (`pending`),
//! and what the daemon put in counts as taken only once its program took it ([`deliver`]). A
//! turn seen over, or a program seen ended, is acted on only once the events before are taken
//! in (`catch_up`), which say what it answered.

mod again;
mod anew;
mod codex;
mod deliver;
mod entered;
mod leave;
mod lost_pictures;
mod planned;
mod turns;

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{
    ChatEvent, ChatEventBody, ChatNeed, ConversationState, ItemBody, TurnEndReason, notice,
};
use cm_model::Provider;
use cm_proto::chat::{ChatRef, OpenChat};
use cm_proto::{CrewGoalDelay, CrewGoalDelayReason, CrewGoalState, TeamHandoverCause};
use jiff::Timestamp;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;

use super::pending::{Anew, Handover};
use super::pick::Lead;
use super::run::{Command, not_running};
use super::sending::{LEAD_KEY, Sent, key};
use super::start::Started;
use super::{Leads, Slot, account, due, menu};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::{RunnerEvent, RunnerStatus};
use crate::crew::engine::{self, Failure};
use crate::crew::lead_port::LeadUpdate;
use crate::daemon::Daemon;

/// A start that takes longer says what it waits for.
const SLOW_START: Duration = Duration::from_secs(5);
/// How often that is looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

pub(super) enum Next {
    /// Its program ended and nothing waits: idle until opened or woken.
    Idle,
    /// The next lead takes it.
    Switch(Handover),
    /// Started once more: the other way round as to Code Mode, or as the record of its
    /// conversation allows; the change of leads it began with goes on.
    Again(Option<Handover>),
    /// Its lead's Claude Code could not get going: it waits until someone opens it again, or
    /// its Linux has less to do, unless the record of `session` is too large to ever get going
    /// on.
    NotReady {
        lead: Lead,
        stuck: ClaudeStuck,
        /// How long it had.
        ready_within: Duration,
        session: String,
        /// The turn this cut short, to be gone on with.
        unfinished: Option<Handover>,
    },
    /// It ends for good.
    End,
}

struct Follow<'a> {
    leads: &'a Leads,
    slot: Arc<Slot>,
    started: Started,
    chat: ChatRef,
    went_live: bool,
    is_turn_on: bool,
    turns_ended: u32,
    /// Why the turn under way fails, as its conversation said.
    failure: Option<Failure>,
    /// The turn under way was cut off, as its conversation said: nobody stopped it.
    is_cut_off: bool,
    /// A turn began, as its conversation said, and it told no end of one since.
    has_open_turn: bool,
    /// Its program broke off, and what became of a turn under way was not looked at since.
    was_out_of_reach: bool,
    /// The next try after a turn that failed on something that passes.
    again: again::Again,
    last_activity: Instant,
    /// Archived during a turn: it ends once the turn does.
    close_after_turn: bool,
    /// The lead's card went or was held during a turn: it moves once the turn ends.
    leave_after_turn: Option<TeamHandoverCause>,
    /// A new conversation was called for during a turn: it starts once the turn ends.
    anew_after_turn: Option<Anew>,
    /// `/clear` ran and nothing was said since.
    is_cleared: bool,
    /// What the daemon put in that its program did not take yet.
    sent: Vec<Sent>,
    /// Pictures on their way in did not attach.
    is_picture_refused: bool,
    /// What went in, to know whose words a row of the conversation is.
    entered: entered::Entered,
    /// What the person said since a turn last ended well.
    unanswered: Vec<String>,
    /// The person spoke, and no turn ended since.
    is_person_heard: bool,
    /// What an answer waits for, as last told.
    delay: Option<CrewGoalDelayReason>,
    /// When its lead goes on by itself, as last told.
    goes_on_at: Option<Timestamp>,
    /// When its start is looked at next.
    look_at: Instant,
    /// Since when its start was seen to wait for conversations not in place yet.
    awaits_records: Option<Instant>,
    menu: menu::MenuWatch,
    turns: turns::Turns<'a>,
    /// The switch planned ahead.
    planned: Option<planned::Planned>,
    /// When another lead card was last looked for, the lead's account being nearly full.
    looked_for_spare: Option<Instant>,
    /// The conversation's events, from the first not taken in yet.
    events: Option<broadcast::Receiver<RunnerEvent>>,
}

/// Whether its lead is in a turn, or waits for the person in one. Codex asks about its plan once
/// the turn that made it is over: it goes on with their yes, so that wait is one too.
fn is_turn(state: ConversationState) -> bool {
    matches!(
        state,
        ConversationState::Replying
            | ConversationState::NeedsApproval
            | ConversationState::NeedsAnswer
            | ConversationState::NeedsPlanReview
    )
}

async fn subscribe(started: &Started) -> Option<broadcast::Receiver<RunnerEvent>> {
    let request = OpenChat {
        chat: started.live.chat(),
        epoch: None,
        after: None,
    };
    started
        .live
        .runner
        .open(request)
        .await
        .ok()
        .map(|opened| opened.events)
}

async fn recv(
    events: &mut Option<broadcast::Receiver<RunnerEvent>>,
) -> Result<RunnerEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn follow(
    leads: &Leads,
    slot: &Arc<Slot>,
    mut started: Started,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
) -> Next {
    let mut status = started.live.runner.status();
    let events = subscribe(&started).await;
    let sent = std::mem::take(&mut started.sent);
    let mut entered = entered::Entered::default();
    for sent in &sent {
        entered.note(sent);
    }
    let began = started.began;
    let (again, unanswered) = again::taken_over(&started);
    let mut follow = Follow {
        leads,
        slot: Arc::clone(slot),
        chat: started.live.chat(),
        started,
        went_live: false,
        is_turn_on: false,
        turns_ended: 0,
        failure: None,
        is_cut_off: false,
        has_open_turn: false,
        was_out_of_reach: false,
        again,
        last_activity: Instant::now(),
        close_after_turn: false,
        leave_after_turn: None,
        anew_after_turn: None,
        is_cleared: false,
        entered,
        unanswered,
        is_person_heard: false,
        delay: None,
        goes_on_at: None,
        look_at: began + SLOW_START,
        awaits_records: None,
        sent,
        is_picture_refused: false,
        menu: menu::MenuWatch::default(),
        turns: turns::Turns::new(leads, &slot.goal),
        planned: None,
        looked_for_spare: None,
        events,
    };
    let live = Arc::clone(&follow.started.live);
    let finished = live.runner.finished();
    tokio::pin!(finished);
    let mut tick = tokio::time::interval(leads.timing().tick);
    tick.tick().await;
    for reply in settled.drain(..) {
        let _ = reply.send(());
    }
    follow.tell_waiting().await;
    let first = status.borrow_and_update().clone();
    if let Some(next) = follow.status_changed(&first).await {
        return next;
    }
    loop {
        let next = tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Interrupt(reply)) if follow.is_starting() => {
                    settled.push(reply);
                    Some(follow.stop_start().await)
                }
                command => follow.command(command).await,
            },
            changed = status.changed() => {
                if changed.is_err() {
                    return follow.ended_by_itself().await;
                }
                let now = status.borrow_and_update().clone();
                follow.status_changed(&now).await
            }
            received = recv(&mut follow.events) => follow.take_in(received).await,
            () = &mut finished => return follow.ended_by_itself().await,
            _ = tick.tick() => follow.look_over().await,
            () = tokio::time::sleep_until(follow.look_at), if !follow.went_live => {
                follow.look_at_start().await
            }
            () = due(follow.again.at) => {
                follow.go_on().await;
                None
            }
        };
        if let Some(next) = next {
            return next;
        }
        follow.tell_goes_on().await;
    }
}

impl Follow<'_> {
    fn daemon(&self) -> Option<Arc<Daemon>> {
        self.leads.daemon.upgrade()
    }

    async fn update(&self, update: LeadUpdate) {
        self.leads.update(&self.slot.goal, update).await;
    }

    /// Ends the run: its program, its host and its hold on the tools go.
    async fn end(&self) {
        if let Some(daemon) = self.daemon() {
            daemon.chat.end_and_remove(&self.started.live).await;
        }
        self.slot.set_running(None);
        *super::lock(&self.slot.planned) = None;
        *super::lock(&self.slot.bound_for) = None;
        self.update(not_running()).await;
        self.leads.tell_waiting(&self.slot.goal, &[]).await;
    }

    async fn command(&mut self, command: Option<Command>) -> Option<Next> {
        match command {
            Some(Command::Open(reply)) => {
                self.slot.persons_is_over();
                if let Some(reply) = reply {
                    let _ = reply.send(());
                }
                self.deliver().await;
                self.tell_waiting().await;
                None
            }
            Some(Command::Archive) if self.is_turn_on => {
                self.close_after_turn = true;
                None
            }
            Some(Command::Archive) => {
                self.carry_waiting().await;
                self.end().await;
                Some(Next::Idle)
            }
            Some(Command::News) => {
                self.settle_sent().await;
                self.deliver().await;
                self.leads.tell_news_waits(&self.slot.goal).await;
                None
            }
            Some(Command::Interrupt(reply)) => {
                self.interrupt().await;
                let _ = reply.send(());
                None
            }
            Some(Command::Anew) => self.anew_asked().await,
            Some(Command::Measured { session, bytes }) => self.measured(&session, bytes).await,
            Some(Command::Recheck) => {
                self.looked_for_spare = None;
                let next = self.recheck().await;
                if next.is_none() {
                    self.deliver().await;
                }
                next
            }
            Some(Command::End(reply)) => {
                self.carry_waiting().await;
                self.end().await;
                let _ = reply.send(());
                Some(Next::End)
            }
            None => {
                self.end().await;
                Some(Next::End)
            }
        }
    }

    /// Its start takes a while: the goal says what it waits for.
    async fn look_at_start(&mut self) -> Option<Next> {
        self.look_at = Instant::now() + LOOK_AGAIN;
        let daemon = self.daemon()?;
        if let Some(next) = self.leave_for_records(&daemon).await {
            return Some(next);
        }
        let reason = if account::is_up(&daemon, self.started.lead.account) {
            CrewGoalDelayReason::Claude
        } else {
            CrewGoalDelayReason::Linux
        };
        self.tell_delay(Some(reason)).await;
        None
    }

    async fn tell_delay(&mut self, reason: Option<CrewGoalDelayReason>) {
        if self.delay == reason {
            return;
        }
        self.delay = reason;
        let delay = reason.map(|reason| CrewGoalDelay {
            reason,
            since: Timestamp::now(),
            worker: Some(self.started.lead.named()),
            cause: None,
        });
        self.update(LeadUpdate {
            delay: Some(delay),
            ..LeadUpdate::default()
        })
        .await;
    }

    async fn interrupt(&mut self) {
        self.is_person_heard = false;
        self.has_open_turn = false;
        self.forget_cut_short();
        self.forget_heard();
        let Some(daemon) = self.daemon() else {
            return;
        };
        let stopped = daemon
            .chat
            .interrupt_as_daemon(&self.started.live, key(LEAD_KEY));
        if let Err(error) = stopped.await {
            tracing::warn!(goal = self.slot.goal, code = %error.code, "could not interrupt a goal's conversation");
        }
    }

    async fn status_changed(&mut self, now: &RunnerStatus) -> Option<Next> {
        self.follow_clear(now.is_cleared).await;
        if now.ended.is_some() {
            return Some(self.ended_by_itself().await);
        }
        let need = now.status.need.as_ref();
        self.leads
            .follow_menu(&self.slot, &mut self.menu, need)
            .await;
        if self.is_out_of_reach(now) {
            // Begun again, it can be kept from getting going as at a first start.
            let stuck = now.stuck?;
            if let Some(next) = self.catch_up().await {
                return Some(next);
            }
            return Some(self.not_ready(stuck).await);
        }
        let was_out_of_reach = std::mem::take(&mut self.was_out_of_reach);
        // What holds it in its terminal before it got going is no turn of it.
        let is_held =
            !self.went_live && !now.is_linked && matches!(need, Some(ChatNeed::Terminal { .. }));
        let state = if is_held {
            ConversationState::Idle
        } else {
            now.status.state
        };
        let was_on = self.is_turn_on;
        self.is_turn_on = is_turn(state);
        self.turns.follow(state);
        if self.is_turn_on {
            self.last_activity = Instant::now();
            if !was_on {
                self.again.at = None;
                self.settle_sent().await;
            }
        }
        if now.chat != self.chat {
            self.renamed(now.chat.clone()).await;
        }
        if !self.went_live
            && !now.is_linked
            && let Some(stuck) = now.stuck
        {
            return Some(match self.refused(Some(stuck), None).await {
                Some(next) => next,
                None => self.not_ready(stuck).await,
            });
        }
        // Running once its plugin said `hello`: before that its Claude Code may wait in a
        // prompt nobody sees, such as the folder trust question. With Codex, once its account's
        // server opened the conversation.
        if !self.went_live && now.is_linked {
            self.went_live = true;
            self.delay = None;
            *super::lock(&self.slot.second) = None;
            self.slot.forget_record();
            self.keep_code_mode().await;
            self.update(LeadUpdate {
                state: Some(CrewGoalState::Running),
                delay: Some(None),
                ..LeadUpdate::default()
            })
            .await;
            // Its Linux runs now, where the record may only be.
            self.measure_record();
            self.deliver().await;
        }
        if self.went_live {
            let compacting = now.is_compacting.then_some(CrewGoalDelayReason::Compacting);
            let was_compacting = self.delay == Some(CrewGoalDelayReason::Compacting);
            self.tell_delay(compacting).await;
            if was_compacting && !now.is_compacting {
                self.turns.owes_open_items = true;
                self.measure_record();
            }
            if self.turns.owes_open_items && self.is_turn_on {
                self.deliver().await;
            }
        }
        if was_on && !self.is_turn_on {
            if let Some(next) = self.catch_up().await {
                return Some(next);
            }
            if was_out_of_reach && self.has_open_turn {
                self.turn_was_lost();
            }
            return self.turn_over().await;
        }
        None
    }

    /// Keeps what the conversation was started with as to Code Mode, which Claude Code alone has.
    async fn keep_code_mode(&self) {
        match self.started.lead.provider {
            Provider::Claude => {
                let (goal, session) = (&self.slot.goal, &self.chat.session);
                let is_on = self.started.code_mode.is_on;
                self.leads.keep_code_mode(goal, session, is_on).await;
            }
            Provider::Codex => {}
        }
    }

    /// `/clear` left the goal's conversation for one that has no record until something is said
    /// in it: should the program end before, the goal goes on in a new one, not in the one the
    /// person left.
    async fn follow_clear(&mut self, is_cleared: bool) {
        if self.is_cleared == is_cleared {
            return;
        }
        self.is_cleared = is_cleared;
        if is_cleared {
            self.forget_cut_short();
            self.forget_heard();
        }
        self.leads
            .change_pending(&self.slot.goal, move |pending| {
                if is_cleared {
                    pending.anew.get_or_insert(Anew::Cleared);
                } else if pending.anew == Some(Anew::Cleared) {
                    pending.anew = None;
                }
            })
            .await;
    }

    /// Something was said after a `/clear`, or in a session Claude Code moved on to: the goal goes
    /// on as that one. Or Codex named a new conversation, which went by a stand-in until then.
    async fn renamed(&mut self, chat: ChatRef) {
        self.chat = chat.clone();
        if self.went_live {
            self.keep_code_mode().await;
            self.turns.owes_open_items |= match self.started.lead.provider {
                Provider::Claude => true,
                Provider::Codex => false,
            };
        }
        if let Some(daemon) = self.daemon() {
            self.leads
                .owned
                .goal_session(&daemon, &self.leads.folder, &self.slot.goal, &chat.session)
                .await;
        }
        self.update(LeadUpdate {
            session: Some(chat.session.clone()),
            chat: Some(Some(chat)),
            record: Some(None),
            ..LeadUpdate::default()
        })
        .await;
    }

    /// What came of the conversation's events: a batch is taken in, in order, until one moves
    /// the goal; past events it lost, it is followed anew.
    async fn take_in(&mut self, received: Result<RunnerEvent, RecvError>) -> Option<Next> {
        match received {
            Ok(RunnerEvent::Events { events, .. }) => {
                self.last_activity = Instant::now();
                for event in events.iter() {
                    if let Some(next) = self.event(event).await {
                        return Some(next);
                    }
                }
                None
            }
            Ok(_) => None,
            Err(RecvError::Lagged(_) | RecvError::Closed) => {
                self.events = subscribe(&self.started).await;
                None
            }
        }
    }

    /// Takes in the events the runner gave out until now. It tells where the conversation
    /// stands before it gives out the events that led there (`chat::runner::apply`), so a turn
    /// can be seen over while its end, and what that answered, is still on its way. It answers
    /// nothing before it gave them out: once it answered, they are all here.
    async fn catch_up(&mut self) -> Option<Next> {
        let _ = self.started.live.runner.waiting().await;
        self.take_in_given().await
    }

    /// Takes in the events already given out, waiting for none.
    async fn take_in_given(&mut self) -> Option<Next> {
        let given = self.events.as_ref().map_or(0, broadcast::Receiver::len);
        for _ in 0..given {
            let received = match self.events.as_mut()?.try_recv() {
                Ok(event) => Ok(event),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Lagged(lost)) => Err(RecvError::Lagged(lost)),
                Err(TryRecvError::Closed) => Err(RecvError::Closed),
            };
            if let Some(next) = self.take_in(received).await {
                return Some(next);
            }
        }
        None
    }

    async fn event(&mut self, event: &ChatEvent) -> Option<Next> {
        let body = &event.body;
        self.hear_note(body);
        let item = match body {
            ChatEventBody::ItemAdded { item } => item,
            ChatEventBody::QueueChanged { queue } => {
                self.entered.queued(queue, event.at);
                self.look_at_pictures(queue).await;
                return None;
            }
            ChatEventBody::StatusChanged { status } => {
                self.has_open_turn |= status.turn_started_at.is_some();
                return None;
            }
            _ => return None,
        };
        match &item.body {
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR => {
                self.failure = Some(Failure::of(params));
                None
            }
            ItemBody::Notice { code, .. } if code == notice::TURN_INTERRUPTED => {
                self.is_cut_off = match self.started.lead.provider {
                    // No end follows it.
                    Provider::Claude => false,
                    Provider::Codex => true,
                };
                None
            }
            ItemBody::Notice { code, .. } if code == notice::IMAGE_FAILED => {
                self.is_picture_refused = true;
                None
            }
            ItemBody::TurnEnd { reason, .. } => {
                self.has_open_turn = false;
                let was_heard = std::mem::take(&mut self.is_person_heard) || self.again.owes_answer;
                let is_cut_off = std::mem::take(&mut self.is_cut_off);
                let is_stopped = *reason == TurnEndReason::Stopped && !is_cut_off;
                // The lead's note answers nobody.
                let is_note = self.is_writing_note() && !is_stopped;
                if was_heard && *reason == TurnEndReason::Done && !is_note {
                    self.leads.core.answered(&self.slot.goal);
                }
                let failure = self.failure.take();
                let failed = failure.as_ref().filter(|_| *reason == TurnEndReason::Error);
                if let Some((trouble, until)) = failed.and_then(|failed| self.trouble_of(failed)) {
                    self.settle_begun().await;
                    return Some(self.ran_into(trouble, until).await);
                }
                if is_note {
                    self.go_on_after_note(was_heard);
                } else {
                    let passes = failed.is_some_and(|failed| engine::passes(&failed.words));
                    self.plan_to_go_on(passes || is_cut_off, was_heard);
                }
                if is_stopped {
                    self.stopped().await;
                }
                if *reason == TurnEndReason::Done && std::mem::take(&mut self.started.has_note) {
                    self.leads
                        .change_pending(&self.slot.goal, |pending| pending.note = None)
                        .await;
                }
                self.turns_ended = self.turns_ended.wrapping_add(1);
                self.settle_begun().await;
                self.note_turn_ended(*reason == TurnEndReason::Done);
                // What waited for the turn's end happens now: the next turn may follow before
                // the conversation is seen idle. A switch planned ahead waits until it is seen
                // idle (`planned`), as the person's words may begin that turn.
                if self.close_after_turn
                    || self.leave_after_turn.is_some()
                    || self.anew_after_turn.is_some()
                {
                    self.is_turn_on = false;
                    return self.turn_over().await;
                }
                // News waits for a turn that ended well, so none goes to a lead that cannot
                // take it.
                self.deliver_after_turn().await;
                None
            }
            ItemBody::User {
                text,
                text_total,
                images,
                is_automatic,
                ..
            } => {
                self.saw_row(text);
                if !is_automatic {
                    let row = entered::Row {
                        text,
                        is_cut: text_total.is_some(),
                        images: images.len(),
                    };
                    self.saw(&row, event.at).await;
                }
                None
            }
            ItemBody::Assistant { .. } | ItemBody::Thinking { .. } | ItemBody::Tool(_) => {
                if self.turns.answers(event.at) {
                    self.deliver().await;
                }
                None
            }
            _ => None,
        }
    }
}
