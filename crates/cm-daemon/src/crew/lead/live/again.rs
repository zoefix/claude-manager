//! A turn that failed on something that passes by itself, such as a service that holds requests
//! back for a moment, or that was cut off as its program ended under it, leaves a goal with nobody
//! at work: the same lead is told to go on a little later, a few times in a row, as a worker's
//! task is (`crew::run`). What gets the conversation going meanwhile, or the person's stop, comes
//! before that. A lead that takes the goal over before a turn went well goes on in its place, as
//! after any turn cut short.
//!
//! A program that broke off is begun again by itself (`chat::supervisor`), or, with Codex, its
//! server is reached anew: until then nothing is known of the conversation, and what became of the
//! turn under way shows once it is back. Codex may have gone on with it; Claude Code's ended.

use cm_proto::TeamHandoverCause;
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::pending::Handover;
use super::super::prompt;
use super::super::sending::{NEWS_KEY, Sending, Sent, key};
use super::super::start::Started;
use super::Follow;
use crate::chat::runners::RunnerStatus;
use crate::crew::lead_port::LeadUpdate;

#[derive(Default)]
pub(super) struct Again {
    /// Turns that failed so, one after another.
    failed: usize,
    /// When the lead is told to go on; none once it was, or when nothing more is tried.
    pub(super) at: Option<Instant>,
    /// The same as the person reads it, unless `at` was put off.
    due: Option<Timestamp>,
    /// The person's words were in one of them: the turn that ends well in the end answers them.
    pub(super) owes_answer: bool,
    /// A turn was cut short, and none ended otherwise since.
    is_left: bool,
}

/// What a lead that takes a goal over has to go on with, and what of the person's it answers with
/// that: their words in the conversation that came along. A new one is told them again.
pub(super) fn taken_over(started: &Started) -> (Again, Vec<String>) {
    let handover = started.handover.as_ref();
    let unanswered = handover
        .filter(|_| started.is_resumed)
        .map(|handover| handover.unanswered.clone())
        .unwrap_or_default();
    let again = Again {
        owes_answer: !unanswered.is_empty(),
        is_left: handover.is_some_and(|handover| handover.is_interrupted),
        ..Again::default()
    };
    (again, unanswered)
}

impl Follow<'_> {
    /// Whether something waits to be gone on with though no turn is on, by whoever leads the
    /// goal then.
    pub(super) fn is_cut_short(&self) -> bool {
        self.again.is_left || !self.unanswered.is_empty()
    }

    /// The turn this run leaves cut short, the one under way or one before it, for whoever takes
    /// the goal up next: it leaves nobody, so the same lead comes first. That of a note is not
    /// gone on with, only what it put off.
    pub(super) fn unfinished(&self) -> Option<Handover> {
        let is_cut_short = self.is_turn_on && self.has_open_turn && !self.is_writing_note();
        let unfinished = Handover {
            from: None,
            cause: None,
            ..self.handover(TeamHandoverCause::Unavailable, is_cut_short)
        };
        unfinished.is_interrupted.then_some(unfinished)
    }

    /// Whether nothing is known of the conversation just now, its program having broken off after
    /// it got going.
    pub(super) fn is_out_of_reach(&mut self, now: &RunnerStatus) -> bool {
        let is_out = self.went_live && !now.is_linked;
        self.was_out_of_reach |= is_out;
        is_out
    }

    /// The turn under way as its program broke off is over, and the conversation told no end of it.
    /// The lead goes on with it, as after one that failed on something that passes.
    pub(super) fn turn_was_lost(&mut self) {
        let lead = &self.started.lead;
        tracing::warn!(goal = self.slot.goal, instance = %lead.account, provider = ?lead.provider, "a goal's turn ended with its program; its lead goes on with it");
        self.has_open_turn = false;
        self.failure = None;
        let was_heard = std::mem::take(&mut self.is_person_heard) || self.again.owes_answer;
        if self.is_writing_note() {
            self.go_on_after_note(was_heard);
            self.note_turn_ended(false);
        } else {
            self.plan_to_go_on(true, was_heard);
        }
    }

    /// Nothing is left to go on with, and the person waits for no answer.
    pub(super) fn forget_cut_short(&mut self) {
        self.again = Again::default();
        self.unanswered.clear();
    }

    /// The turn of the lead's note ended: what waited before it, and what the person said in it,
    /// waits still. It is this lead's to go on with should nobody take over after all.
    pub(super) fn go_on_after_note(&mut self, was_heard: bool) {
        self.again.owes_answer = was_heard;
        if self.is_cut_short() {
            self.again.at = Some(Instant::now() + self.leads.timing().tick);
        }
    }

    /// A turn ended; `passes`: it did not get through, for something that is over by itself.
    /// `was_heard`: the person waits for its answer. With one that failed after their stop nobody
    /// goes on.
    pub(super) fn plan_to_go_on(&mut self, passes: bool, was_heard: bool) {
        if !passes || self.leads.guard.is_held(&self.slot.goal) {
            self.forget_cut_short();
            return;
        }
        let wait = self.leads.timing().again.get(self.again.failed).copied();
        self.again = Again {
            failed: self.again.failed + 1,
            at: wait.map(|wait| Instant::now() + wait),
            due: wait.and_then(|wait| Timestamp::now().checked_add(wait).ok()),
            owes_answer: was_heard,
            is_left: true,
        };
    }

    /// The goal says when its lead goes on by itself, as long as nothing comes before that.
    pub(super) async fn tell_goes_on(&mut self) {
        let is_next = self.again.at.is_some() && !self.is_turn_on && !self.leads.core.is_paused();
        let due = self.again.due.filter(|due| *due > Timestamp::now());
        let goes_on_at = due.filter(|_| is_next);
        if self.goes_on_at == goes_on_at {
            return;
        }
        self.goes_on_at = goes_on_at;
        self.update(LeadUpdate {
            goes_on_at: Some(goes_on_at),
            ..LeadUpdate::default()
        })
        .await;
    }

    /// The lead is told to go on, unless something else is about to have it do so.
    pub(super) async fn go_on(&mut self) {
        let is_stopped = self.leads.guard.is_held(&self.slot.goal);
        if self.is_turn_on || is_stopped || !self.is_cut_short() {
            self.again.at = None;
            return;
        }
        // Looked at again a little later: what comes before it now may not get the lead going.
        self.again.at = Some(Instant::now() + self.leads.timing().tick);
        // As its news does, it waits until the person lets the work go on.
        if self.leads.core.is_paused() || self.is_handing_over() {
            return;
        }
        let waiting = self.started.live.runner.waiting().await;
        if !waiting.is_ok_and(|waiting| waiting.is_empty()) {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        let key = key(NEWS_KEY);
        let lead = &self.started.lead;
        let text = if self.again.failed > 0 {
            prompt::cut_short(&lead.name)
        } else {
            let cause = Some(TeamHandoverCause::NearlyFull);
            prompt::taken_up_again(&lead.name, lead.provider, cause)
        };
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        if let Err(error) = taken {
            tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation could not be told to go on after a turn cut short");
            return;
        }
        self.again.at = None;
        tracing::info!(
            goal = self.slot.goal,
            failed = self.again.failed,
            "a goal's lead goes on after a turn that was cut short"
        );
        self.went_in(Sent::new(key, text, Sending::News(Vec::new())));
    }
}
