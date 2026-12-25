//! The official threads heard on the conversation's connection: itself and its subagents, each
//! with a turn of its own, the items that are not over and what its turn waits for.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value;

use crate::codex::waited::Waited;
use crate::codex::wire::{millis, text};

/// Turns that are over are remembered, so that a line heard twice begins none again.
const KEPT_ENDED: usize = 200;
/// Items that are over, of the turn that runs.
const KEPT_DONE: usize = 2000;
/// Subagents kept in mind.
const KEPT_THREADS: usize = 200;

/// The turn a thread runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Running {
    /// The official ids it goes by: a review's is told by two.
    pub(super) ids: Vec<String>,
    /// The one of them the server stops it by. None while only the answer to `turn/start` told of
    /// it: it does not run there yet.
    pub(super) active: Option<String>,
    /// The message that opened it.
    pub(super) opening: Option<String>,
}

impl Running {
    /// The id it was told by first.
    pub(super) fn id(&self) -> &str {
        self.ids.first().map_or("", String::as_str)
    }

    pub(super) fn is(&self, turn: &str) -> bool {
        self.ids.iter().any(|id| id == turn)
    }
}

#[derive(Debug, Default)]
pub(super) struct Thread {
    /// A subagent's name; empty while nobody told it.
    pub(super) name: String,
    /// The server told something of it over this connection.
    pub(super) is_heard: bool,
    /// The conversation's own, which no other one takes the place of.
    pub(super) is_main: bool,
    /// The server had it unloaded: it is taken up once it does something.
    pub(super) is_asleep: bool,
    pub(super) turn: Option<Running>,
    /// The newest last.
    ended: VecDeque<String>,
    pub(super) waited: Waited,
    /// Items that are not over, by turn and id, as last heard.
    open: BTreeMap<(String, String), Value>,
    /// Items of the turn that runs that are over, and when they ended.
    done: VecDeque<(String, String, i64)>,
}

impl Thread {
    pub(super) fn has_ended(&self, turn: &str) -> bool {
        self.ended.iter().any(|id| id == turn)
    }

    pub(super) fn note_ended(&mut self, turn: &str) {
        if !turn.is_empty() && !self.has_ended(turn) {
            self.ended.push_back(turn.to_owned());
            if self.ended.len() > KEPT_ENDED {
                self.ended.pop_front();
            }
        }
    }

    /// Whether a turn of it ran here, or does. One that is only expected did not.
    pub(super) fn has_run(&self) -> bool {
        let is_begun = |running: &Running| running.active.is_some();
        !self.ended.is_empty() || self.turn.as_ref().is_some_and(is_begun)
    }

    pub(super) fn is_running(&self, turn: &str) -> bool {
        self.turn.as_ref().is_some_and(|running| running.is(turn))
    }

    /// `turn/started`, or the history: `turn` runs; whether that is news. A turn told by another
    /// id while one runs is that one.
    pub(super) fn begin(&mut self, turn: &str) -> bool {
        let is_new = self.go_on(turn);
        if let Some(running) = self.turn.as_mut().filter(|running| running.is(turn)) {
            running.active = Some(turn.to_owned());
        }
        is_new
    }

    /// Something of `turn` was heard: it runs; whether that is news.
    pub(super) fn go_on(&mut self, turn: &str) -> bool {
        let is_new = self.expect(turn);
        if let Some(running) = self.turn.as_mut().filter(|running| running.is(turn)) {
            running.active.get_or_insert_with(|| turn.to_owned());
        }
        is_new
    }

    /// `turn` is about to run, as the answer to `turn/start` has it; whether that is news.
    pub(super) fn expect(&mut self, turn: &str) -> bool {
        if self.has_ended(turn) {
            return false;
        }
        match &mut self.turn {
            Some(running) => {
                if !running.is(turn) {
                    running.ids.push(turn.to_owned());
                }
                false
            }
            None => {
                self.turn = Some(Running {
                    ids: vec![turn.to_owned()],
                    active: None,
                    opening: None,
                });
                self.done.clear();
                true
            }
        }
    }

    /// The turn that was expected is not any more. Should it begin all the same, it is followed.
    pub(super) fn give_up(&mut self) {
        self.turn = None;
        self.done.clear();
    }

