//! The plan the conversation came to last. The server does not wait for what the person says of
//! it: once its turn is over and nothing goes next, the row that holds the plan asks, and their
//! yes goes in a message, as the official app's does. Whatever else comes next in the
//! conversation ends the card, and the plan stands there as it was said.

use cm_chat_proto::{
    CardAnswer, CardState, ChatCommandResult, PermissionModeId, PlanDecision, TurnEndReason,
    ViewerKind, ViewerRef,
};
use serde_json::Value;

use super::CodexConversation;
use super::link::or_now;
use super::send::Outgoing;
use crate::codex::plan;
use crate::codex::rows::row_id;
use crate::codex::wire::{millis, text};
use crate::conversation::{CommandOutcome, CommandRefused};

/// What becomes of the plan the conversation came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// The person is about to be asked about it.
    Ready,
    /// Its card waits.
    Asked,
    /// Nobody is asked: the conversation goes on already, or the person put the card away.
    Left,
}

#[derive(Debug, Clone)]
struct Newest {
    row: String,
    standing: Standing,
}

/// The plan nothing was said after yet.
#[derive(Debug, Default)]
pub(super) struct Plans {
    newest: Option<Newest>,
}

impl Plans {
    fn row_that_is(&self, standing: Standing) -> Option<&str> {
        let newest = self.newest.as_ref();
        let newest = newest.filter(|newest| newest.standing == standing)?;
        Some(&newest.row)
    }

    fn is(&mut self, row: String, standing: Standing) {
        self.newest = Some(Newest { row, standing });
    }

    /// The conversation goes on once the person said how.
    pub(super) fn is_waiting(&self) -> bool {
        let newest = self.newest.as_ref();
        newest.is_some_and(|newest| newest.standing != Standing::Left)
    }

    pub(super) fn is_asked_in(&self, row: &str) -> bool {
        self.row_that_is(Standing::Asked) == Some(row)
    }
}

/// The person's yes to a plan, on its way.
#[derive(Debug, Clone)]
pub(super) struct Yes {
    row: String,
    /// The mode the work goes on in, and the one before it: that is in force again should the yes
    /// not get through.
    then: PermissionModeId,
    before: Option<PermissionModeId>,
}

impl CodexConversation {
    /// `item` of the turn that runs is over. The last plan in a turn is what that comes to.
    pub(super) fn note_plan(&mut self, turn: &str, item: &Value) {
        if text(item, "type") == Some("plan") {
            let id = text(item, "id").unwrap_or_default();
            self.turn.plan = plan::is_whole(item).then(|| row_id(id, turn));
        }
    }

    /// The conversation's own turn is over, and with it the plan it came to if it went through.
    pub(super) fn plan_is_ready(&mut self, reason: TurnEndReason) {
        let plan = self.turn.plan.take();
        if let Some(row) = plan.filter(|_| reason == TurnEndReason::Done) {
            self.pass_plan();
            self.plans.is(row, Standing::Ready);
            self.hold_for_plan();
        }
    }

    /// The history was read: `open` is the row of the plan it ends with, if it does.
    pub(super) fn follow_plan(&mut self, open: Option<String>) {
        let newest = self.plans.newest.as_ref().map(|newest| &newest.row);
        if newest == open.as_ref() {
            return;
        }
        self.pass_plan();
        let Some(row) = open else { return };
        if self.is_saying_yes_to(&row) {
            return;
        }
        // One said here that the history has no more was taken back since.
        self.show_words(&row);
        let standing = if self.controls.is_planning() {
            Standing::Ready
        } else {
            Standing::Left
        };
        self.plans.is(row, standing);
        self.hold_for_plan();
    }

    /// The daemon's own messages do not go on from a plan before the person said how, unless a
    /// message of theirs does.
    fn hold_for_plan(&mut self) {
        let mut own = self.queue.entries().iter().filter(|entry| entry.is_person);
        let goes_on = own.next().is_some_and(|entry| !entry.is_failed);
        if self.plans.is_waiting() && !goes_on {
            self.queue.hold_daemons();
        }
    }

    /// Asks the person about the plan that is ready, unless a message goes on from it already.
    pub(super) fn ask_about_plan(&mut self) {
        let Some(row) = self.plans.row_that_is(Standing::Ready).map(str::to_owned) else {
            return;
        };
        if !self.is_open() || self.is_closing || self.is_stopping_all() {
            return;
        }
        if self.is_busy() || !self.items.contains(&row) {
            self.plans.is(row, Standing::Left);
        } else {
            self.show_plan(&row, CardState::Pending);
            self.plans.is(row, Standing::Asked);
        }
    }

