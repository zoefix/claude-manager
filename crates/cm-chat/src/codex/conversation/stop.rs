//! Stopping. The server's `turn/interrupt` ends only what the model says and does: commands it
//! ran go on. So a stop takes three steps, for the conversation and for each of its subagents
//! alike: the turn is interrupted, the commands it still waited for are ended, and the relay
//! tidies up what the sandbox left behind. The end of the conversation goes the same way, and
//! leaves no command running at all. One subagent stops so too, while everything else goes on.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use super::timers::Purpose;
use crate::codex::CodexRequest;
use crate::codex::wire::{list, text};
use crate::conversation::PersonMessages;

/// The server has this long for a step.
const STEP_MS: u64 = 10_000;
/// The caller closes the relay five seconds after it said that the conversation ends.
const CLOSING_MS: u64 = 4_000;
/// How often a turn is asked to stop.
const MAX_TRIES: u8 = 2;

/// What a stop is for, the weightiest last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Why {
    /// Only the subagents that are named: nothing else waits for it.
    Subagent,
    /// The person's message goes at once.
    Message,
    Person,
    /// The conversation ends.
    Closing,
}

/// Where the stop of one thread stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// `turn/interrupt` went: the turn's end follows.
    Interrupting,
    /// Its turn is over. `wanted` are the commands to end of which the server has yet to say
    /// where they run, by their items; so many as `left` were asked to end and have not said so.
    Ending { wanted: Vec<String>, left: usize },
}

impl Step {
    fn is_before_the_end(&self) -> bool {
        matches!(self, Step::Interrupting)
    }

