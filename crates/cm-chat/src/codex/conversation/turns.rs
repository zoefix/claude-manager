//! Turns: their start, whoever opened them, and their end with what they changed and took. The
//! conversation's own are drawn; its subagents' are followed for what they ask and run.

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::{FileChange, ItemBody, Timestamp, ToolState, TurnEndReason};
use serde_json::{Value, json};

use super::CodexConversation;
use super::rows::Drawn;
use super::steer::Steered;
use super::timers::Purpose;
use crate::codex::ending::{self, Heard};
use crate::codex::rows::{Place, Row, rows_of};
use crate::codex::wire::{seconds, text};
use crate::conversation::PersonMessages;
use crate::conversation::turn::note_change;

/// A thread that says it is idle has this long to say how its turn ended.
const TURN_END_MS: u64 = 2_000;

/// The conversation's own turn, the one that runs or ran last.
#[derive(Debug, Default)]
pub(super) struct Turn {
    /// While it runs.
    pub(super) started_at: Option<Timestamp>,
    /// The server compacts or reviews: it takes neither a message nor a new turn.
    pub(super) is_closed: bool,
    pub(super) is_review: bool,
    /// It would not take a message for its next step: what waits goes once it is over.
    pub(super) refuses_steer: bool,
    /// Why a hook turned a message for it away: that ends it, as if it went through.
    pub(super) turned_away: Option<String>,
    /// It showed something.
    pub(super) has_rows: bool,
    /// It is stopped only so that the person's message is answered at once.
    pub(super) is_for_person: bool,
    /// What it wrote, by the row that says so.
    files: Vec<(String, Option<FileChange>)>,
    /// The row of the plan it came to so far.
    pub(super) plan: Option<String>,
    /// The error the server told before the turn's end.
    pub(super) error: Option<Value>,
    pub(super) has_unseen_end: bool,
    /// So had the one before it.
    had_unseen_end: bool,
    /// The last turn ended in an error.
    pub(super) has_failed: bool,
}

impl Turn {
    /// Notes the file a row says was written, or that it was not after all.
    pub(super) fn note_files(&mut self, row: &Row) {
        if self.started_at.is_none() {
            return;
        }
        let ItemBody::Tool(call) = &row.body else {
            return;
        };
        let change = (call.state == ToolState::Done)
            .then(|| call.file_change.clone())
            .flatten();
        match self.files.iter_mut().find(|(id, _)| *id == row.id) {
            Some((_, known)) => *known = change,
            None if call.name == "Write" || call.name == "Edit" => {
                self.files.push((row.id.clone(), change));
            }
            None => {}
        }
    }

    /// The files it wrote, each once.
    fn take_files(&mut self) -> Vec<FileChange> {
        let mut files = Vec::new();
        for (_, change) in std::mem::take(&mut self.files) {
            if let Some(change) = change {
                note_change(&mut files, change);
            }
        }
        files
    }

    /// Nobody has seen how the last turn that showed something ended: one that does not, as a
    /// compaction, leaves that as it is.
    pub(super) fn is_end_unseen(&self) -> bool {
        self.has_unseen_end || (self.had_unseen_end && !self.has_rows)
    }

    pub(super) fn is_seen(&mut self) {
        self.has_unseen_end = false;
        self.had_unseen_end = false;
    }

    /// The conversation can no longer be followed.
    pub(super) fn fell_back(&mut self) {
        *self = Self {
            has_failed: self.has_failed,
            has_unseen_end: self.is_end_unseen(),
            ..Self::default()
        };
    }
}

impl CodexConversation {
    pub(super) fn is_turn_running(&self) -> bool {
        self.threads
            .get(&self.main)
            .is_some_and(|main| main.turn.is_some())
    }

    pub(super) fn on_turn_started(&mut self, thread: &str, params: &Value) {
        let turn = params.get("turn").unwrap_or(&Value::Null);
        let Some(id) = text(turn, "id") else {
            return;
        };
        let known = self.threads.of(thread);
        let is_other = known.turn.is_some() && !known.is_running(id) && !known.has_ended(id);
        if is_other && self.timers.is_waiting(&Purpose::TurnEnd(thread.to_owned())) {
            // The one before it ended, and nobody said how.
            self.turn_end_timed_out(thread);
        }
        if thread == self.main {
            let is_ours = self.is_opening_turn();
            self.main_turn_begins(id, seconds(turn, "startedAt"), is_ours);
            self.turn_has_come();
        } else if self.threads.of(thread).begin(id) {
            self.timers.cancel(&Purpose::TurnEnd(thread.to_owned()));
            self.subagent_runs(thread);
        }
        if self.threads.of(thread).is_running(id) {
            self.stop_newcomer(thread);
        }
    }

    /// `turn` of the conversation itself runs.
    pub(super) fn main_turn_begins(
        &mut self,
        turn: &str,
        started_at: Option<Timestamp>,
        is_ours: bool,
    ) {
        let main = self.main.clone();
        if self.threads.of(&main).begin(turn) {
            self.follow_turn(started_at, is_ours);
        }
    }

