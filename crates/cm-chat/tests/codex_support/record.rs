//! What the server keeps of each conversation, put together from what its clients heard and were
//! told: the history it would give at any moment of a recording.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::sample::{Line, Sample};
use super::turn::Turn;

/// Turns the server told of a conversation.
#[derive(Debug, Clone)]
pub struct Told {
    pub thread: String,
    /// The oldest first.
    pub turns: Vec<Value>,
    /// These are all it has.
    pub is_whole: bool,
}

/// What `answer` tells of a conversation's history, asked by `asked`.
pub fn told_in(asked: &Line, answer: &Line) -> Option<Told> {
    let (params, result) = (asked.params(), &answer.message["result"]);
    let turns_of = |turns: &Value, is_newest_first: bool| {
        let mut turns = turns.as_array().cloned().unwrap_or_default();
        if is_newest_first {
            turns.reverse();
        }
        turns
    };
    match asked.method()? {
        "thread/turns/list" if result.is_object() && params["itemsView"] == "full" => Some(Told {
            thread: params["threadId"].as_str()?.to_owned(),
            turns: turns_of(&result["data"], params["sortDirection"] != "asc"),
            // One asked for by a cursor holds only some of the older ones.
            is_whole: params["cursor"].is_null() && result["nextCursor"].is_null(),
        }),
        "thread/resume" | "thread/fork" => {
            let thread = result["thread"]["id"].as_str()?.to_owned();
            let page = &result["initialTurnsPage"];
            let is_page = page.is_object();
            let turns = if is_page {
                turns_of(&page["data"], true)
            } else {
                turns_of(&result["thread"]["turns"], false)
            };
            (is_page || !turns.is_empty()).then(|| Told {
                thread,
                turns,
                is_whole: page["nextCursor"].is_null(),
            })
        }
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct Agent {
    parent: String,
    path: Value,
}

#[derive(Debug, Clone, Default)]
pub struct Records {
    threads: BTreeMap<String, Vec<Turn>>,
    /// Turns taken back: the history no longer has them.
    reverted: BTreeMap<String, Vec<Turn>>,
    agents: BTreeMap<String, Agent>,
    /// The connection whose words count where two were told the same.
    link: String,
}

/// Lines from what one connection is told to where another is told the same.
const A_LITTLE_LATER: usize = 40;

/// Whether both lines tell the same of the same item.
fn is_told_alike(line: &Line, other: &Line) -> bool {
    let (item, others) = (&line.params()["item"], &other.params()["item"]);
    let is_same = |name: &str| item[name] == others[name];
    line.method() == other.method()
        && line.thread() == other.thread()
        && item["id"].is_string()
        && ["id", "startedAtMs", "completedAtMs"]
            .into_iter()
            .all(is_same)
}

impl Records {
    pub fn go_on_with(&mut self, link: &str) {
        link.clone_into(&mut self.link);
    }

    /// Everything the sample's line at `at` says to anybody.
    pub fn play(&mut self, sample: &Sample, at: usize) {
        let line = &sample.lines[at];
        if line.is_note() && line.params()["threadId"].is_string() {
            let after = sample.lines[at..].iter().take(A_LITTLE_LATER);
            let mut here = after.filter(|other| other.link == self.link);
            let same = here.find(|other| is_told_alike(line, other));
            self.hear(line, same.unwrap_or(line));
        } else if line.is_servers
            && line.message.get("result").is_some()
            && let Some(asked) = sample.asked_by(at)
        {
            self.hear_answer(asked, line);
        }
    }

    /// What the answer at `at` tells of a history, and the same turns as put together until then.
    pub fn compared(&self, sample: &Sample, at: usize) -> Option<(Vec<Value>, Vec<Value>)> {
        let asked = sample.asked_by(at)?;
        let told = told_in(asked, &sample.lines[at])?;
        let mut records = self.clone();
        if asked.method() == Some("thread/fork") {
            records.fork(asked.params(), &told.thread);
        }
        let is_with_open = asked.method() != Some("thread/turns/list");
        let turns = records.of(&told.thread).iter();
        let mut turns: Vec<Value> = turns.map(|turn| turn.tell(is_with_open)).collect();
        if !asked.params()["cursor"].is_null() {
            let is_told = |turn: &Value| told.turns.iter().any(|one| one["id"] == turn["id"]);
            turns.retain(is_told);
        } else if !told.is_whole {
            turns.drain(..turns.len().saturating_sub(told.turns.len()));
        }
        Some((told.turns, turns))
    }

    /// The turns of a conversation, the oldest first.
    pub fn of(&self, thread: &str) -> &[Turn] {
        self.threads.get(thread).map_or(&[], Vec::as_slice)
    }

    pub fn of_mut(&mut self, thread: &str) -> &mut Vec<Turn> {
        self.threads.entry(thread.to_owned()).or_default()
    }

    pub fn reverted(&self, thread: &str) -> &[Turn] {
        self.reverted.get(thread).map_or(&[], Vec::as_slice)
    }

    /// The history as a client that takes the conversation up is told it, the oldest first.
    pub fn history(&self, thread: &str) -> Vec<Value> {
        self.of(thread).iter().map(|turn| turn.tell(true)).collect()
    }

    pub fn is_running(&self, thread: &str) -> bool {
        self.of(thread).iter().any(Turn::is_running)
    }

    /// The subagents a conversation started, with their paths.
    pub fn agents_of(&self, thread: &str) -> Vec<(&str, &Value)> {
        let agents = self.agents.iter();
        agents
            .filter(|(_, agent)| agent.parent == thread)
            .map(|(id, agent)| (id.as_str(), &agent.path))
            .collect()
    }

    fn turn(&mut self, thread: &str, id: &str, link: &str) -> &mut Turn {
        let turns = self.of_mut(thread);
        let at = turns.iter().position(|turn| turn.id == id);
        let at = at.unwrap_or_else(|| {
            turns.push(Turn::new(id, link));
            turns.len() - 1
        });
        &mut turns[at]
    }

    /// The turn that has `item`, told as one of the turn `id`. The inside of a review is a turn
    /// of its own, told under the id of the one it runs in.
    fn keeper(&self, thread: &str, id: &str, item: &Value) -> String {
        let is_edge = matches!(
            item["type"].as_str(),
            Some("enteredReviewMode" | "exitedReviewMode")
        );
        let turns = self.of(thread);
        let outer = turns.iter().find(|turn| turn.id == id);
        let is_over =
            outer.is_some_and(|turn| turn.has_item(|item| item["type"] == "exitedReviewMode"));
        let mut inner = turns
            .iter()
            .filter(|turn| turn.id != id && turn.root() == id);
        let is_same = |other: &Value| other["id"] == item["id"];
        let keeper = inner.find(|turn| turn.has_item(is_same) || (turn.is_running() && !is_over));
        let keeper = keeper.filter(|_| !is_edge);
        keeper.map_or(id, |turn| turn.id.as_str()).to_owned()
    }

    /// `same` is the line as the connection was told it whose words count, if it was.
    fn hear(&mut self, line: &Line, same: &Line) {
        let params = line.params();
        let (Some(thread), Some(method)) = (line.thread(), line.method()) else {
            return;
        };
        if let Some(id) = params["turn"]["id"].as_str() {
            self.hear_turn(thread, id, line, method == "turn/completed");
            return;
        }
        let Some(id) = params["turnId"].as_str() else {
            return;
        };
        match method {
            "item/started" | "item/completed" => {
                let item = &same.params()["item"];
                self.hear_agent(thread, item);
                let is_told_here = same.link == self.link;
                let keeper = self.keeper(thread, id, item);
                self.turn(thread, &keeper, &line.link).hear_item(
                    item,
                    method == "item/completed",
                    is_told_here,
                );
            }
            "item/agentMessage/delta" | "item/plan/delta" | "item/reasoning/summaryTextDelta" => {
                let keeper = self.keeper(thread, id, &json!({ "id": params["itemId"] }));
                let turn = self.turn(thread, &keeper, &line.link);
                if turn.teller == line.link {
                    turn.hear_piece(params);
                }
            }
            _ => {}
        }
    }

    fn hear_turn(&mut self, thread: &str, id: &str, line: &Line, is_over: bool) {
        let turn = self.turn(thread, id, &line.link);
        if !is_over && !turn.is_running() {
            return;
        }
        turn.hear(&line.params()["turn"]);
        if is_over {
            // A review ends the turn it ran inside with it.
            for other in self.of_mut(thread) {
                if other.id != id && other.root() == id && other.is_running() {
                    other.set_status("interrupted");
                }
            }
        }
    }

    fn hear_agent(&mut self, thread: &str, item: &Value) {
        let mut add = |agent: &Value, path: &Value| {
            if let Some(agent) = agent.as_str() {
                let agent = self.agents.entry(agent.to_owned());
                agent.or_insert_with(|| Agent {
                    parent: thread.to_owned(),
                    path: path.clone(),
                });
            }
        };
        add(&item["agentThreadId"], &item["agentPath"]);
        for agent in item["receiverThreadIds"].as_array().into_iter().flatten() {
            add(agent, &Value::Null);
        }
    }

    fn hear_answer(&mut self, asked: &Line, answer: &Line) {
        let method = asked.method().unwrap_or_default();
        match method {
            "thread/revert" => self.revert(asked.params()),
            "thread/fork" => {
                let forked = &answer.message["result"]["thread"]["id"];
                self.fork(asked.params(), forked.as_str().unwrap_or_default());
            }
            _ => {}
        }
        if let Some(told) = told_in(asked, answer) {
            self.believe(&told, &answer.link, method != "thread/turns/list");
        }
    }

    fn revert(&mut self, params: &Value) {
        let thread = params["threadId"].as_str().unwrap_or_default();
        let turns = self.of_mut(thread);
        let from = turns
            .iter()
            .position(|turn| params["beforeTurnId"] == *turn.id);
        let gone = turns.split_off(from.unwrap_or(turns.len()));
        let reverted = self.reverted.entry(thread.to_owned()).or_default();
        reverted.extend(gone);
    }

    fn fork(&mut self, params: &Value, forked: &str) {
        let turns = self.of(params["threadId"].as_str().unwrap_or_default());
        let at = |name: &str| turns.iter().position(|turn| params[name] == *turn.id);
        let until = at("beforeTurnId").or_else(|| Some(at("lastTurnId")? + 1));
        let mut turns = turns[..until.unwrap_or(turns.len())].to_vec();
        for turn in &mut turns {
            turn.open.clear();
            if turn.is_running() {
                turn.set_status("interrupted");
            }
        }
        self.threads.insert(forked.to_owned(), turns);
    }

    /// The server's own history sets right what was put together here. One it cannot read just
    /// now comes empty, and says nothing.
    pub fn believe(&mut self, told: &Told, link: &str, is_with_open: bool) {
        if told.turns.is_empty() {
            return;
        }
        let ids: Vec<&str> = told
            .turns
            .iter()
            .filter_map(|turn| turn["id"].as_str())
            .collect();
        for (id, turn) in ids.iter().zip(&told.turns) {
            if turn["itemsView"] == "full" {
                self.turn(&told.thread, id, link)
                    .believe(turn, link, is_with_open);
            }
        }
        if told.is_whole {
            let mut before = None;
            let mut places: BTreeMap<String, Option<usize>> = BTreeMap::new();
            let turns = self.of_mut(&told.thread);
            turns.retain(|turn| {
                let place = ids.iter().position(|id| *id == turn.id);
                // One the recording knows nothing of stays behind the turn it followed.
                before = place.or(before);
                places.insert(turn.id.clone(), place.or(before));
                place.is_some() || turn.is_own
            });
            turns.sort_by_key(|turn| places[&turn.id]);
        }
    }
}
