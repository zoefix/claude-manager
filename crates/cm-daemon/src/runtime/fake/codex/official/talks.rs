//! The conversations that go on with a simulated account's Codex: what its service answers the
//! relay of each and tells it, in the words and shapes of release 0.180.0. A turn goes on until a
//! test says what comes of it, or whoever has the conversation stops it.

use std::collections::{BTreeSet, HashMap};

use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::super::threads::{blank_row, preview_of};
use super::{Official, refusal};
use crate::codex::official::turn_id;

const INVALID: i64 = -32600;
/// What answers where the account chose nothing.
const MODEL: &str = "gpt-6.3-astra";
const UNREADABLE: &str = "failed to load configuration: /home/ada/.codex/config.toml:1:6: key with no value, expected `=`";

#[derive(Default)]
pub(super) struct Talks {
    /// The relays of conversations connected to it, by the number each came as.
    relays: HashMap<u64, mpsc::UnboundedSender<Value>>,
    came: u64,
    /// The conversations it has loaded, by their ids.
    loaded: HashMap<String, Talk>,
    turns: u32,
    items: u32,
    asked: Vec<Question>,
}

/// One that it has loaded.
#[derive(Default)]
struct Talk {
    /// Nothing of it is written down before its first turn: its row until then.
    unsaved: Option<Value>,
    /// How whoever has it opened it last, and with what.
    opened: Value,
    /// Who hears what goes on in it.
    relays: BTreeSet<u64>,
    /// The turn that runs.
    turn: Option<String>,
}

/// What it asked of whoever has the conversation.
struct Question {
    thread: String,
    answer: Option<Value>,
}

/// A relay's place at the service.
pub(in crate::runtime::fake::codex) struct Joined {
    pub(in crate::runtime::fake::codex) relay: u64,
    /// Every line for it, in the order things happen.
    pub(in crate::runtime::fake::codex) lines: mpsc::UnboundedReceiver<Value>,
    /// Cancelled as the service ends.
    pub(in crate::runtime::fake::codex) service: CancellationToken,
}

/// What a request comes to, and what is told once it was answered.
struct Answer {
    result: Value,
    told: Vec<News>,
}

struct News {
    /// Only whoever has this conversation open hears it; else everybody connected does.
    of: Option<String>,
    method: &'static str,
    params: Value,
}

impl Answer {
    fn of(result: Value) -> Self {
        Self {
            result,
            told: Vec::new(),
        }
    }
}

impl Talks {
    fn tell_all(&self, line: &Value) {
        for relay in self.relays.values() {
            let _ = relay.send(line.clone());
        }
    }

    fn tell_those_in(&self, thread: &str, line: &Value) {
        let Some(talk) = self.loaded.get(thread) else {
            return;
        };
        for relay in &talk.relays {
            self.tell(*relay, line.clone());
        }
    }

    fn tell(&self, relay: u64, line: Value) {
        if let Some(relay) = self.relays.get(&relay) {
            let _ = relay.send(line);
        }
    }

    fn next_item(&mut self, kind: &str) -> String {
        self.items += 1;
        format!("{kind}-{}", self.items)
    }
}

/// What the relay of a conversation has to do with it.
impl Official {
    /// `None` while its service does not listen.
    pub(in crate::runtime::fake::codex) fn join(&mut self) -> Option<Joined> {
        let service = self.service.clone()?;
        let (relay, lines) = mpsc::unbounded_channel();
        self.talks.came += 1;
        self.talks.relays.insert(self.talks.came, relay);
        self.relays += 1;
        Some(Joined {
            relay: self.talks.came,
            lines,
            service,
        })
    }

    /// What runs in its conversations goes on there.
    pub(in crate::runtime::fake::codex) fn leave(&mut self, relay: u64) {
        if self.talks.relays.remove(&relay).is_some() {
            self.relays -= 1;
        }
        for talk in self.talks.loaded.values_mut() {
            talk.relays.remove(&relay);
        }
    }