    /// The answer to our `turn/start`: `turn` is about to run.
    pub(super) fn main_turn_expected(&mut self, turn: &str, started_at: Option<Timestamp>) {
        let main = self.main.clone();
        if self.threads.of(&main).expect(turn) {
            self.follow_turn(started_at, true);
        }
    }

    pub(super) fn follow_turn(&mut self, started_at: Option<Timestamp>, is_ours: bool) {
        self.timers.cancel(&Purpose::TurnEnd(self.main.clone()));
        self.turn = Turn {
            started_at: Some(started_at.unwrap_or(self.now)),
            had_unseen_end: self.turn.is_end_unseen(),
            ..Turn::default()
        };
        let main = self.threads.get(&self.main);
        let running = main.and_then(|main| main.turn.as_ref());
        let id = running.map(|running| running.id().to_owned());
        self.last_turn = id.filter(|id| !id.is_empty());
        self.usage.begin_turn();
        self.controls.turn_started(is_ours);
    }

    pub(super) fn on_turn_completed(&mut self, thread: &str, params: &Value) {
        let turn = params.get("turn").unwrap_or(&Value::Null);
        let Some(id) = text(turn, "id") else {
            return;
        };
        let known = self.threads.of(thread);
        if known.has_ended(id) {
            return;
        }
        if known.turn.is_none() {
            // Its start was never heard, nor anything of it: all there is to say is why.
            known.note_ended(id);
            if thread == self.main {
                self.tell_why(turn);
            }
            return;
        }
        known.note_ended(id);
        self.turn_is_over(thread, turn);
    }

    /// What went wrong with a turn that showed nothing, as the history tells it.
    fn tell_why(&mut self, turn: &Value) {
        for row in ending::end_rows(turn, Vec::new(), &Heard::default()) {
            if !matches!(row.body, ItemBody::TurnEnd { .. }) {
                self.put_row(row);
            }
        }
    }

    pub(super) fn turn_is_over(&mut self, thread: &str, turn: &Value) {
        self.timers.cancel(&Purpose::TurnEnd(thread.to_owned()));
        if thread == self.main {
            self.finish_turn(turn);
        } else {
            self.finish_subagents_turn(thread, turn, self.now);
        }
    }

    pub(super) fn on_thread_status(&mut self, thread: &str, params: &Value) {
        let status = params.get("status").and_then(|status| text(status, "type"));
        let is_idle = matches!(status, Some("idle" | "systemError" | "notLoaded"));
        let runs = self
            .threads
            .get(thread)
            .is_some_and(|known| known.turn.is_some());
        if is_idle && runs {
            self.expect_turn_end(thread);
        }
        if status == Some("active") {
            self.wake_subagent(thread);
        }
    }

    pub(super) fn expect_turn_end(&mut self, thread: &str) {
        self.start_timer(Purpose::TurnEnd(thread.to_owned()), TURN_END_MS);
    }

    /// The thread is idle, and its turn's end never came: it is over all the same.
    pub(super) fn turn_end_timed_out(&mut self, thread: &str) {
        let Some(id) = self
            .threads
            .get(thread)
            .and_then(|known| known.turn.as_ref())
            .map(|running| running.id().to_owned())
        else {
            return;
        };
        let status = match (&self.turn.error, self.is_stopping(thread)) {
            (_, true) => "interrupted",
            _ if thread != self.main => "completed",
            (Some(_), false) => "failed",
            (None, false) => "completed",
        };
        self.turn_is_over(thread, &json!({ "id": id, "status": status }));
    }

    /// The commands of `thread`'s turn a stop ends: those the model still waits for.
    pub(super) fn ended_by_stop(&self, thread: &str) -> Vec<String> {
        if !self.is_stopping(thread) {
            return Vec::new();
        }
        let Some(known) = self.threads.get(thread) else {
            return Vec::new();
        };
        let running = known.turn.as_ref().map_or(&[][..], |running| &running.ids);
        running
            .iter()
            .flat_map(|turn| known.waited.of(turn))
            .collect()
    }

    fn finish_turn(&mut self, turn: &Value) {
        let main = self.main.clone();
        let is_stopped = self.is_stopping(&main);
        let ending = self.ended_by_stop(&main);
        let Some(running) = self.threads.of(&main).end() else {
            return;
        };
        self.recovery_over();
        self.close_streams();
        let turn = &self.with_error(turn);
        let reason = ending::reason_of(turn);
        self.settle_items(&running, reason, &ending);
        self.subagents.unstarted_are_over(None, self.now);
        let left_running = running
            .ids
            .iter()
            .map(|id| self.running.turn_over(id, &ending))
            .sum();
        self.desktop.compacting_since = None;
        self.desktop.revision += 1;
        self.cancel_cards(&main);
        let heard = Heard {
            limit: self.usage.used_up(self.now),
            tokens: self.usage.turn_tokens(),
            is_stopped,
            left_running,
            is_for_person: self.turn.is_for_person,
        };
        let limit = limit_of(turn, heard.limit.as_ref());
        let files = self.turn.take_files();
        // One that showed nothing gets no end, as in the history.
        let has_rows = self.turn.has_rows;
        for row in ending::end_rows(turn, files, &heard) {
            if has_rows || !matches!(row.body, ItemBody::TurnEnd { .. }) {
                self.put_row(row);
            }
        }
        self.turn_went(reason, limit);
        self.stop_goes_on(&main, ending);
    }

