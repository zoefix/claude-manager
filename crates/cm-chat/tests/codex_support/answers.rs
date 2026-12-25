//! What the server answers the engine. All the rules are here:
//!
//! * The opening, `turn/start`, `turn/steer`, `turn/interrupt`, a compaction and a review get the
//!   recording's own answer to the same request, when it comes there.
//! * Whatever is asked about the conversation's history, its commands and its subagents is
//!   answered from what the server has by then ([`Records`](super::record::Records)).
//! * It has nothing of a new conversation before the first turn of that has begun. Whoever begins
//!   another one then gets the same again: a recording has no other.
//! * What the recording's client never asked is granted: commands end, subagents stop, and a
//!   message that goes again as the server lost it gets a turn ([`super::own_turn`]).
//! * Anything else gets the recording's last answer to a request of its kind, else an empty one.

use cm_chat::codex::CodexFact;
use serde_json::{Value, json};

use super::cuts;
use super::ours::message_in;
use super::player::Player;
use super::sample::Line;
use super::turn::Turn;

/// How many turns the server puts on a page when nobody says.
const PAGE: usize = 25;
/// By then the engine has read a page it had doubts about again.
const IN_DOUBT_MS: i64 = 250;

impl Player<'_> {
    pub(super) fn respond(&mut self, line: &Value) {
        let (id, params) = (&line["id"], &line["params"]);
        let Some(method) = line["method"].as_str() else {
            // An answer to the server, or a word to the relay itself.
            if !id.is_null() {
                self.replies.insert(id.to_string(), line.clone());
            }
            return;
        };
        let is_opening = ["thread/start", "thread/resume", "thread/fork"].contains(&method);
        if is_opening && !self.is_open {
            self.awaited.insert(self.part.answer, id.clone());
            return;
        }
        self.assert_is_ours(line);
        let thread = params["threadId"].as_str().unwrap_or_default();
        let result = match method {
            "thread/start" => self.begin_anew(),
            "thread/resume" if self.has_nothing_of(thread) => {
                self.silent.insert(thread.to_owned());
                let why = format!("no rollout found for thread id {thread}");
                let error = json!({ "code": -32600, "message": why });
                self.harness.refuse(id, error);
                return;
            }
            "thread/resume" => {
                self.take_up(id, thread, &params["initialTurnsPage"]);
                return;
            }
            "turn/start" | "turn/steer" => {
                self.take_message(id, params);
                return;
            }
            "thread/compact/start" | "review/start" => {
                self.take_order(id, line);
                return;
            }
            "turn/interrupt" => {
                self.interrupt(id, thread);
                return;
            }
            "thread/turns/list" => self.tell_page(thread, params, false),
            "thread/list" => self.subagents_of(params["ancestorThreadId"].as_str()),
            "thread/backgroundTerminals/list" => {
                json!({ "data": self.commands_of(thread), "nextCursor": null })
            }
            "thread/backgroundTerminals/terminate" => self.terminate(thread, &params["processId"]),
            "thread/backgroundTerminals/clean" | "config/mcpServer/reload" => json!({}),
            other => self.recorded_answer(other),
        };
        self.harness.answer(id, result);
    }

    /// The engine asks about nobody else's conversation.
    fn assert_is_ours(&self, line: &Value) {
        for name in ["threadId", "ancestorThreadId"] {
            if let Some(thread) = line["params"][name].as_str() {
                assert!(self.part.has(thread), "about another conversation: {line}");
            }
        }
    }

    /// The recording's answer to the opening, with the history the server has by then.
    pub(super) fn open(&mut self, id: &Value) {
        let mut answer = self.sample.lines[self.part.answer].message.clone();
        answer["id"] = id.clone();
        if let Some(thread) = self.part.thread.clone() {
            if answer["result"]["thread"]["status"]["type"] != "active" {
                self.learn_history(&thread);
            }
            let request = &self.sample.lines[self.part.request];
            let page = match request.method() {
                Some("thread/resume") => self.tell_page(&thread, &json!({ "limit": 20 }), true),
                _ => Value::Null,
            };
            answer["result"]["thread"]["turns"] = json!([]);
            answer["result"]["initialTurnsPage"] = page;
            self.is_open = true;
        }
        let page = answer["result"]["initialTurnsPage"].clone();
        self.harness.feed(answer);
        self.serve();
        self.wait_in_doubt(&page);
    }

    /// A turn told as just interrupted is looked at once more before the engine goes on.
    fn wait_in_doubt(&mut self, page: &Value) {
        if page["data"][0]["status"] == "interrupted" {
            self.wait(IN_DOUBT_MS);
        }
    }

    /// The same after a new connection.
    pub(super) fn wait_to_be_open(&mut self) {
        let page = self.page(self.thread(), &json!({ "limit": 1 }), true);
        self.wait_in_doubt(&page);
    }

    /// Whether `thread` is the conversation, and new: no turn of it has begun.
    fn has_nothing_of(&self, thread: &str) -> bool {
        let is_new = self.sample.lines[self.part.request].method() == Some("thread/start");
        let has_run =
            !self.records.of(thread).is_empty() || !self.records.reverted(thread).is_empty();
        is_new && self.part.is_main(thread) && !has_run
    }

    fn begin_anew(&mut self) -> Value {
        let thread = self.thread().to_owned();
        self.silent.remove(&thread);
        self.sample.lines[self.part.answer].message["result"].clone()
    }

    /// `thread` is taken up on a connection that had it already, or it is a subagent.
    fn take_up(&mut self, id: &Value, thread: &str, page: &Value) {
        let is_running = self.records.is_running(thread);
        let status = if is_running { "active" } else { "idle" };
        let mut result = self.sample.lines[self.part.answer].message["result"].clone();
        result["thread"]["id"] = json!(thread);
        result["thread"]["status"] = json!({ "type": status });
        result["thread"]["turns"] = json!([]);
        result["initialTurnsPage"] = self.tell_page(thread, page, true);
        if self.is_ending && self.part.is_main(thread) {
            let oldest = &mut result["initialTurnsPage"]["data"];
            if let Some(oldest) = oldest.as_array_mut().and_then(|turns| turns.last_mut()) {
                oldest[cuts::NAME] = json!([{ "at": "/items", "total": 900 }]);
            }
            self.harness.answer(id, result);
            self.harness.fact(CodexFact::Closing);
        } else {
            self.harness.answer(id, result);
        }
        self.silent.remove(thread);
        self.ask_again(thread);
    }

    /// Whoever takes a conversation up is asked what is still open in it, under the same ids.
    fn ask_again(&mut self, thread: &str) {
        let sample = self.sample;
        for at in self.part.answer..=self.current {
            let line = &sample.lines[at];
            if !line.is_question() || line.link != self.part.link || line.thread() != Some(thread) {
                continue;
            }
            if !self.is_settled(at) {
                let item = line.params()["itemId"].as_str().unwrap_or_default();
                if let Some(started) = self.start_of(thread, item) {
                    self.harness.feed(started);
                }
                self.ask(line.message.clone());
            }
        }
    }

    /// Whether the question at `at` was answered by now, by whomever.
    pub(super) fn is_settled(&self, at: usize) -> bool {
        let sample = self.sample;
        let line = &sample.lines[at];
        let is_resolved = |later: &Line| {
            later.method() == Some("serverRequest/resolved")
                && later.link == line.link
                && later.params()["requestId"] == *line.id()
        };
        sample
            .other_half(at)
            .is_some_and(|answer| answer <= self.current)
            || sample.lines[at..=self.current].iter().any(is_resolved)
    }

    fn start_of(&self, thread: &str, item: &str) -> Option<Value> {
        let mut lines = self.sample.lines[..=self.current].iter().rev();
        let is_start = |line: &&Line| {
            line.method() == Some("item/started")
                && line.thread() == Some(thread)
                && line.params()["item"]["id"] == *item
        };
        lines.find(is_start).map(|line| line.message.clone())
    }

    /// A page of the history for the engine. A command that runs on though its turn is over is
    /// not in it, and an engine that has not heard of one shows none.
    fn tell_page(&mut self, thread: &str, asked: &Value, is_with_open: bool) -> Value {
        if self.part.is_main(thread) {
            let shown = self.harness.items();
            self.untold = self.gone_on_without_their_turn();
            self.untold
                .retain(|id| shown.iter().all(|item| item.id != *id));
        }
        self.page(thread, asked, is_with_open)
    }

    /// Turns of a conversation as the server gives them: the newest first, and a cursor where
    /// there are older ones.
    fn page(&self, thread: &str, asked: &Value, is_with_open: bool) -> Value {
        let turns = self.records.of(thread);
        let cursor: Option<usize> = asked["cursor"]
            .as_str()
            .and_then(|cursor| cursor.parse().ok());
        let until = turns.len().min(cursor.unwrap_or(turns.len()));
        let limit = asked["limit"].as_u64().map_or(PAGE, |limit| limit as usize);
        let from = until.saturating_sub(limit);
        let is_active = self.records.is_running(thread);
        let tell = |turn: &Turn| {
            let mut told = self.as_ours(&turn.tell(is_with_open));
            // While the conversation is at work, so is each turn that was never given an end.
            if is_active && told["completedAt"].is_null() {
                told["status"] = json!("inProgress");
            }
            told
        };
        let page: Vec<Value> = turns[from..until].iter().rev().map(tell).collect();
        let older = (from > 0).then(|| from.to_string());
        json!({ "data": page, "nextCursor": older })
    }

    fn take_message(&mut self, id: &Value, params: &Value) {
        let sample = self.sample;
        let turn = &params["expectedTurnId"];
        let key = params["clientUserMessageId"].as_str().unwrap_or_default();
        let mut at = self.said.iter().position(|said| said.key == key);
        if let Some(said) = at.map(|at| &self.said[at])
            && said.input.is_some()
        {
            let is_fair = self.loses_lines || self.is_lost(said);
            assert!(is_fair, "{key} was sent twice");
            at = None;
        }
        let Some(at) = at else {
            if turn.is_null() {
                self.give_own_turn(id, params);
            } else {
                // Why a card was refused goes into the turn that runs, as nobody's message.
                self.harness.answer(id, json!({ "turnId": turn }));
            }
            return;
        };
        let said = &mut self.said[at];
        let line = &sample.lines[said.at];
        let (meant, sent) = (&line.params()["input"], &params["input"]);
        assert_eq!(message_in(sent), message_in(meant), "line {}", line.number);
        said.input = Some(sent.clone());
        let answer = sample.other_half(said.at).expect("an answer");
        if answer > self.current {
            self.awaited.insert(answer, id.clone());
        } else {
            self.harness
                .answer(id, sample.lines[answer].message["result"].clone());
        }
    }

    fn interrupt(&mut self, id: &Value, thread: &str) {
        self.stopped.insert(thread.to_owned());
        if self.part.is_main(thread) && !self.is_ending {
            let acting = self.acting.take().and_then(|at| self.sample.other_half(at));
            match acting {
                Some(answer) if answer > self.current => {
                    self.awaited.insert(answer, id.clone());
                }
                _ => self.harness.answer(id, json!({})),
            }
            return;
        }
        self.harness.answer(id, json!({}));
        let running = self
            .records
            .of(thread)
            .iter()
            .find(|turn| turn.is_running());
        if let Some(mut turn) = running.map(|turn| turn.tell(false)) {
            turn["status"] = json!("interrupted");
            turn["items"] = json!([]);
            turn["itemsView"] = json!("notLoaded");
            let ended = json!({ "threadId": thread, "turn": turn });
            self.harness.note("turn/completed", ended);
            let idle = json!({ "threadId": thread, "status": { "type": "idle" } });
            self.harness.note("thread/status/changed", idle);
        }
    }

    pub(super) fn subagents_of(&self, parent: Option<&str>) -> Value {
        let parent = parent.unwrap_or_default();
        let agent = |(id, path): (&str, &Value)| {
            let is_running = self.records.is_running(id);
            let spawned = json!({ "parent_thread_id": parent, "depth": 1, "agent_path": path });
            json!({
                "id": id,
                "forkedFromId": null,
                "parentThreadId": parent,
                "preview": "",
                "status": { "type": if is_running { "active" } else { "idle" } },
                "cwd": "/home/lab/work",
                "source": { "subAgent": { "thread_spawn": spawned } },
                "name": null,
                "turns": [],
            })
        };
        let mut agents = self.records.agents_of(parent);
        let mut at = 0;
        while let Some(&(id, _)) = agents.get(at) {
            agents.extend(self.records.agents_of(id));
            at += 1;
        }
        let agents: Vec<Value> = agents.into_iter().map(agent).collect();
        json!({ "data": agents, "nextCursor": null })
    }

    /// The commands that still run, each with the turn it began in.
    fn commands_of(&self, thread: &str) -> Vec<Value> {
        let turns = self.records.of(thread).iter();
        let open = turns.flat_map(|turn| &turn.open);
        open.filter(|item| item["type"] == "commandExecution")
            .filter(|item| {
                let process = item["processId"].as_str();
                process.is_some_and(|process| !self.ended.contains(process))
            })
            .map(|item| {
                json!({
                    "itemId": item["id"],
                    "processId": item["processId"],
                    "command": item["command"],
                    "cwd": item["cwd"],
                })
            })
            .collect()
    }

    /// Grants the end of a command. When it does end is the recording's to say.
    fn terminate(&mut self, thread: &str, process: &Value) -> Value {
        let mut commands = self.commands_of(thread).into_iter();
        let is_there = commands.any(|command| command["processId"] == *process);
        if is_there && let Some(process) = process.as_str() {
            self.ended.insert(process.to_owned());
        }
        json!({ "terminated": is_there })
    }

    /// The recording's answer before, or its next once the server said that there is another.
    fn recorded_answer(&self, method: &str) -> Value {
        let sample = self.sample;
        let answer_at = |at: usize| {
            let is_same = sample.lines[at].method() == Some(method);
            let answer = sample.other_half(at).filter(|_| is_same)?;
            sample.lines[answer].message.get("result").cloned()
        };
        let has_changed = sample.lines[self.current].method() == Some("skills/changed");
        let mut next = (self.current..sample.lines.len()).filter(|_| has_changed);
        let mut before = (0..=self.current).rev();
        let answer = next
            .find_map(answer_at)
            .or_else(|| before.find_map(answer_at));
        answer.unwrap_or_else(|| {
            if method.ends_with("/list") {
                json!({ "data": [], "nextCursor": null })
            } else {
                json!({})
            }
        })
    }
}