    /// One official message of a relay's.
    pub(in crate::runtime::fake::codex) fn hear(&mut self, relay: u64, line: &Value) {
        let Some(method) = line["method"].as_str() else {
            self.hear_answer(line);
            return;
        };
        if line["id"].is_null() {
            return;
        }
        let answered = match self.talk(relay, method, &line["params"]) {
            Some(answered) => {
                self.asked.push((method.to_owned(), line["params"].clone()));
                answered
            }
            None => self.answer(method, &line["params"]).map(Answer::of),
        };
        let (answer, told) = match answered {
            Ok(Answer { result, told }) => (json!({ "id": line["id"], "result": result }), told),
            Err(error) => (json!({ "id": line["id"], "error": error }), Vec::new()),
        };
        self.talks.tell(relay, answer);
        for News { of, method, params } in told {
            match of {
                Some(thread) => self.tell_those_in(&thread, method, params),
                None => self.tell(method, params),
            }
        }
    }

    fn hear_answer(&mut self, line: &Value) {
        let number = line["id"].as_u64().and_then(|id| usize::try_from(id).ok());
        let asked = number.and_then(|number| self.talks.asked.get_mut(number));
        let Some(question) = asked.filter(|question| question.answer.is_none()) else {
            return;
        };
        let said = line.get("result").or_else(|| line.get("error"));
        question.answer = Some(said.cloned().unwrap_or_default());
        let thread = question.thread.clone();
        let resolved = json!({ "threadId": thread, "requestId": line["id"] });
        self.tell_those_in(&thread, "serverRequest/resolved", resolved);
        self.is_now(&thread, "active", &[]);
    }

    /// `None` for a request that is about no conversation of the relay's own.
    fn talk(&mut self, relay: u64, method: &str, params: &Value) -> Option<Result<Answer, Value>> {
        let thread = params["threadId"].as_str().unwrap_or_default();
        Some(match method {
            "thread/start" | "thread/resume" | "thread/fork" if self.troubles.cannot_open => {
                Err(refusal(INVALID, UNREADABLE))
            }
            "thread/start" => Ok(self.begin(relay, params)),
            "thread/resume" => self.resume(relay, thread, params),
            "thread/fork" => self.fork(relay, thread, params),
            "thread/unsubscribe" => {
                if let Some(talk) = self.talks.loaded.get_mut(thread) {
                    talk.relays.remove(&relay);
                }
                Ok(Answer::of(json!({ "status": "unsubscribed" })))
            }
            "turn/start" => self.begin_turn(thread, params),
            "turn/steer" => self.steer(thread, params),
            "turn/interrupt" => self.interrupt(thread),
            "thread/backgroundTerminals/list" | "mcpServerStatus/list" => {
                Ok(Answer::of(json!({ "data": [], "nextCursor": null })))
            }
            "thread/backgroundTerminals/clean"
            | "thread/backgroundTerminals/terminate"
            | "config/mcpServer/reload" => Ok(Answer::of(json!({}))),
            _ => return None,
        })
    }

    fn begin(&mut self, relay: u64, params: &Value) -> Answer {
        let mut row = new_row();
        row["cwd"] = params["cwd"].clone();
        self.add(relay, opened("thread/start", params), row, false)
    }

    /// All of it, or what came before a turn, as a conversation of its own that does not plan.
    /// Where that is nothing, nothing of it is written down either.
    fn fork(&mut self, relay: u64, from: &str, params: &Value) -> Result<Answer, Value> {
        let before = params["beforeTurnId"].as_str();
        let (original, turns) = self.threads.copied(from, before)?;
        let mut row = new_row();
        for kept in ["cwd", "name", "source"] {
            row[kept] = original[kept].clone();
        }
        row["forkedFromId"] = json!(from);
        let is_saved = !turns.0.is_empty();
        if is_saved {
            row["preview"] = original["preview"].clone();
            self.threads.put(row.clone());
            self.threads.put_turns(&id_of(&row), turns);
        }
        Ok(self.add(relay, opened("thread/fork", params), row, is_saved))
    }

    /// Whoever asked for the new one of `row` has it open, and everybody hears of it.
    fn add(&mut self, relay: u64, opened: Value, row: Value, is_saved: bool) -> Answer {
        let result = opened_with(&row, &opened["params"]);
        let talk = Talk {
            unsaved: (!is_saved).then(|| row.clone()),
            opened,
            relays: BTreeSet::from([relay]),
            turn: None,
        };
        self.talks.loaded.insert(id_of(&row), talk);
        Answer {
            result,
            told: vec![News {
                of: None,
                method: "thread/started",
                params: json!({ "thread": row }),
            }],
        }
    }

