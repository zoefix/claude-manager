//! The conversation's subagents: official threads of their own, heard over the same connection.
//! What they do is a task of the panel's, what they ask a card, and they stop with the
//! conversation or by themselves. One is known by the item of its starter that names it. After a
//! new connection the server tells nothing more of those that run already, not even what they
//! wait for, until each is taken up by itself.

use cm_chat_proto::{Timestamp, ToolState, TurnEndReason};
use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use super::threads::Thread;
use crate::codex::ending::reason_of;
use crate::codex::subagents::{Of, ended_at};
use crate::codex::wire::{list, text};

/// Subagents looked through after a new connection, the newest first; few are ever loaded.
const LISTED: u32 = 50;

/// The last part of the path a subagent goes by among the others.
fn name_in(path: &str) -> Option<&str> {
    path.rsplit('/').next().filter(|name| !name.is_empty())
}

/// What the server's list calls it.
fn listed_name(thread: &Value) -> Option<&str> {
    let path = thread.pointer("/source/subAgent/thread_spawn/agent_path");
    path.and_then(Value::as_str)
        .and_then(name_in)
        .or_else(|| text(thread, "agentNickname"))
}

impl CodexConversation {
    /// An item of `thread` that names a subagent: from now on what that says is heard. One that
    /// starts it is a task at once where it is heard live, and from the history once it is known
    /// to run.
    pub(super) fn note_subagent(&mut self, thread: &str, turn: &str, item: &Value, is_live: bool) {
        let of = Of {
            agent: Some(thread).filter(|thread| *thread != self.main),
            turn,
        };
        let is_news = if is_live {
            self.subagents.starts(of, item)
        } else {
            self.subagents.started_before(of, item)
        };
        self.desktop.revision += u64::from(is_news);
        match text(item, "type") {
            Some("subAgentActivity") => {
                if let Some(thread) = text(item, "agentThreadId") {
                    let name = text(item, "agentPath").and_then(name_in);
                    self.name_subagent(thread, name);
                }
            }
            Some("collabAgentToolCall") => {
                for thread in list(item, "receiverThreadIds")
                    .iter()
                    .filter_map(Value::as_str)
                {
                    self.name_subagent(thread, None);
                }
            }
            _ => {}
        }
    }

    fn name_subagent(&mut self, thread: &str, name: Option<&str>) {
        if thread == self.main {
            return;
        }
        let known = self.threads.of(thread);
        if let Some(name) = name {
            name.clone_into(&mut known.name);
        }
    }

    /// The subagents that the server has loaded are taken up too, those of subagents among them.
    pub(super) fn find_subagents(&mut self) {
        let params = Map::from_iter([
            ("ancestorThreadId".to_owned(), json!(self.main)),
            ("limit".to_owned(), json!(LISTED)),
        ]);
        self.ask("thread/list", params, Ask::Subagents);
    }

    /// Whether some of them may run that are not known to.
    pub(super) fn is_finding_subagents(&self) -> bool {
        let is_one = |ask: &Ask| matches!(ask, Ask::Subagents | Ask::Join(_));
        self.asks.values().any(is_one)
    }

    pub(super) fn on_subagents(&mut self, outcome: Result<&Value, &Value>) {
        for thread in outcome.map_or(&[][..], |answer| list(answer, "data")) {
            let Some(id) = text(thread, "id").filter(|id| *id != self.main) else {
                continue;
            };
            let is_named = self
                .threads
                .get(id)
                .is_some_and(|known| !known.name.is_empty());
            let name = listed_name(thread).filter(|_| !is_named);
            self.name_subagent(id, name);
            let status = thread.get("status").and_then(|status| text(status, "type"));
            if matches!(status, Some("active" | "idle")) {
                self.join(id);
            } else {
                self.threads.of(id).is_asleep = true;
            }
        }
        self.subagent_found();
    }

    /// One that was not loaded as the others were taken up has something to do again.
    pub(super) fn wake_subagent(&mut self, thread: &str) {
        let is_asleep = |known: &mut Thread| std::mem::take(&mut known.is_asleep);
        if self.threads.get_mut(thread).is_some_and(is_asleep) {
            self.join(thread);
        }
    }

    fn join(&mut self, thread: &str) {
        let params = Map::from_iter([
            ("threadId".to_owned(), json!(thread)),
            ("excludeTurns".to_owned(), json!(true)),
            ("approvalsReviewer".to_owned(), json!("user")),
            (
                "initialTurnsPage".to_owned(),
                json!({ "limit": 1, "itemsView": "full" }),
            ),
        ]);
        self.ask("thread/resume", params, Ask::Join(thread.to_owned()));
    }

    /// A subagent is heard from now on, and asks again what it waits for.
    pub(super) fn on_joined(&mut self, thread: &str, outcome: Result<&Value, &Value>) {
        if let Ok(answer) = outcome {
            let page = answer.get("initialTurnsPage");
            let newest = page.and_then(|page| list(page, "data").first());
            self.go_on_with_subagent(thread, newest);
            self.clean_at_the_end(thread);
            self.find_still_running(thread);
        }
        self.subagent_found();
    }