    /// The official turn, with the error the server told apart from it.
    fn with_error(&self, turn: &Value) -> Value {
        let mut turn = turn.clone();
        let is_missing = turn.get("error").is_none_or(Value::is_null);
        if let (true, Some(error), Some(fields)) =
            (is_missing, &self.turn.error, turn.as_object_mut())
            && fields.get("status") == Some(&json!("failed"))
        {
            fields.insert("error".to_owned(), error.clone());
        }
        turn
    }

    /// What was open when the turn ended, but for its words, which [`Self::close_streams`] ends: a
    /// command goes on without it, or ends with the stop; anything else came to nothing.
    fn settle_items(
        &mut self,
        running: &super::threads::Running,
        reason: TurnEndReason,
        ending: &[String],
    ) {
        let main = self.main.clone();
        let left = if reason == TurnEndReason::Stopped {
            ToolState::Stopped
        } else {
            ToolState::Error
        };
        for (turn, item) in self.threads.of(&main).take_open(running) {
            if matches!(
                text(&item, "type"),
                Some("agentMessage" | "plan" | "reasoning")
            ) {
                continue;
            }
            let id = text(&item, "id").unwrap_or_default();
            let is_ended = ending.iter().any(|ended| ended == id);
            let place = Place {
                turn: &turn,
                is_opening: running.opening.as_deref() == Some(id),
                is_over: true,
                is_review: self.turn.is_review,
            };
            for mut row in rows_of(&item, place) {
                if let ItemBody::Tool(call) = &mut row.body
                    && (is_ended || call.state == ToolState::Running)
                {
                    call.state = if is_ended { ToolState::Stopped } else { left };
                    call.ended_at = Some(self.now);
                }
                self.draw(row, Drawn::IfKnown);
            }
        }
    }

    /// A turn whose end was not heard, but read from the history, which has its rows, if any.
    /// `ending` are the commands that end with it.
    pub(super) fn turn_ended_unheard(&mut self, turn: &Value, has_rows: bool, ending: Vec<String>) {
        let main = self.main.clone();
        self.recovery_over();
        self.subagents.unstarted_are_over(None, self.now);
        self.desktop.compacting_since = None;
        self.desktop.revision += 1;
        self.cancel_cards(&main);
        self.turn.has_rows = has_rows;
        let limit = limit_of(turn, self.usage.used_up(self.now).as_ref());
        self.turn_went(ending::reason_of(turn), limit);
        self.stop_goes_on(&main, ending);
    }

    /// The turn the server said it would begin never did.
    pub(super) fn turn_never_began(&mut self) {
        let main = self.main.clone();
        self.threads.of(&main).give_up();
        self.last_turn = None;
        self.turn.fell_back();
        self.controls.turn_ended();
        self.take_back_steered(None);
    }

    /// The conversation's own turn is over: what waited for that.
    fn turn_went(&mut self, reason: TurnEndReason, limit: Option<DesktopUsageLimit>) {
        self.last_turn = None;
        self.turn.started_at = None;
        self.turn.has_unseen_end |= self.turn.has_rows;
        self.turn.has_failed = reason == TurnEndReason::Error;
        self.controls.turn_ended();
        self.timers.cancel(&Purpose::Arrival);
        // The answer that the server took it may still be on its way.
        if let Some(opening) = self.going.take_if(|going| going.is_sent && !going.is_steer) {
            self.steered.push(Steered::new(opening, self.now));
        }
        self.take_back_steered(Some(reason));
        if reason == TurnEndReason::Stopped && self.person == PersonMessages::AtOnce {
            // The daemon's own messages start no turn before the person's next word.
            self.queue.hold_daemons();
        }
        self.plan_is_ready(reason);
        self.follow_limit(reason, limit);
    }

    /// A turn that ran here and that the history does not know as running any more. One the server
    /// only said it would begin may do so yet ([`Self::settle_going`]).
    pub(super) fn turn_left_out(&mut self, turns: &[Value]) {
        let main = self.main.clone();
        let Some(known) = self.threads.get(&main).and_then(|main| main.turn.clone()) else {
            return;
        };
        let is_there = turns
            .iter()
            .any(|turn| text(turn, "id").is_some_and(|id| known.is(id)));
        if !is_there && known.active.is_some() {
            let gone = json!({ "id": known.id(), "status": "interrupted" });
            self.turn_is_over(&main, &gone);
        }
    }
}

/// The used-up limit that ended `turn`.
fn limit_of(turn: &Value, heard: Option<&DesktopUsageLimit>) -> Option<DesktopUsageLimit> {
    if ending::reason_of(turn) != TurnEndReason::Error {
        return None;
    }
    ending::failure_of(turn.get("error").unwrap_or(&Value::Null), heard).limit
}