    fn resume(&mut self, relay: u64, thread: &str, params: &Value) -> Result<Answer, Value> {
        let row = self.threads.taken_up(thread)?;
        let talk = self.talks.loaded.entry(thread.to_owned()).or_default();
        talk.relays.insert(relay);
        talk.opened = opened("thread/resume", params);
        let word = if talk.turn.is_some() {
            "active"
        } else {
            "idle"
        };
        self.is_now(thread, word, &[]);
        let row = self.threads.get(thread).unwrap_or(row);
        let mut result = opened_with(&row, params);
        let page = self.threads.answer(
            "thread/turns/list",
            &json!({
                "threadId": thread, "limit": params["initialTurnsPage"]["limit"],
                "itemsView": params["initialTurnsPage"]["itemsView"],
            }),
        );
        if let Some(Ok((page, _))) = page {
            result["initialTurnsPage"] = page;
        }
        result["collaborationMode"] = way_of_working(self.threads.is_planning(thread));
        Ok(Answer::of(result))
    }

    fn begin_turn(&mut self, thread: &str, params: &Value) -> Result<Answer, Value> {
        let Some(talk) = self.talks.loaded.get_mut(thread) else {
            return Err(refusal(INVALID, &format!("thread not found: {thread}")));
        };
        if talk.turn.is_some() {
            return Err(refusal(INVALID, "a turn is already in progress"));
        }
        // Later than all that the conversation has had, those a test gave it among them.
        self.talks.turns = self.talks.turns.max(self.threads.turns_of(thread)) + 1;
        let turn = turn_id(self.talks.turns);
        talk.turn = Some(turn.clone());
        if let Some(mut row) = talk.unsaved.take() {
            row["preview"] = json!(preview_of(&params["input"]));
            self.threads.put(row);
        }
        let now = Timestamp::now().as_second();
        self.threads.put(json!({ "id": thread, "recencyAt": now }));
        self.threads.begin_turn(
            thread,
            json!({
                "id": turn, "clientTurnId": null, "rootTurnId": turn, "itemsView": "full",
                "status": "inProgress", "error": null, "startedAt": now, "completedAt": null,
                "durationMs": null, "metadata": null, "items": [],
            }),
        );
        let begun = |started_at: Value| {
            json!({
                "id": turn, "clientTurnId": null, "rootTurnId": turn, "items": [],
                "itemsView": "notLoaded", "status": "inProgress", "error": null,
                "startedAt": started_at, "completedAt": null, "durationMs": null,
            })
        };
        let of = || Some(thread.to_owned());
        let mut told = Vec::new();
        if let Some(way) = params["collaborationMode"]["mode"].as_str() {
            let is_planning = way == "plan";
            if self.threads.put_planning(thread, is_planning) {
                let settings = json!({ "collaborationMode": way_of_working(is_planning) });
                told.push(News {
                    of: of(),
                    method: "thread/settings/updated",
                    params: json!({ "threadId": thread, "threadSettings": settings }),
                });
            }
        }
        told.push(self.status_of(thread, "active", &[]));
        told.push(News {
            of: of(),
            method: "turn/started",
            params: json!({ "threadId": thread, "turn": begun(json!(now)) }),
        });
        told.extend(self.said_by_person(thread, &turn, params));
        Ok(Answer {
            result: json!({ "turn": begun(Value::Null) }),
            told,
        })
    }

    /// The model reads it at once.
    fn steer(&mut self, thread: &str, params: &Value) -> Result<Answer, Value> {
        let talk = self.talks.loaded.get(thread);
        let turn = talk.and_then(|talk| talk.turn.clone());
        let Some(turn) = turn.filter(|turn| params["expectedTurnId"] == turn.as_str()) else {
            return Err(refusal(INVALID, "no active turn to steer"));
        };
        Ok(Answer {
            result: json!({ "turnId": turn }),
            told: self.said_by_person(thread, &turn, params),
        })
    }

