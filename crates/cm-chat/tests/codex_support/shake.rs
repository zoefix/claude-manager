//! A recording that does not come through as it was: lines missing, twice or in another order,
//! and a connection that breaks. What the server has stays as it was recorded.

use cm_chat::codex::past;
use cm_chat_proto::{ChatItem, ItemBody};
use serde_json::json;

use super::history::{only_seen, turn_with};
use super::player::Player;
use super::sample::Line;
use super::turn::Turn;

/// The daemon closes the relay so long after it said that the conversation ends.
const CLOSED_AFTER_MS: i64 = 5_000;

#[derive(Debug, Clone)]
pub enum Slip {
    Lost,
    Twice,
    /// After the line that follows it.
    Late,
    /// The connection breaks before it and is there again after so many lines. The relay may say
    /// so, or be gone at once; the same engine goes on, or the next takes its place.
    Cut {
        lines: usize,
        is_told: bool,
        is_replaced: bool,
    },
}

impl Player<'_> {
    /// The part with a slip at each of the places given, and then long enough for whatever the
    /// engine waits for to be given up. A person does what the client did where that is possible.
    pub fn play_shaken(&mut self, slips: &[(usize, Slip)]) {
        let (sample, part) = (self.sample, self.part);
        self.is_shaken = true;
        self.loses_lines = slips.iter().any(|(_, slip)| matches!(slip, Slip::Lost));
        self.play_to(part.answer);
        // What was asked for last is answered still.
        let answers = part.own.iter().filter_map(|at| sample.other_half(*at));
        let last = answers.chain(part.own.iter().copied()).max();
        let last = last.unwrap_or(part.answer);
        while self.current < last {
            let at = self.current + 1;
            let line = &sample.lines[at];
            let slip = slips.iter().find(|(place, _)| *place == at);
            match slip.map(|(_, slip)| slip) {
                Some(Slip::Lost) if line.is_note() => self.come_to(at),
                Some(Slip::Twice) if line.is_note() || line.is_question() => {
                    self.step(at);
                    if line.link == part.link {
                        self.hear(at);
                        self.serve();
                    }
                }
                Some(Slip::Late) if self.is_told(line) => self.step_late(at),
                Some(Slip::Cut {
                    lines,
                    is_told,
                    is_replaced,
                }) => self.break_off(at + lines, *is_told, *is_replaced),
                _ => self.step(at),
            }
        }
        self.settle();
    }

    fn is_told(&self, line: &Line) -> bool {
        line.is_servers && !line.is_answer() && line.link == self.part.link
    }

    /// The line at `at` comes after the next one of the same connection.
    fn step_late(&mut self, at: usize) {
        let (sample, part) = (self.sample, self.part);
        self.come_to(at);
        while self.current < part.last {
            let next = self.current + 1;
            self.step(next);
            if sample.lines[next].link == part.link {
                break;
            }
        }
        self.hear(at);
        self.serve();
    }

    /// Nothing comes through any more before the line at `until`; then there is a new connection.
    fn break_off(&mut self, until: usize, is_told: bool, is_replaced: bool) {
        if is_told {
            self.harness.feed(json!({ "type": "closed" }));
            self.serve();
        }
        let is_replaced = is_replaced && !self.harness.conversation.is_ended();
        if is_replaced {
            self.harness = self.harness.next_engine();
        }
        self.awaited.clear();
        while self.current < until.min(self.part.last) {
            self.come_to(self.current + 1);
        }
        self.silent.clone_from(&self.part.subagents);
        self.reconnect();
        self.wait_to_be_open();
    }

    /// The connection breaks before the line at `at`. Whoever takes the conversation up then does
    /// so only to end it, and says so as soon as the server has opened it, though the relay cut
    /// the history it told. What ran is stopped, and the relay let go before it is closed.
    pub fn play_to_an_end(&mut self, at: usize) {
        self.is_shaken = true;
        self.play_to(self.part.answer.max(at - 1));
        if self.harness.conversation.is_ended() {
            return;
        }
        // This server tells of a subagent only once an item named it.
        let agents = self.subagents_of(Some(self.thread()));
        let agents = agents["data"].as_array().into_iter().flatten();
        let threads = agents.filter_map(|agent| agent["id"].as_str());
        let running: Vec<String> = threads
            .chain([self.thread()])
            .filter(|thread| self.records.is_running(thread))
            .map(str::to_owned)
            .collect();
        self.harness = self.harness.engine_that_ends();
        self.is_ending = true;
        self.silent.clone_from(&self.part.subagents);
        self.reconnect();
        self.wait(CLOSED_AFTER_MS);
        assert!(self.harness.is_closed, "the relay is not let go");
        for thread in running {
            assert!(self.stopped.contains(&thread), "{thread} runs on");
        }
    }

    /// The commands that run on though their turn is over: until they end the server's history
    /// has nothing of them, and whoever reads it then shows none.
    pub(super) fn gone_on_without_their_turn(&self) -> Vec<String> {
        let turns = self.records.of(self.thread()).iter();
        let over = turns.filter(|turn| !turn.is_running());
        let commands = over.flat_map(|turn| {
            let open = turn.open.iter();
            let commands = open.filter(|item| item["type"] == "commandExecution");
            commands.map(|item| self.as_ours(&turn_with(turn.root(), std::slice::from_ref(item))))
        });
        let rows = commands.flat_map(|turn| past::items(&[turn]));
        rows.map(|item| item.id).collect()
    }

    /// The server is idle, and time passes.
    fn settle(&mut self) {
        let part = self.part;
        if self.silent.contains(self.thread()) {
            // The engine asks for it every second.
            self.wait(1_000);
        }
        for thread in part.thread.iter().chain(&part.subagents) {
            let idle = json!({ "threadId": thread, "status": { "type": "idle" } });
            self.harness.note("thread/status/changed", idle);
            self.serve();
        }
        self.wait(60_000);
    }

    /// Everything that was said and done is in the conversation once at most, as one of the
    /// server's own items.
    pub fn assert_nothing_is_there_twice(&self) {
        let mut turns: Vec<Turn> = self.records.of(self.thread()).to_vec();
        turns.extend_from_slice(self.records.reverted(self.thread()));
        let told: Vec<_> = turns
            .iter()
            .map(|turn| self.as_ours(&turn.tell(true)))
            .collect();
        let mut known: Vec<String> = past::items(&told).into_iter().map(|item| item.id).collect();
        known.extend(only_seen(self));
        let items = self.harness.items();
        let is_said = |item: &&ChatItem| {
            matches!(
                item.body,
                ItemBody::User { .. }
                    | ItemBody::Assistant { .. }
                    | ItemBody::Thinking { .. }
                    | ItemBody::Tool(_)
            )
        };
        for item in items.iter().filter(is_said) {
            assert!(known.contains(&item.id), "not the server's: {item:?}");
        }
        let is_end = |item: &&ChatItem| matches!(item.body, ItemBody::TurnEnd { .. });
        let ends = items.iter().filter(is_end).count();
        assert!(ends <= turns.len(), "{ends} ends of {} turns", turns.len());
    }
}