    /// The turn that ran is over, by every id it was told by.
    pub(super) fn end(&mut self) -> Option<Running> {
        let running = self.turn.take()?;
        for id in &running.ids {
            self.note_ended(id);
        }
        self.done.clear();
        Some(running)
    }

    /// `item/started`; false for one that is over already. An id may begin again in its turn:
    /// that one started after the other ended.
    pub(super) fn open_item(&mut self, turn: &str, item: &Value) -> bool {
        let Some(id) = text(item, "id") else {
            return false;
        };
        let started = millis(item, "startedAtMs").map(|at| at.as_millisecond());
        let last = self
            .done
            .iter()
            .rev()
            .find(|(of, done, _)| of == turn && done == id);
        if last.is_some_and(|(_, _, ended)| started.is_none_or(|started| started < *ended)) {
            return false;
        }
        self.open
            .insert((turn.to_owned(), id.to_owned()), item.clone());
        true
    }

    /// `item/completed`; false for one told so before.
    pub(super) fn close_item(&mut self, turn: &str, item: &Value) -> bool {
        let Some(id) = text(item, "id") else {
            return false;
        };
        let ended = millis(item, "completedAtMs").map_or(i64::MAX, |at| at.as_millisecond());
        let was_open = self
            .open
            .remove(&(turn.to_owned(), id.to_owned()))
            .is_some();
        let is_told = self
            .done
            .iter()
            .any(|(of, done, at)| of == turn && done == id && *at >= ended);
        if is_told && !was_open {
            return false;
        }
        self.done.push_back((turn.to_owned(), id.to_owned(), ended));
        if self.done.len() > KEPT_DONE {
            self.done.pop_front();
        }
        true
    }

    pub(super) fn is_done(&self, turn: &str, item: &str) -> bool {
        self.done
            .iter()
            .any(|(of, done, _)| of == turn && done == item)
    }

    pub(super) fn open(&self, turn: &str, item: &str) -> Option<&Value> {
        self.open.get(&(turn.to_owned(), item.to_owned()))
    }

    pub(super) fn open_mut(&mut self, turn: &str, item: &str) -> Option<&mut Value> {
        self.open.get_mut(&(turn.to_owned(), item.to_owned()))
    }

    /// The items of a turn that runs, as the server's history has them.
    pub(super) fn reread(&mut self, turn: &str, items: &[Value]) {
        self.waited.reread(turn, items);
        for item in items {
            if millis(item, "completedAtMs").is_some() {
                self.close_item(turn, item);
            } else {
                self.open_item(turn, item);
            }
        }
    }

    /// Takes the items of `running` that are not over, in no order.
    pub(super) fn take_open(&mut self, running: &Running) -> Vec<(String, Value)> {
        let of_turn: Vec<(String, String)> = self
            .open
            .keys()
            .filter(|(turn, _)| running.is(turn))
            .cloned()
            .collect();
        of_turn
            .into_iter()
            .filter_map(|key| self.open.remove(&key).map(|item| (key.0, item)))
            .collect()
    }

    fn bytes(&self) -> usize {
        let open: usize = self
            .open
            .iter()
            .map(|((turn, id), item)| {
                turn.len() + id.len() + crate::conversation::memory::value_bytes(item)
            })
            .sum();
        let ended: usize = self.ended.iter().map(String::len).sum();
        open + ended + self.done.len() * 96
    }
}

#[derive(Debug, Default)]
pub(super) struct Threads {
    known: BTreeMap<String, Thread>,
}

impl Threads {
    pub(super) fn get(&self, thread: &str) -> Option<&Thread> {
        self.known.get(thread)
    }

    pub(super) fn get_mut(&mut self, thread: &str) -> Option<&mut Thread> {
        self.known.get_mut(thread)
    }

    /// The thread, heard of now if never before. One that runs nothing gives way to it where
    /// there are too many.
    pub(super) fn of(&mut self, thread: &str) -> &mut Thread {
        if self.known.len() >= KEPT_THREADS && !self.known.contains_key(thread) {
            let idle = self
                .known
                .iter()
                .find(|(_, known)| !known.is_main && known.turn.is_none() && known.open.is_empty())
                .map(|(id, _)| id.clone());
            if let Some(idle) = idle {
                self.known.remove(&idle);
            }
        }
        self.known.entry(thread.to_owned()).or_default()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &Thread)> {
        self.known.iter()
    }