    fn interrupt(&mut self, thread: &str) -> Result<Answer, Value> {
        let talk = self.talks.loaded.get(thread);
        if talk.is_none_or(|talk| talk.turn.is_none()) {
            return Err(refusal(INVALID, "no active turn to interrupt"));
        }
        Ok(Answer {
            result: json!({}),
            told: self.over(thread, "interrupted", None),
        })
    }

    /// Their message stands in the turn from now on.
    fn said_by_person(&mut self, thread: &str, turn: &str, params: &Value) -> Vec<News> {
        let id = self.talks.next_item("msg");
        let item = json!({
            "type": "userMessage", "id": id, "clientId": params["clientUserMessageId"],
            "content": params["input"],
        });
        [false, true]
            .map(|is_over| self.item(thread, turn, item.clone(), is_over))
            .into()
    }

    /// `item` of `turn` began, or is over, as it now reads.
    fn item(&mut self, thread: &str, turn: &str, mut item: Value, is_over: bool) -> News {
        let now = Timestamp::now().as_millisecond();
        let began = self.threads.item(thread, turn, &item["id"]);
        let began = began.map(|known| known["startedAtMs"].clone());
        item["startedAtMs"] = began.unwrap_or_else(|| json!(now));
        if is_over {
            item["completedAtMs"] = json!(now);
        }
        self.threads.put_item(thread, turn, item.clone());
        News {
            of: Some(thread.to_owned()),
            method: if is_over {
                "item/completed"
            } else {
                "item/started"
            },
            params: json!({ "item": item, "threadId": thread, "turnId": turn }),
        }
    }

    /// The turn that runs is over, and with it whatever it still asked.
    fn over(&mut self, thread: &str, status: &str, error: Option<Value>) -> Vec<News> {
        let talk = self.talks.loaded.get_mut(thread);
        let Some(turn) = talk.and_then(|talk| talk.turn.take()) else {
            return Vec::new();
        };
        let of = || Some(thread.to_owned());
        let mut told = Vec::new();
        for (number, question) in self.talks.asked.iter_mut().enumerate() {
            if question.thread == thread && question.answer.is_none() {
                question.answer = Some(Value::Null);
                told.push(News {
                    of: of(),
                    method: "serverRequest/resolved",
                    params: json!({ "threadId": thread, "requestId": number }),
                });
            }
        }
        let word = if error.is_some() {
            "systemError"
        } else {
            "idle"
        };
        told.push(self.status_of(thread, word, &[]));
        if let Some(error) = &error {
            told.push(News {
                of: of(),
                method: "error",
                params: json!({
                    "error": error, "willRetry": false, "threadId": thread, "turnId": turn,
                }),
            });
        }
        let over = self.threads.end_turn(thread, &turn, status, error);
        told.push(News {
            of: of(),
            method: "turn/completed",
            params: json!({ "threadId": thread, "turn": over }),
        });
        told
    }

    fn status_of(&mut self, thread: &str, word: &str, flags: &[&str]) -> News {
        let mut status = json!({ "type": word });
        if word == "active" {
            status["activeFlags"] = json!(flags);
        }
        self.threads.put_status(thread, status.clone());
        News {
            of: None,
            method: "thread/status/changed",
            params: json!({ "threadId": thread, "status": status }),
        }
    }

    fn is_now(&mut self, thread: &str, word: &str, flags: &[&str]) {
        let News { method, params, .. } = self.status_of(thread, word, flags);
        self.tell(method, params);
    }

    fn tell_those_in(&self, thread: &str, method: &str, params: Value) {
        let line = json!({ "method": method, "params": params });
        self.talks.tell_those_in(thread, &line);
    }

    /// Everybody with a conversation hears `news` too.
    pub(super) fn tell_talks(&self, news: &Value) {
        self.talks.tell_all(news);
    }

    /// The service is gone, and with it whatever ran in it: how those turns ended nobody wrote
    /// down.
    pub(super) fn lose_talks(&mut self) {
        for (thread, talk) in std::mem::take(&mut self.talks.loaded) {
            if let Some(turn) = talk.turn {
                self.threads.lose_turn(&thread, &turn);
            }
            self.threads
                .put_status(&thread, json!({ "type": "notLoaded" }));
        }
        for question in &mut self.talks.asked {
            question.answer.get_or_insert(Value::Null);
        }
    }