    /// Whether the person's yes to the plan in `row` is on its way.
    fn is_saying_yes_to(&self, row: &str) -> bool {
        let given = self.steered.iter().map(|steered| &steered.sent);
        let mut yeses = given
            .chain(&self.going)
            .filter_map(|sent| sent.yes.as_ref());
        yeses.any(|yes| yes.row == row)
    }

    /// The plan in `row` stands as it was said.
    fn show_words(&mut self, row: &str) {
        self.change_item(row, |entry| {
            let asked = plan::card_of(&entry.item.body, CardState::Pending);
            if let Some(words) = asked.as_ref().and_then(plan::words_of) {
                entry.item.body = words;
            }
        });
    }

    fn show_plan(&mut self, row: &str, state: CardState) {
        self.change_item(row, |entry| {
            if let Some(card) = plan::card_of(&entry.item.body, state) {
                entry.item.body = card;
            }
        });
    }

    /// The conversation goes on with `item`: nobody is asked about the plan before it any more.
    pub(super) fn plan_is_passed(&mut self, item: &Value) {
        if plan::is_yes(item)
            && let Some(Newest { row, .. }) = self.plans.newest.take()
        {
            // Said in another app, or typed.
            let at = or_now(millis(item, "startedAtMs"), self.now);
            self.show_plan(&row, plan::approved(at));
        }
        self.pass_plan();
    }

    fn pass_plan(&mut self) {
        self.stop_asking();
        self.plans.newest = None;
    }

    /// Where its card waits, the plan stands again as it was said.
    fn stop_asking(&mut self) {
        let Some(row) = self.plans.row_that_is(Standing::Asked).map(str::to_owned) else {
            return;
        };
        self.show_words(&row);
        self.plans.is(row, Standing::Left);
    }

    /// What the person says of the plan. A yes goes in the mode it names; words go as if they
    /// were typed, and the conversation goes on planning.
    pub(super) fn answer_plan(
        &mut self,
        key: &str,
        viewer: &ViewerRef,
        kind: ViewerKind,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let CardAnswer::Plan { decision } = &answer else {
            return Err(CommandRefused::AnswerMismatch);
        };
        if !self.is_open() || self.is_busy() || self.is_stopping_all() {
            // Nobody there hears it now, or something else goes next.
            return Err(CommandRefused::NotReady);
        }
        match decision {
            PlanDecision::Approve { then } if plan::THEN.contains(then) => {
                let then = *then;
                let state = CardState::Answered {
                    answer,
                    by: kind,
                    at: self.now,
                    viewer: Some(viewer.clone()),
                    label: None,
                };
                self.say_yes(key, then, state)?;
            }
            PlanDecision::KeepPlanning { note } if note.trim().is_empty() => {
                self.stop_asking();
                self.queue.release_held();
            }
            PlanDecision::KeepPlanning { note } => {
                self.controls.set_mode(PermissionModeId::Plan)?;
                self.send_words(key, note)?;
            }
            PlanDecision::Approve { .. } | PlanDecision::Unknown => {
                return Err(CommandRefused::AnswerMismatch);
            }
        }
        Ok(ChatCommandResult::Done)
    }

    fn say_yes(
        &mut self,
        key: &str,
        then: PermissionModeId,
        state: CardState,
    ) -> Result<(), CommandRefused> {
        let before = self.controls.mode();
        self.controls.set_mode(then)?;
        let Newest { row, .. } = self.plans.newest.take().ok_or(CommandRefused::NoCard)?;
        self.show_plan(&row, state);
        let entry = self.queue_entry(key, plan::YES, Vec::new());
        self.begin_sending(Outgoing {
            yes: Some(Yes { row, then, before }),
            ..Outgoing::alone(entry)
        });
        Ok(())
    }

    /// The person's yes did not get through: the plan asks again.
    pub(super) fn yes_came_back(&mut self, yes: Yes) {
        if self.controls.mode() == Some(yes.then) {
            self.controls.go_back_to(yes.before);
        }
        self.show_plan(&yes.row, CardState::Pending);
        self.plans.is(yes.row, Standing::Asked);
        if self.is_turn_running() {
            // Somebody else's, which goes on from it.
            self.stop_asking();
        }
    }

    /// The conversation ends here: nobody is asked about a plan any more. Whether a yes still got
    /// through the history tells.
    pub(super) fn leave_plan(&mut self) {
        self.going = self.going.take().filter(|going| going.yes.is_none());
        self.steered.retain(|steered| steered.sent.yes.is_none());
        self.pass_plan();
    }
}