    fn is_done(&self) -> bool {
        matches!(self, Step::Ending { wanted, left: 0 } if wanted.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stopping {
    why: Why,
    threads: BTreeMap<String, Step>,
    tries: u8,
}

impl CodexConversation {
    /// Whether `thread`'s turn is asked to stop.
    pub(super) fn is_stopping(&self, thread: &str) -> bool {
        let step = self
            .stopping
            .as_ref()
            .and_then(|stopping| stopping.threads.get(thread));
        step.is_some_and(Step::is_before_the_end)
    }

    /// Whether the conversation itself is being stopped, and all that it runs.
    pub(super) fn is_stopping_all(&self) -> bool {
        let stopping = self.stopping.as_ref();
        stopping.is_some_and(|stopping| stopping.why > Why::Subagent)
    }

    /// The person's stop. One asked for while a message of theirs waits to be read is for that
    /// message, in a conversation where such a message never waits.
    pub(super) fn stop_for_person(&mut self) {
        let has_message = self.has_unread() || self.queue.has_person();
        let why = if self.person == PersonMessages::AtOnce && has_message {
            Why::Message
        } else {
            Why::Person
        };
        self.stop(why);
    }

    /// Stops every turn that runs, the subagents' too, or the message that is about to begin one.
    pub(super) fn stop(&mut self, why: Why) {
        if let Some(stopping) = &mut self.stopping
            && stopping.why > Why::Subagent
        {
            stopping.why = stopping.why.max(why);
            self.note_reason();
            return;
        }
        // That of a subagent goes on as part of this one.
        let begun = self.stopping.take().map(|stopping| stopping.threads);
        let mut threads: BTreeMap<String, Step> = self
            .threads
            .running()
            .into_iter()
            .map(|(thread, _)| (thread, Step::Interrupting))
            .collect();
        let is_running = threads.contains_key(&self.main);
        if self.stop_going(why, is_running) {
            threads.insert(self.main.clone(), Step::Interrupting);
        }
        if self.may_run_there() {
            // The stop goes on once that is known.
            threads.insert(self.main.clone(), Step::Interrupting);
        }
        for (thread, step) in begun.into_iter().flatten() {
            threads.entry(thread).or_insert(step);
        }
        if threads.is_empty() && !self.is_finding_subagents() {
            return;
        }
        self.stopping = Some(Stopping {
            why,
            threads,
            tries: 1,
        });
        self.note_reason();
        if self.is_open() {
            self.start_timer(Purpose::Stop, STEP_MS);
            self.interrupt_all();
        }
    }

    /// Stops the subagent `thread`, and leaves everything else as it is.
    pub(super) fn stop_subagent(&mut self, thread: &str) {
        if self.is_stopping(thread) {
            return;
        }
        let stopping = self.stopping.get_or_insert(Stopping {
            why: Why::Subagent,
            threads: BTreeMap::new(),
            tries: 1,
        });
        stopping
            .threads
            .insert(thread.to_owned(), Step::Interrupting);
        self.start_timer(Purpose::Stop, STEP_MS);
        self.interrupt(thread);
    }

    fn note_reason(&mut self) {
        let is_for_message = self
            .stopping
            .as_ref()
            .is_some_and(|stopping| stopping.why == Why::Message);
        self.turn.is_for_person = is_for_message && self.person == PersonMessages::AtOnce;
    }

    /// What a stop does with the message on its way, if any: whether the server was given it, so
    /// that its turn is about to begin. One it was not given comes back first in the queue. With
    /// no turn under way to stop instead, whatever waits goes no further by itself, but at the
    /// conversation's end: that is no word on it.
    fn stop_going(&mut self, why: Why, is_running: bool) -> bool {
        let is_kept_back = !is_running && why != Why::Closing;
        match self.going.take_if(|going| !going.is_sent) {
            Some(going) if is_kept_back => {
                self.hold_back(going);
                false
            }
            Some(going) => {
                self.put_back(going, false);
                false
            }
            None => {
                let is_coming = self.going.is_some() || self.is_awaiting_arrival();
                let is_about_to_begin = !is_running && is_coming;
                if is_about_to_begin && is_kept_back {
                    self.queue.hold();
                }
                is_about_to_begin
            }
        }
    }

    /// Asks the server to end every turn that is to stop; one that is over goes on to its
    /// commands.
    fn interrupt_all(&mut self) {
        if !self.is_open() {
            return;
        }
        let Some(stopping) = &self.stopping else {
            return;
        };
        let interrupting: Vec<String> = stopping
            .threads
            .iter()
            .filter(|(_, step)| **step == Step::Interrupting)
            .map(|(thread, _)| thread.clone())
            .collect();
        for thread in interrupting {
            let runs = self
                .threads
                .get(&thread)
                .is_some_and(|known| known.turn.is_some());
            let is_coming = self.is_opening_turn() || self.is_awaiting_arrival();
            if runs || (thread == self.main && is_coming) {
                self.interrupt(&thread);
            } else {
                self.never_ran(&thread);
                self.stop_goes_on(&thread, Vec::new());
            }
        }
    }

    /// Without an id the server stops whatever runs or is about to: a turn cannot be stopped by
    /// its own before `turn/started` told it.
    fn interrupt(&mut self, thread: &str) {
        let running = self
            .threads
            .get(thread)
            .and_then(|known| known.turn.as_ref());
        let turn = running.and_then(|running| running.active.clone());
        self.interrupt_turn(thread, turn.unwrap_or_default());
    }

    fn interrupt_turn(&mut self, thread: &str, turn: String) {
        let params = Map::from_iter([
            ("threadId".to_owned(), json!(thread)),
            ("turnId".to_owned(), json!(turn)),
        ]);
        let thread = thread.to_owned();
        self.ask("turn/interrupt", params, Ask::Interrupt { thread, turn });
    }

    /// A turn of `thread` began while everything is being stopped: it is too. Where only
    /// subagents are, one of them had none yet.
    pub(super) fn stop_newcomer(&mut self, thread: &str) {
        let is_waited_for = self.is_stopping_all() || self.is_stopping(thread);
        let Some(stopping) = self.stopping.as_mut().filter(|_| is_waited_for) else {
            return;
        };
        stopping
            .threads
            .insert(thread.to_owned(), Step::Interrupting);
        if thread == self.main {
            self.note_reason();
        }
        if self.is_open() {
            self.interrupt(thread);
        }
    }

    pub(super) fn on_interrupted(
        &mut self,
        thread: &str,
        turn: &str,
        outcome: Result<&Value, &Value>,
    ) {
        let Err(error) = outcome else {
            // The turn's own end follows.
            return;
        };
        let running = self
            .threads
            .get(thread)
            .and_then(|known| known.turn.as_ref())
            .filter(|running| running.is(turn));
        // One asked for without an id is asked for again as the turn begins.
        let Some(running) = running else { return };
        let is_named = running.active.as_deref() == Some(turn);
        let why = text(error, "message").unwrap_or_default();
        if !is_named {
            self.interrupt(thread);
        } else if why.contains("no active turn") {
            // Its end is on the way, or was missed.
            self.expect_turn_end(thread);
        } else if why.contains("expected active turn") {
            // It goes by an id nobody told of.
            self.interrupt_turn(thread, String::new());
        } else {
            self.leave_running(thread, error);
        }
    }

    /// The server does not stop it, and says why: it goes on.
    fn leave_running(&mut self, thread: &str, why: &Value) {
        if let Some(stopping) = &mut self.stopping {
            stopping.threads.remove(thread);
        }
        if thread == self.main {
            self.turn.is_for_person = false;
        }
        self.subagent_stopped(thread, Err(why));
        self.settle_stop();
    }

    /// The turn of `thread` is over, or none began: next are the commands it waited for,
    /// `ending`; at the conversation's end every command of it.
    pub(super) fn stop_goes_on(&mut self, thread: &str, ending: Vec<String>) {
        if !self.is_stopping(thread) {
            return;
        }
        let Some(stopping) = &mut self.stopping else {
            return;
        };
        let is_closing = stopping.why == Why::Closing;
        let is_any = !is_closing && !ending.is_empty();
        stopping.tries = 1;
        let step = Step::Ending {
            wanted: if is_closing { Vec::new() } else { ending },
            left: usize::from(is_closing),
        };
        stopping.threads.insert(thread.to_owned(), step);
        self.subagent_stopped(thread, Ok(()));
        if is_closing {
            self.clean(thread);
        } else if is_any {
            self.start_timer(Purpose::Stop, STEP_MS);
            self.find_commands(thread, None);
        }
        self.settle_stop();
    }

    fn find_commands(&mut self, thread: &str, cursor: Option<&str>) {
        if !self.is_open() {
            return;
        }
        let mut params = Map::from_iter([("threadId".to_owned(), json!(thread))]);
        if let Some(cursor) = cursor {
            params.insert("cursor".to_owned(), json!(cursor));
        }
        self.ask(
            "thread/backgroundTerminals/list",
            params,
            Ask::StopList(thread.to_owned()),
        );
    }

    pub(super) fn on_stop_list(&mut self, thread: &str, outcome: Result<&Value, &Value>) {
        let step = self
            .stopping
            .as_mut()
            .and_then(|stopping| stopping.threads.get_mut(thread));
        let Some(Step::Ending { wanted, left }) = step else {
            return;
        };
        let Ok(answer) = outcome else {
            // Which of them run nobody knows: none is taken for stopped.
            wanted.clear();
            self.commands_left();
            self.settle_stop();
            return;
        };
        let mut found = Vec::new();
        for one in list(answer, "data") {
            let item = text(one, "itemId").unwrap_or_default();
            if let Some(at) = wanted.iter().position(|wanted| wanted == item)
                && let Some(process) = text(one, "processId")
            {
                wanted.remove(at);
                found.push(process);
            }
        }
        *left += found.len();
        let next = text(answer, "nextCursor").filter(|_| !wanted.is_empty());
        if next.is_none() {
            // Those on no list ended by themselves meanwhile.
            wanted.clear();
        }
        for process in found {
            let params = Map::from_iter([
                ("threadId".to_owned(), json!(thread)),
                ("processId".to_owned(), json!(process)),
            ]);
            self.ask(
                "thread/backgroundTerminals/terminate",
                params,
                Ask::StopOne(thread.to_owned()),
            );
        }
        if next.is_some() {
            self.find_commands(thread, next);
        }
        self.settle_stop();
    }

    /// A command of `thread` ended, or all of them did, or could not be ended.
    pub(super) fn on_stop_step(&mut self, thread: &str) {
        let step = self
            .stopping
            .as_mut()
            .and_then(|stopping| stopping.threads.get_mut(thread));
        if let Some(Step::Ending { left, .. }) = step {
            *left = left.saturating_sub(1);
            self.settle_stop();
        }
    }

    /// Once nothing is left to stop, what waits goes: [`Self::pump`] follows every input. A
    /// subagent that is not found yet may run all the while.
    pub(super) fn settle_stop(&mut self) {
        let is_finding = self.is_stopping_all() && self.is_finding_subagents();
        let Some(stopping) = &mut self.stopping else {
            return;
        };
        stopping.threads.retain(|_, step| !step.is_done());
        if stopping.threads.is_empty() && !is_finding {
            self.stop_is_over();
        }
    }

    fn stop_is_over(&mut self) {
        self.stopping = None;
        self.timers.cancel(&Purpose::Stop);
        self.send_line(json!({ "type": "tidy" }));
        if self.is_closing {
            self.request(CodexRequest::Close);
        }
    }

    /// A step had its time. A turn is asked once more; one that goes on all the same runs, and
    /// the person may ask again. Commands that could not be ended stay on the list of tasks.
    pub(super) fn stop_timed_out(&mut self) {
        let Some(stopping) = &mut self.stopping else {
            return;
        };
        if stopping.why == Why::Closing {
            self.close_now();
            return;
        }
        let is_turn_left = stopping.threads.values().any(Step::is_before_the_end);
        if is_turn_left && stopping.tries < MAX_TRIES {
            stopping.tries += 1;
            self.start_timer(Purpose::Stop, STEP_MS);
            self.interrupt_all();
            return;
        }
        let threads = std::mem::take(&mut stopping.threads);
        for (thread, _) in threads.iter().filter(|(_, step)| step.is_before_the_end()) {
            self.subagent_stopped(thread, Err(&Value::Null));
        }
        if self.is_stopping_all() {
            self.turn.is_for_person = false;
        }
        self.commands_left();
        self.stop_is_over();
    }

    /// Not every command that was to end did.
    pub(super) fn commands_left(&mut self) {
        self.running.list_all_left();
        self.desktop.revision += 1;
    }

    /// The connection is gone in the middle of a stop: what the server was asked to end it may
    /// have ended; the rest is asked for again ([`Self::go_on_stopping`]).
    pub(super) fn forget_stop(&mut self) {
        self.timers.cancel(&Purpose::Stop);
        if self.is_closing {
            if self.stopping.take().is_some() {
                self.request(CodexRequest::Close);
            }
            return;
        }
        if !self.is_stopping_all() {
            // Whoever asked for it is told that it came to nothing.
            self.stopping = None;
        }
        if let Some(stopping) = &mut self.stopping {
            for step in stopping.threads.values_mut() {
                if let Step::Ending { left, .. } = step {
                    *left = 0;
                }
            }
        }
    }

    /// The conversation is open again: a stop from before goes on.
    pub(super) fn go_on_stopping(&mut self) {
        let Some(stopping) = &mut self.stopping else {
            return;
        };
        stopping.tries = 1;
        let mut finding = Vec::new();
        for (thread, step) in &stopping.threads {
            if matches!(step, Step::Ending { wanted, .. } if !wanted.is_empty()) {
                finding.push(thread.clone());
            }
        }
        self.start_timer(Purpose::Stop, STEP_MS);
        for thread in finding {
            self.find_commands(&thread, None);
        }
        self.interrupt_all();
        self.settle_stop();
    }

    /// `Closing`: once nothing of it runs any more the relay may go.
    pub(super) fn close(&mut self) {
        if self.is_closing {
            return;
        }
        self.read_no_further();
        self.is_closing = true;
        let has_sent = self.going.as_ref().is_some_and(|going| going.is_sent);
        let is_idle = self.threads.running().is_empty()
            && !self.running.is_any_running()
            && !has_sent
            && !self.is_awaiting_arrival()
            && !self.is_finding_subagents()
            && self.stopping.is_none();
        if !self.is_open() || is_idle {
            self.stopping = None;
            self.request(CodexRequest::Close);
            return;
        }
        self.stop(Why::Closing);
        let known = self.threads.iter().map(|(thread, _)| thread.clone());
        let mut threads: Vec<String> = known.collect();
        if !threads.contains(&self.main) {
            threads.push(self.main.clone());
        }
        for thread in threads {
            self.clean_at_the_end(&thread);
        }
        self.start_timer(Purpose::Stop, CLOSING_MS);
    }

    /// At the conversation's end the commands of `thread` end too. One whose turn is being
    /// interrupted has them ended after that.
    pub(super) fn clean_at_the_end(&mut self, thread: &str) {
        if !self.is_closing {
            return;
        }
        let stopping = self.stopping.get_or_insert(Stopping {
            why: Why::Closing,
            threads: BTreeMap::new(),
            tries: 1,
        });
        let step = stopping
            .threads
            .entry(thread.to_owned())
            .or_insert(Step::Ending {
                wanted: Vec::new(),
                left: 0,
            });
        if let Step::Ending { wanted, left } = step {
            wanted.clear();
            *left += 1;
            self.clean(thread);
        }
    }

    /// Ends every command of `thread`, a development server too.
    fn clean(&mut self, thread: &str) {
        let params = Map::from_iter([("threadId".to_owned(), json!(thread))]);
        self.ask(
            "thread/backgroundTerminals/clean",
            params,
            Ask::Clean(thread.to_owned()),
        );
    }

    /// The conversation's end waits for no answer any longer.
    fn close_now(&mut self) {
        let left = self.stopping.take().map(|stopping| stopping.threads);
        for (thread, step) in left.into_iter().flatten() {
            if step.is_before_the_end() {
                self.clean(&thread);
            }
        }
        self.send_line(json!({ "type": "tidy" }));
        self.request(CodexRequest::Close);
    }
}