    /// Goes on with what is on the disk of `before`: the same account's, of a daemon that ended.
    pub(in crate::runtime::fake::codex) fn take_disk(&mut self, before: &mut Self) {
        before.lose_talks();
        self.set_person(std::mem::take(&mut before.person));
        self.threads = std::mem::take(&mut before.threads);
        // Nothing from now on goes by the name of something that is there.
        (self.talks.turns, self.talks.items) = (before.talks.turns, before.talks.items);
    }
}

/// What a test makes of the turns.
impl Official {
    /// The conversation and the turn, of those that run, that was given a message with `words`:
    /// the one that began last.
    pub(in crate::runtime::fake::codex) fn turn_given(
        &self,
        words: &str,
    ) -> Option<(String, String)> {
        let running = self.talks.loaded.iter().filter_map(|(thread, talk)| {
            let turn = talk.turn.as_ref()?;
            let given = self.threads.given(thread, Some(turn));
            let has_words = given.iter().any(|given| given.contains(words));
            has_words.then(|| (thread.clone(), turn.clone()))
        });
        running.max_by(|one, other| one.1.cmp(&other.1))
    }

    /// Everything its conversation `thread` was given, oldest first.
    pub(in crate::runtime::fake::codex) fn given(&self, thread: &str) -> Vec<String> {
        self.threads.given(thread, None)
    }

    /// How `thread` was opened last: `{how, params}`; `null` for one that is not loaded.
    pub(in crate::runtime::fake::codex) fn opened(&self, thread: &str) -> Value {
        let talk = self.talks.loaded.get(thread);
        talk.map_or(Value::Null, |talk| talk.opened.clone())
    }

    pub(in crate::runtime::fake::codex) fn is_running(&self, turn: &str) -> bool {
        let mut talks = self.talks.loaded.values();
        talks.any(|talk| talk.turn.as_deref() == Some(turn))
    }

    /// Item `kind` of the turn that runs in `thread`, as `began` and then as `ended` has it.
    pub(in crate::runtime::fake::codex) fn show(
        &mut self,
        thread: &str,
        kind: &str,
        began: Value,
        ended: Value,
    ) {
        let Some(turn) = self.running_in(thread) else {
            return;
        };
        let id = self.talks.next_item(kind);
        for (mut item, is_over) in [(began, false), (ended, true)] {
            (item["type"], item["id"]) = (json!(kind), json!(id));
            let News { method, params, .. } = self.item(thread, &turn, item, is_over);
            self.tell_those_in(thread, method, params);
        }
    }

    /// Asks whoever has `thread` something in the turn that runs; the number its answer comes
    /// under.
    pub(in crate::runtime::fake::codex) fn ask(
        &mut self,
        thread: &str,
        method: &str,
        mut params: Value,
        flag: &str,
    ) -> Option<usize> {
        let turn = self.running_in(thread)?;
        let number = self.talks.asked.len();
        self.talks.asked.push(Question {
            thread: thread.to_owned(),
            answer: None,
        });
        params["threadId"] = json!(thread);
        params["turnId"] = json!(turn);
        self.is_now(thread, "active", &[flag]);
        let line = json!({ "id": number, "method": method, "params": params });
        self.talks.tell_those_in(thread, &line);
        Some(number)
    }

    /// What was answered to question `number`, once it was: `null` where its turn ended first.
    pub(in crate::runtime::fake::codex) fn answer_to(&self, number: usize) -> Option<Value> {
        self.talks.asked.get(number)?.answer.clone()
    }

    /// The turn that runs in `thread` is over: it went through, or ended in `error`.
    pub(in crate::runtime::fake::codex) fn finish(&mut self, thread: &str, error: Option<Value>) {
        let status = if error.is_some() {
            "failed"
        } else {
            "completed"
        };
        for News { of, method, params } in self.over(thread, status, error) {
            match of {
                Some(thread) => self.tell_those_in(&thread, method, params),
                None => self.tell(method, params),
            }
        }
    }