    /// `newest` is the last turn of `thread`, in the history the server has of it.
    fn go_on_with_subagent(&mut self, thread: &str, newest: Option<&Value>) {
        self.threads.of(thread).is_heard = true;
        let id = newest.and_then(|turn| text(turn, "id")).unwrap_or_default();
        let is_same = !id.is_empty() && self.threads.of(thread).is_running(id);
        if !is_same {
            // How the turn before it ended went by unheard.
            self.finish_subagents_turn(thread, &Value::Null, self.now);
        }
        let Some(turn) = newest.filter(|_| !id.is_empty()) else {
            return;
        };
        if text(turn, "status") == Some("inProgress") {
            self.subagent_goes_on(thread, id, turn);
        } else {
            self.subagent_went(thread, id, turn, is_same);
        }
    }

    /// `turn` of `thread` runs, and what of it is known is what the history has.
    fn subagent_goes_on(&mut self, thread: &str, id: &str, turn: &Value) {
        let items = list(turn, "items");
        let known = self.threads.of(thread);
        let is_news = known.begin(id);
        known.reread(id, items);
        self.note_commands(thread, id, items);
        if is_news {
            self.subagent_runs(thread);
        }
        self.reread_subagent(thread, id, turn);
        if is_news {
            self.stop_newcomer(thread);
        }
    }

    /// `turn` of `thread` ended while nobody listened, one that ran here, `was_known`, or one
    /// after it. Of a subagent nobody saw run here there is nothing to change.
    fn subagent_went(&mut self, thread: &str, id: &str, turn: &Value, was_known: bool) {
        let at = ended_at(turn).unwrap_or(self.now);
        if was_known {
            self.threads.of(thread).reread(id, list(turn, "items"));
            self.reread_subagent(thread, id, turn);
            self.finish_subagents_turn(thread, turn, at);
        } else if self.subagents.is_known(thread) && !self.threads.of(thread).has_ended(id) {
            self.threads.of(thread).note_ended(id);
            self.subagent_runs(thread);
            self.reread_subagent(thread, id, turn);
            self.subagents.ends(thread, turn, at);
        }
    }

    fn reread_subagent(&mut self, thread: &str, id: &str, turn: &Value) {
        for item in list(turn, "items") {
            self.note_subagent(thread, id, item, false);
        }
        self.subagents.rereads(thread, turn, self.now);
        self.desktop.revision += 1;
    }

    /// A turn of `thread` runs that did not a moment ago.
    pub(super) fn subagent_runs(&mut self, thread: &str) {
        let known = self.threads.get(thread);
        let name = known.map_or("", |known| known.name.as_str());
        self.subagents.runs(thread, name, self.now);
        self.desktop.revision += 1;
    }

    /// An item of `thread` as it stands; `is_over` once its turn is.
    pub(super) fn subagent_does(&mut self, thread: &str, turn: &str, item: &Value, is_over: bool) {
        if self.subagents.does(thread, (turn, is_over), item, self.now) {
            self.desktop.revision += 1;
        }
    }

    /// One that was to stop, and of which no turn is known: it is shown to run no longer.
    pub(super) fn never_ran(&mut self, thread: &str) {
        let stopped = json!({ "status": "interrupted" });
        self.subagents.ends(thread, &stopped, self.now);
        self.desktop.revision += 1;
    }

    /// One more of them is known. After the last, whichever ran before the connection was lost
    /// and is not among them runs no more.
    fn subagent_found(&mut self) {
        if !self.is_finding_subagents() {
            for (thread, _) in self.threads.running() {
                let is_heard = self
                    .threads
                    .get(&thread)
                    .is_some_and(|known| known.is_heard);
                if thread != self.main && !is_heard {
                    let gone = json!({ "status": "interrupted" });
                    self.finish_subagents_turn(&thread, &gone, self.now);
                }
            }
        }
        self.await_asked_again();
        self.settle_stop();
    }

    /// The turn of `thread` is over since `at`, as `turn` has it.
    pub(super) fn finish_subagents_turn(&mut self, thread: &str, turn: &Value, at: Timestamp) {
        let ending = self.ended_by_stop(thread);
        let Some(running) = self.threads.of(thread).end() else {
            return;
        };
        let left = match reason_of(turn) {
            TurnEndReason::Stopped => ToolState::Stopped,
            _ => ToolState::Error,
        };
        for (id, item) in self.threads.of(thread).take_open(&running) {
            let is_ended = text(&item, "id").is_some_and(|id| ending.iter().any(|one| one == id));
            self.subagents
                .leaves(thread, &id, &item, (is_ended, left), at);
        }
        self.subagents.ends(thread, turn, at);
        self.subagents.unstarted_are_over(Some(thread), at);
        for id in &running.ids {
            self.running.turn_over(id, &ending);
        }
        self.desktop.revision += 1;
        self.cancel_cards(thread);
        self.stop_goes_on(thread, ending);
    }
}