    /// The connection is gone: each has to be taken up again to be heard.
    pub(super) fn connection_lost(&mut self) {
        for thread in self.known.values_mut() {
            thread.is_heard = false;
        }
    }

    /// The threads with a turn that runs, and its id.
    pub(super) fn running(&self) -> Vec<(String, String)> {
        self.known
            .iter()
            .filter_map(|(id, thread)| {
                let turn = thread.turn.as_ref()?;
                Some((id.clone(), turn.id().to_owned()))
            })
            .collect()
    }

    pub(super) fn clear(&mut self) {
        self.known.clear();
    }

    pub(super) fn bytes(&self) -> usize {
        self.known
            .iter()
            .map(|(id, thread)| id.len() + thread.bytes() + 128)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn message(started: i64, completed: Option<i64>) -> Value {
        json!({ "id": "m", "type": "agentMessage", "startedAtMs": started, "completedAtMs": completed })
    }

    #[test]
    fn begins_and_ends_a_turn_once() {
        let mut thread = Thread::default();
        assert!(thread.begin("a"));
        assert!(!thread.begin("a"));
        assert!(thread.end().is_some());
        assert!(!thread.begin("a"), "a line heard twice");
        assert!(thread.end().is_none());
        assert!(thread.begin("b"));
    }

    #[test]
    fn knows_a_review_by_both_its_ids() {
        let mut thread = Thread::default();
        assert!(thread.go_on("told-by-items"));
        assert!(!thread.begin("told-by-the-turn"));
        assert!(!thread.go_on("told-by-items"));
        assert!(thread.is_running("told-by-items") && thread.is_running("told-by-the-turn"));
        let stopped_by = thread.turn.as_ref().and_then(|turn| turn.active.as_deref());
        assert_eq!(stopped_by, Some("told-by-the-turn"));
        thread.end();
        assert!(thread.has_ended("told-by-items") && thread.has_ended("told-by-the-turn"));
    }

    #[test]
    fn a_turn_told_by_the_answer_alone_cannot_be_stopped_by_its_id_yet() {
        let mut thread = Thread::default();
        assert!(thread.expect("t"));
        assert_eq!(
            thread.turn.as_ref().and_then(|turn| turn.active.clone()),
            None
        );
        assert!(!thread.begin("t"));
        assert_eq!(
            thread.turn.as_ref().and_then(|turn| turn.active.as_deref()),
            Some("t")
        );
    }

    #[test]
    fn takes_an_item_again_only_where_it_began_again() {
        let mut thread = Thread::default();
        thread.begin("t");
        assert!(thread.open_item("t", &message(10, None)));
        assert!(thread.close_item("t", &message(10, Some(20))));
        assert!(!thread.open_item("t", &message(10, None)), "heard twice");
        assert!(
            !thread.close_item("t", &message(10, Some(20))),
            "heard twice"
        );
        assert!(thread.is_done("t", "m"));
        assert!(thread.open_item("t", &message(30, None)), "said again");
        assert!(thread.close_item("t", &message(30, Some(40))));
    }

    #[test]
    fn hands_out_only_the_open_items_of_its_turn() {
        let mut thread = Thread::default();
        thread.begin("t");
        thread.open_item("t", &message(1, None));
        thread.open_item("other", &message(1, None));
        let running = thread.end().unwrap();
        assert_eq!(thread.take_open(&running).len(), 1);
        assert!(thread.open("other", "m").is_some());
    }

    #[test]
    fn keeps_the_threads_that_run_something() {
        let mut threads = Threads::default();
        threads.of("a-main").is_main = true;
        threads.of("busy").begin("t");
        for index in 0..KEPT_THREADS * 2 {
            threads.of(&format!("idle-{index}"));
        }
        assert!(threads.get("a-main").is_some() && threads.get("busy").is_some());
        assert!(threads.known.len() <= KEPT_THREADS);
        assert_eq!(threads.running(), [("busy".to_owned(), "t".to_owned())]);
    }
}