    fn running_in(&self, thread: &str) -> Option<String> {
        self.talks.loaded.get(thread)?.turn.clone()
    }
}

/// The row of one that begins now.
fn new_row() -> Value {
    let mut row = blank_row(&Uuid::now_v7().to_string());
    for begun in ["createdAt", "updatedAt", "recencyAt"] {
        row[begun] = json!(Timestamp::now().as_second());
    }
    row["status"] = json!({ "type": "idle" });
    row
}

fn id_of(row: &Value) -> String {
    row["id"].as_str().unwrap_or_default().to_owned()
}

fn opened(how: &str, params: &Value) -> Value {
    json!({ "how": how, "params": params })
}

/// The answer to whoever opened the conversation of `row` with `params`: what they leave out is as
/// the account's own settings have it.
fn opened_with(row: &Value, params: &Value) -> Value {
    let or = |key: &str, word: &str| match &params[key] {
        Value::Null => json!(word),
        chosen => chosen.clone(),
    };
    let sandbox = match params["sandbox"].as_str() {
        Some("danger-full-access") => json!({ "type": "dangerFullAccess" }),
        Some("read-only") => json!({ "type": "readOnly", "networkAccess": false }),
        _ => json!({
            "type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
            "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
        }),
    };
    json!({
        "thread": row, "model": or("model", MODEL), "modelProvider": "openai",
        "serviceTier": null, "cwd": row["cwd"], "instructionSources": [],
        "approvalPolicy": or("approvalPolicy", "on-request"),
        "approvalsReviewer": or("approvalsReviewer", "user"), "sandbox": sandbox,
        "activePermissionProfile": null, "reasoningEffort": "medium",
    })
}

fn way_of_working(is_planning: bool) -> Value {
    json!({
        "mode": if is_planning { "plan" } else { "default" },
        "settings": {
            "model": MODEL, "reasoning_effort": null, "developer_instructions": null,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "/Users/me/app";

    fn official() -> Official {
        let mut official = Official::default();
        official.start();
        official
    }

    fn heard(joined: &mut Joined) -> Vec<Value> {
        std::iter::from_fn(|| joined.lines.try_recv().ok()).collect()
    }

    /// What each line is: the answer to a request, or the method of what is told.
    fn kinds(lines: &[Value]) -> Vec<&str> {
        let kinds = lines.iter().map(|line| match line["method"].as_str() {
            Some(method) => method,
            None if line.get("error").is_some() => "error",
            None => "answer",
        });
        kinds.collect()
    }

    fn ask(official: &mut Official, relay: u64, method: &str, params: Value) {
        let line = json!({ "id": "1", "method": method, "params": params });
        official.hear(relay, &line);
    }

    fn begun(official: &mut Official, joined: &mut Joined) -> String {
        ask(
            official,
            joined.relay,
            "thread/start",
            json!({ "cwd": FOLDER }),
        );
        let lines = heard(joined);
        assert_eq!(kinds(&lines), ["answer", "thread/started"]);
        let id = &lines[0]["result"]["thread"]["id"];
        id.as_str().unwrap().to_owned()
    }

    fn say(official: &mut Official, relay: u64, thread: &str, words: &str) {
        let input = json!([{ "type": "text", "text": words }]);
        let params = json!({ "threadId": thread, "input": input, "clientUserMessageId": "k1" });
        ask(official, relay, "turn/start", params);
    }

    #[test]
    fn a_turn_begins_and_ends_as_the_programs_own_does() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let mut other = official.join().unwrap();
        let thread = begun(&mut official, &mut one);
        assert_eq!(kinds(&heard(&mut other)), ["thread/started"]);
        // Nothing of it is written down yet.
        let resume = json!({ "threadId": thread });
        ask(&mut official, other.relay, "thread/resume", resume);
        assert_eq!(kinds(&heard(&mut other)), ["error"]);

        say(&mut official, one.relay, &thread, "Fix the login page");
        let lines = heard(&mut one);
        assert_eq!(
            kinds(&lines),
            [
                "answer",
                "thread/status/changed",
                "turn/started",
                "item/started",
                "item/completed"
            ]
        );
        assert_eq!(lines[4]["params"]["item"]["clientId"], "k1");
        // How it stands everybody hears, and what is said in it only who has it open.
        assert_eq!(kinds(&heard(&mut other)), ["thread/status/changed"]);
        let (found, turn) = official.turn_given("login").unwrap();
        assert_eq!(found, thread);
        assert!(official.is_running(&turn) && official.turn_given("logout").is_none());

        let words = |text: &str| json!({ "text": text });
        official.show(&thread, "agentMessage", words(""), words("Done."));
        official.finish(&thread, None);
        let lines = heard(&mut one);
        assert_eq!(
            kinds(&lines),
            [
                "item/started",
                "item/completed",
                "thread/status/changed",
                "turn/completed"
            ]
        );
        assert_eq!(lines[3]["params"]["turn"]["status"], "completed");
        assert!(!official.is_running(&turn));
    }

    #[test]
    fn whoever_takes_one_up_has_all_that_was_said() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let thread = begun(&mut official, &mut one);
        say(&mut official, one.relay, &thread, "Fix the login page");
        let words = json!({ "text": "Done." });
        official.show(&thread, "agentMessage", words.clone(), words);
        official.finish(&thread, None);
        say(&mut official, one.relay, &thread, "Now the tests");
        official.leave(one.relay);

        let mut other = official.join().unwrap();
        let page = json!({ "limit": 20, "itemsView": "full" });
        let resume = json!({ "threadId": thread, "initialTurnsPage": page });
        ask(&mut official, other.relay, "thread/resume", resume);
        let lines = heard(&mut other);
        assert_eq!(kinds(&lines), ["thread/status/changed", "answer"]);
        let taken_up = &lines[1]["result"];
        assert_eq!(taken_up["thread"]["status"]["type"], "active");
        let turns = taken_up["initialTurnsPage"]["data"].as_array().unwrap();
        assert_eq!(turns.len(), 2, "{turns:?}");
        assert_eq!(turns[0]["status"], "inProgress");
        assert_eq!(turns[1]["items"].as_array().unwrap().len(), 2);
        let given = official.given(&thread);
        assert_eq!(given, ["Fix the login page", "Now the tests"]);
        assert_eq!(official.opened(&thread)["how"], "thread/resume");
    }

    #[test]
    fn a_question_waits_for_its_answer_or_the_end_of_its_turn() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let thread = begun(&mut official, &mut one);
        say(&mut official, one.relay, &thread, "Fix it");
        heard(&mut one);
        let approval = "item/commandExecution/requestApproval";
        let mut asked = || {
            let asked = official.ask(&thread, approval, json!({}), "waitingOnApproval");
            asked.unwrap()
        };
        let (first, second) = (asked(), asked());
        assert_eq!(official.answer_to(first), None);
        let answer = json!({ "id": first, "result": { "decision": "accept" } });
        official.hear(one.relay, &answer);
        assert_eq!(official.answer_to(first), Some(answer["result"].clone()));
        assert_eq!(official.answer_to(second), None);
        let stop = json!({ "threadId": thread, "turnId": "" });
        ask(&mut official, one.relay, "turn/interrupt", stop.clone());
        assert_eq!(official.answer_to(second), Some(Value::Null));
        let lines = heard(&mut one);
        let ended = lines.last().unwrap();
        assert_eq!(ended["params"]["turn"]["status"], "interrupted");
        ask(&mut official, one.relay, "turn/interrupt", stop);
        assert_eq!(kinds(&heard(&mut one)), ["error"]);
    }

    /// A turn on `words` in this way of working, which is over; its id.
    fn turn(official: &mut Official, relay: u64, thread: &str, words: &str, way: &str) -> String {
        let input = json!([{ "type": "text", "text": words }]);
        let mode = json!({ "mode": way });
        let params = json!({ "threadId": thread, "input": input, "collaborationMode": mode });
        ask(official, relay, "turn/start", params);
        let (_, turn) = official.turn_given(words).unwrap();
        official.finish(thread, None);
        turn
    }

    /// What it answers to a request about `thread`, all that it tells left aside.
    fn answer(official: &mut Official, joined: &mut Joined, method: &str, params: Value) -> Value {
        ask(official, joined.relay, method, params);
        let mut lines = heard(joined).into_iter();
        lines.find(|line| line.get("id").is_some()).unwrap()
    }

    #[test]
    fn a_copy_ends_before_a_turn_and_does_not_plan() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let relay = one.relay;
        let thread = begun(&mut official, &mut one);
        let first = turn(&mut official, relay, &thread, "Plan it", "plan");
        let yes = turn(&mut official, relay, &thread, "Go ahead", "default");
        turn(&mut official, relay, &thread, "Plan the rest", "plan");
        heard(&mut one);

        let mut copy = |before: &str| {
            let params = json!({ "threadId": thread, "beforeTurnId": before });
            answer(&mut official, &mut one, "thread/fork", params)
        };
        let (planned, empty) = (copy(&yes), copy(&first));
        assert!(copy("another").get("error").is_some());
        let planned = id_of(&planned["result"]["thread"]);
        assert_eq!(empty["result"]["thread"]["preview"], "");

        let mut taken_up = |thread: &str| {
            let page = json!({ "limit": 20, "itemsView": "full" });
            let params = json!({ "threadId": thread, "initialTurnsPage": page });
            answer(&mut official, &mut one, "thread/resume", params)["result"].take()
        };
        let ways = [&thread, &planned].map(|thread| {
            let taken_up = taken_up(thread);
            let turns = taken_up["initialTurnsPage"]["data"].as_array().unwrap();
            let way = taken_up["collaborationMode"]["mode"].as_str().unwrap();
            (turns.len(), way.to_owned())
        });
        assert_eq!(ways, [(3, "plan".to_owned()), (1, "default".to_owned())]);
        assert_eq!(official.given(&planned), ["Plan it"]);
        let listed = official.answer("thread/list", &json!({})).unwrap();
        let listed = listed["data"].as_array().unwrap();
        assert_eq!(listed.len(), 2, "nobody said anything in the other");
        assert!(listed.iter().any(|row| id_of(row) == planned));
    }

    #[test]
    fn one_that_is_archived_or_runs_in_a_terminal_is_not_opened() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let thread = begun(&mut official, &mut one);
        turn(&mut official, one.relay, &thread, "Fix it", "default");
        heard(&mut one);
        let mut refusal = |official: &mut Official, method: &str| {
            let answer = answer(official, &mut one, method, json!({ "threadId": thread }));
            answer["error"]["message"].as_str().map(str::to_owned)
        };
        let busy = json!({ "id": thread, "isBusyElsewhere": true });
        official.threads.put(busy);
        for method in ["thread/resume", "thread/archive", "thread/delete"] {
            let why = refusal(&mut official, method).unwrap();
            assert!(
                why.ends_with("already has an active writer"),
                "{method}: {why}"
            );
        }
        assert_eq!(refusal(&mut official, "thread/fork"), None);
        let over = json!({ "id": thread, "isBusyElsewhere": false });
        official.threads.put(over);
        assert_eq!(refusal(&mut official, "thread/archive"), None);
        for method in ["thread/resume", "thread/fork"] {
            let why = refusal(&mut official, method).unwrap();
            assert!(why.contains("is archived"), "{method}: {why}");
        }
    }

    /// The server never says how a turn ended that it was gone before.
    #[test]
    fn a_turn_that_ran_as_the_service_ended_has_no_end() {
        let mut official = official();
        let mut one = official.join().unwrap();
        let thread = begun(&mut official, &mut one);
        say(&mut official, one.relay, &thread, "Fix it");
        official.end();
        assert!(one.service.is_cancelled());
        assert!(official.join().is_none(), "nobody listens");
        official.start();
        let mut again = official.join().unwrap();
        let page = json!({ "limit": 20, "itemsView": "full" });
        let resume = json!({ "threadId": thread, "initialTurnsPage": page });
        ask(&mut official, again.relay, "thread/resume", resume);
        let taken_up = heard(&mut again).pop().unwrap();
        let turn = &taken_up["result"]["initialTurnsPage"]["data"][0];
        assert_eq!(turn["status"], "interrupted");
        assert_eq!(turn["completedAt"], Value::Null);
    }
}
