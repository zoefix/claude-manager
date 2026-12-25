//! Whether a Codex conversation is at work, read from the official messages its relay passes on
//! (`apps/desktop/guest/codex`): from a turn's start to its end, while a request waits for the
//! person, and while a command runs, which can be long after its turn ended. Every thread counts
//! on its own, as the conversation's agents have threads of theirs on the same connection.
//!
//! The server tells every connection the status of every conversation of the account. So a
//! status can end work here but never start it, and a message nobody knows says nothing. It also
//! tells all that the agents of the other conversations do. That counts as work here, since an
//! agent can be heard of before anything says whose it is; but the conversation waits for the
//! person only while a thread of its own asks.
//!
//! After a reconnect, what runs is learned from two answers, known by their shape since the lines
//! hold no requests: the one that joins a thread, and the one that lists its background
//! terminals.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

/// More threads, requests or commands than this are not told apart, nor is one with a longer
/// id: the conversation is just busy from then on, or every thread counts as its own. Hardly
/// anything but a broken server gets there.
const MAX_TRACKED: usize = 1024;
const MAX_ID_BYTES: usize = 256;
/// How many of the commands that ended last are remembered.
const MAX_ENDED: usize = 128;

/// What one line says about the conversation's work.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    /// The connection joined this thread of the conversation.
    Joined {
        thread: String,
        /// A turn runs in it.
        is_running: bool,
    },
    /// An item in this thread names agents that work for it.
    Named {
        thread: String,
        agents: Vec<String>,
    },
    /// A turn runs in this thread.
    TurnStarted(String),
    /// None runs there any more.
    TurnEnded(String),
    /// The thread waits for the person's answer.
    Asked {
        id: RequestId,
        thread: String,
    },
    /// It has the answer, from whichever client, or needs none any more.
    Settled(RequestId),
    CommandStarted {
        thread: String,
        item: String,
    },
    CommandEnded {
        thread: String,
        item: String,
    },
    /// Commands that run, by their items; whose they are, the list does not say.
    Listed {
        items: Vec<String>,
        /// The relay left none out for its length.
        is_whole: bool,
    },
    /// The server put the thread away, with everything that ran in it.
    Closed(String),
}

/// The id of one of the server's requests: a number or a text, and "1" is not 1.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(untagged)]
pub(crate) enum RequestId {
    Number(i64),
    Text(String),
}

impl RequestId {
    fn text(&self) -> &str {
        match self {
            Self::Number(_) => "",
            Self::Text(text) => text,
        }
    }
}

/// What a line says, newline left out; `None` for lines about anything else and for those nobody
/// can read. Blocking: a line can be a megabyte of JSON.
pub(crate) fn step(line: &[u8]) -> Option<Step> {
    let head: Head = serde_json::from_slice(line).ok()?;
    if head.kind.is_some() {
        return None;
    }
    match (head.method, head.id) {
        (Some(method), None) => notification(&method, line),
        // Whatever it asks. One that names no thread wants something of the app, such as a token.
        (Some(_), Some(id)) => Some(Step::Asked {
            id,
            thread: params::<OfThread>(line)?.thread,
        }),
        (None, Some(_)) => answer(line),
        (None, None) => None,
    }
}

fn notification(method: &str, line: &[u8]) -> Option<Step> {
    Some(match method {
        "turn/started" => Step::TurnStarted(params::<OfThread>(line)?.thread),
        "turn/completed" => Step::TurnEnded(params::<OfThread>(line)?.thread),
        "thread/closed" => Step::Closed(params::<OfThread>(line)?.thread),
        // The only end told of a turn in a thread this connection no longer follows.
        "thread/status/changed" => {
            let StatusChange { thread, status } = params(line)?;
            match status.kind.as_str() {
                "idle" | "systemError" => Step::TurnEnded(thread),
                "notLoaded" => Step::Closed(thread),
                _ => return None,
            }
        }
        "item/started" => item(line, false)?,
        "item/completed" => item(line, true)?,
        "serverRequest/resolved" => Step::Settled(params::<Resolved>(line)?.request),
        _ => return None,
    })
}

/// Two kinds of items name agents, by the model: one from its start, the other only once it is
/// over, when the agent may already work and ask.
fn item(line: &[u8], is_over: bool) -> Option<Step> {
    let ItemChange { thread, item } = params(line)?;
    match item.kind.as_str() {
        "commandExecution" => {
            let item = item.id;
            Some(if is_over {
                Step::CommandEnded { thread, item }
            } else {
                Step::CommandStarted { thread, item }
            })
        }
        "subAgentActivity" | "collabAgentToolCall" => {
            let agents: Vec<_> = item.agent.into_iter().chain(item.agents).collect();
            (!agents.is_empty()).then_some(Step::Named { thread, agents })
        }
        _ => None,
    }
}

/// Only the answers that join a thread (`thread/start`, `thread/resume`, `thread/fork`) give its
/// settings beside it; one that merely reads about a thread does not.
fn answer(line: &[u8]) -> Option<Step> {
    let Answer { result, cut } = serde_json::from_slice(line).ok()?;
    if let (Some(thread), Some(_)) = (result.thread, result.approval_policy) {
        return Some(Step::Joined {
            is_running: thread.status.kind == "active",
            thread: thread.id,
        });
    }
    let terminals = result.data?;
    if terminals.is_empty() {
        return None;
    }
    Some(Step::Listed {
        items: terminals.into_iter().map(|each| each.item).collect(),
        is_whole: cut.iter().all(|cut| cut.at != "/result/data"),
    })
}

/// What `P` takes of a message's `params`; the rest of the line is only skipped.
fn params<P: DeserializeOwned>(line: &[u8]) -> Option<P> {
    let message: Message<P> = serde_json::from_slice(line).ok()?;
    Some(message.params)
}

/// What tells the lines apart: only the relay's own have a `type`.
#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: Option<IgnoredAny>,
    id: Option<RequestId>,
    method: Option<String>,
}

#[derive(Deserialize)]
struct Message<P> {
    params: P,
}

#[derive(Deserialize)]
struct OfThread {
    #[serde(rename = "threadId")]
    thread: String,
}

#[derive(Deserialize)]
struct StatusChange {
    #[serde(rename = "threadId")]
    thread: String,
    status: Status,
}

#[derive(Deserialize)]
struct Status {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct ItemChange {
    #[serde(rename = "threadId")]
    thread: String,
    item: Item,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(rename = "agentThreadId")]
    agent: Option<String>,
    #[serde(rename = "receiverThreadIds", default)]
    agents: Vec<String>,
}

#[derive(Deserialize)]
struct Resolved {
    #[serde(rename = "requestId")]
    request: RequestId,
}

#[derive(Deserialize)]
struct Answer {
    result: Answered,
    /// What the relay left out of a line too long.
    #[serde(rename = "_cut", default)]
    cut: Vec<Cut>,
}

#[derive(Deserialize)]
struct Cut {
    /// A JSON Pointer.
    at: String,
}

#[derive(Deserialize)]
struct Answered {
    thread: Option<Thread>,
    #[serde(rename = "approvalPolicy")]
    approval_policy: Option<IgnoredAny>,
    data: Option<Vec<Terminal>>,
}

#[derive(Deserialize)]
struct Thread {
    id: String,
    status: Status,
}

/// No other list the server answers with has entries with both of these.
#[derive(Deserialize)]
struct Terminal {
    #[serde(rename = "itemId")]
    item: String,
    #[serde(rename = "processId")]
    _process: IgnoredAny,
}

/// What runs after the lines so far; a new connection starts with none of it.
#[derive(Debug, Default)]
pub(crate) struct Work {
    /// The threads a turn runs in.
    turns: BTreeSet<String>,
    /// The requests still open, each with the thread that waits.
    asked: BTreeMap<RequestId, String>,
    /// The commands that run, each by its thread and its item.
    commands: BTreeSet<(String, String)>,
    /// The items of commands that run according to a list.
    listed: BTreeSet<String>,
    /// The items of the commands that ended last: a list made just before still names them.
    ended: VecDeque<String>,
    own: Own,
    /// Something did not fit, so nobody knows any more when all of it is over.
    is_unknown: bool,
}

impl Work {
    pub(crate) fn is_busy(&self) -> bool {
        self.is_unknown
            || !self.turns.is_empty()
            || !self.asked.is_empty()
            || !self.commands.is_empty()
            || !self.listed.is_empty()
    }

    /// Codex waits on the person in this conversation, whichever of its threads asks.
    pub(crate) fn is_waiting(&self) -> bool {
        self.asked.values().any(|thread| self.own.has(thread))
    }

    pub(crate) fn apply(&mut self, step: Step) {
        match step {
            Step::Joined { thread, is_running } => {
                self.own.add(thread.clone());
                if is_running {
                    self.start_turn(thread);
                } else {
                    self.end_turn(&thread);
                }
            }
            Step::Named { thread, agents } => {
                for agent in agents {
                    self.own.name(&thread, agent);
                }
            }
            Step::TurnStarted(thread) => self.start_turn(thread),
            Step::TurnEnded(thread) => self.end_turn(&thread),
            Step::Asked { id, thread } => {
                if self.has_room(self.asked.len(), &[id.text(), &thread]) {
                    self.asked.insert(id, thread);
                }
            }
            Step::Settled(id) => {
                self.asked.remove(&id);
            }
            Step::CommandStarted { thread, item } => {
                if self.has_room(self.commands.len(), &[&thread, &item]) {
                    self.commands.insert((thread, item));
                }
            }
            Step::CommandEnded { thread, item } => {
                let command = (thread, item);
                self.commands.remove(&command);
                self.end_command(command.1);
            }
            Step::Listed { items, is_whole } => {
                self.is_unknown |= !is_whole;
                for item in items {
                    if !self.ended.contains(&item) && self.has_room(self.listed.len(), &[&item]) {
                        self.listed.insert(item);
                    }
                }
            }
            Step::Closed(thread) => {
                self.end_turn(&thread);
                let (over, left) = std::mem::take(&mut self.commands)
                    .into_iter()
                    .partition(|(of, _)| *of == thread);
                self.commands = left;
                for (_, item) in over {
                    self.end_command(item);
                }
            }
        }
    }

    /// Whether what now runs can be kept; if not, its end will not be known.
    fn has_room(&mut self, held: usize, ids: &[&str]) -> bool {
        let has_room = fits(held, ids);
        self.is_unknown |= !has_room;
        has_room
    }

    fn start_turn(&mut self, thread: String) {
        if self.has_room(self.turns.len(), &[&thread]) {
            self.turns.insert(thread);
        }
    }

    /// What the thread still asked goes with its turn.
    fn end_turn(&mut self, thread: &str) {
        self.turns.remove(thread);
        self.asked.retain(|_, of| of.as_str() != thread);
    }

    fn end_command(&mut self, item: String) {
        self.listed.remove(&item);
        if item.len() > MAX_ID_BYTES {
            return;
        }
        if self.ended.len() == MAX_ENDED {
            self.ended.pop_front();
        }
        self.ended.push_back(item);
    }
}

/// Which threads are the conversation's own: those its connection joined, the agents that items
/// in its own threads name, and the agents of those.
#[derive(Debug, Default)]
struct Own {
    threads: BTreeSet<String>,
    /// The agents named in any other thread, which may still turn out to be its own.
    elsewhere: BTreeMap<String, BTreeSet<String>>,
    /// Some did not fit, so any thread may be its own.
    is_unsure: bool,
}

impl Own {
    fn has(&self, thread: &str) -> bool {
        self.is_unsure || self.threads.contains(thread)
    }

    /// With the thread come the agents named in it so far, and theirs.
    fn add(&mut self, thread: String) {
        let mut found = vec![thread];
        while let Some(thread) = found.pop() {
            if self.threads.contains(&thread) {
                continue;
            }
            if !fits(self.threads.len(), &[&thread]) {
                self.is_unsure = true;
                return;
            }
            found.extend(self.elsewhere.remove(&thread).unwrap_or_default());
            self.threads.insert(thread);
        }
    }

    /// An item in `thread` names `agent`.
    fn name(&mut self, thread: &str, agent: String) {
        if self.threads.contains(thread) {
            self.add(agent);
            return;
        }
        let held: usize = self.elsewhere.values().map(BTreeSet::len).sum();
        if fits(held, &[thread, &agent]) {
            let named = self.elsewhere.entry(thread.to_owned()).or_default();
            named.insert(agent);
        } else {
            self.is_unsure = true;
        }
    }
}

/// Whether one more can be kept beside those `held` of its kind.
fn fits(held: usize, ids: &[&str]) -> bool {
    held < MAX_TRACKED && ids.iter().all(|id| id.len() <= MAX_ID_BYTES)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// The conversation's own thread, one of an agent of it, one of an agent of that one, and
    /// somebody else's conversation.
    const MAIN: &str = "thread-main";
    const AGENT: &str = "thread-agent";
    const DEEPER: &str = "thread-deeper";
    const OTHER: &str = "thread-other";

    fn read(line: &Value) -> Option<Step> {
        step(&serde_json::to_vec(line).unwrap())
    }

    fn hear(work: &mut Work, lines: &[Value]) {
        for step in lines.iter().filter_map(read) {
            work.apply(step);
        }
    }

    fn heard(lines: &[Value]) -> Work {
        let mut work = Work::default();
        hear(&mut work, lines);
        work
    }

    fn turn(method: &str, thread: &str, id: &str, status: &str) -> Value {
        json!({
            "method": method,
            "params": {
                "threadId": thread,
                "turn": {
                    "id": id, "clientTurnId": null, "rootTurnId": id, "items": [],
                    "itemsView": "full", "status": status, "error": null,
                },
            },
            "emittedAtMs": 1_700_000_000,
        })
    }

    fn begins(thread: &str) -> Value {
        turn("turn/started", thread, "turn-1", "inProgress")
    }

    fn ends(thread: &str) -> Value {
        turn("turn/completed", thread, "turn-1", "completed")
    }

    fn command(method: &str, thread: &str, item: &str, status: &str) -> Value {
        json!({
            "method": method,
            "params": {
                "item": {
                    "type": "commandExecution", "id": item, "processId": "4711",
                    "command": "/bin/bash -lc 'npm run dev'", "cwd": "/home/u/app",
                    "source": "unifiedExecStartup", "status": status, "aggregatedOutput": null,
                },
                "threadId": thread,
                "turnId": "turn-1",
            },
            "emittedAtMs": 1_700_000_000,
        })
    }

    fn runs(thread: &str, item: &str) -> Value {
        command("item/started", thread, item, "inProgress")
    }

    fn ran(thread: &str, item: &str) -> Value {
        command("item/completed", thread, item, "completed")
    }

    /// An item that names an agent from its start, as newer models' do.
    fn calls(thread: &str, agent: &str) -> Value {
        json!({
            "method": "item/started",
            "params": {
                "item": {
                    "type": "subAgentActivity", "id": "call-9", "kind": "started",
                    "agentThreadId": agent, "agentPath": "/root/counter",
                },
                "threadId": thread,
                "turnId": "turn-1",
            },
        })
    }

    /// One that names agents only once it is over, as older models' do.
    fn called(thread: &str, agents: &[&str]) -> Value {
        json!({
            "method": "item/completed",
            "params": {
                "item": {
                    "type": "collabAgentToolCall", "id": "call-9", "tool": "spawnAgent",
                    "status": "completed", "senderThreadId": thread, "receiverThreadIds": agents,
                    "prompt": "Count the files", "agentsStates": {},
                },
                "threadId": thread,
                "turnId": "turn-1",
            },
        })
    }

    fn asks(id: Value, thread: &str) -> Value {
        json!({
            "method": "item/commandExecution/requestApproval",
            "id": id,
            "params": {
                "kind": "command", "threadId": thread, "turnId": "turn-1", "itemId": "call-1",
                "approvalId": null, "command": "npm publish", "cwd": "/home/u/app",
            },
        })
    }

    fn settled(id: Value, thread: &str) -> Value {
        json!({
            "method": "serverRequest/resolved",
            "params": {"threadId": thread, "requestId": id},
        })
    }

    fn active(flags: &[&str]) -> Value {
        json!({"type": "active", "activeFlags": flags})
    }

    fn status(thread: &str, status: Value) -> Value {
        json!({
            "method": "thread/status/changed",
            "params": {"threadId": thread, "status": status},
        })
    }

    /// What `thread/start`, `thread/resume` and `thread/fork` are answered with.
    fn joined(thread: &str, status: Value) -> Value {
        json!({
            "id": 3,
            "result": {
                "thread": {"id": thread, "status": status, "cwd": "/home/u/app", "turns": []},
                "model": "example-model", "cwd": "/home/u/app", "approvalPolicy": "on-request",
                "approvalsReviewer": "user", "sandbox": {"type": "dangerFullAccess"},
            },
        })
    }

    /// Joins a thread no turn runs in.
    fn joins(thread: &str) -> Value {
        joined(thread, json!({"type": "idle"}))
    }

    fn terminal(item: &str) -> Value {
        json!({
            "itemId": item, "processId": "4711", "command": "npm run dev",
            "cwd": "/home/u/app", "osPid": null, "cpuPercent": null, "rssKb": null,
        })
    }

    /// What `thread/backgroundTerminals/list` is answered with.
    fn terminals(items: &[&str]) -> Value {
        let data: Vec<_> = items.iter().map(|item| terminal(item)).collect();
        json!({"id": 4, "result": {"data": data, "nextCursor": null}})
    }

    #[test]
    fn a_thread_works_from_a_turns_start_to_its_end() {
        assert!(!heard(&[]).is_busy());
        let running = heard(&[begins(MAIN)]);
        assert!(running.is_busy());
        assert!(!running.is_waiting(), "nobody was asked anything");
        for status in ["completed", "interrupted", "failed"] {
            let ended = turn("turn/completed", MAIN, "turn-1", status);
            assert!(!heard(&[begins(MAIN), ended]).is_busy(), "{status}");
        }
    }

    /// A review starts under one id and ends under another.
    #[test]
    fn a_turn_ends_whatever_its_id() {
        let review = turn("turn/started", MAIN, "turn-2", "inProgress");
        assert!(!heard(&[review, ends(MAIN)]).is_busy());
    }

    #[test]
    fn an_agent_can_go_on_after_the_conversations_own_turn() {
        let mut work = heard(&[begins(MAIN), begins(AGENT), ends(MAIN)]);
        assert!(work.is_busy(), "the agent still works");
        hear(&mut work, &[begins(MAIN), ends(AGENT)]);
        assert!(work.is_busy(), "now the conversation itself does");
        hear(&mut work, &[ends(MAIN)]);
        assert!(!work.is_busy());
    }

    #[test]
    fn a_request_waits_for_the_person_until_it_is_settled() {
        let mut work = heard(&[joins(MAIN), begins(MAIN), asks(json!(0), MAIN)]);
        assert!(work.is_busy());
        assert!(work.is_waiting());
        hear(&mut work, &[settled(json!("0"), MAIN)]);
        hear(&mut work, &[settled(json!(1), MAIN)]);
        assert!(work.is_waiting(), "those were other requests");
        hear(&mut work, &[settled(json!(0), MAIN)]);
        assert!(!work.is_waiting());
        assert!(work.is_busy(), "the turn goes on");
    }

    #[test]
    fn a_turns_end_withdraws_what_its_own_thread_asked() {
        let mut work = heard(&[joins(MAIN), calls(MAIN, AGENT)]);
        hear(&mut work, &[begins(MAIN), asks(json!(0), MAIN)]);
        hear(&mut work, &[begins(AGENT), asks(json!(1), AGENT)]);
        hear(&mut work, &[ends(MAIN)]);
        assert!(work.is_waiting(), "the agent still asks");
        hear(&mut work, &[ends(AGENT)]);
        assert!(!work.is_waiting());
        assert!(!work.is_busy());
        hear(&mut work, &[settled(json!(1), AGENT)]);
        assert!(!work.is_busy(), "the server may say so only now");
    }

    #[test]
    fn a_request_is_a_question_when_it_names_a_thread() {
        let token = json!({
            "method": "account/chatgptAuthTokens/refresh",
            "id": 1,
            "params": {"reason": "unauthorized", "previousAccountId": null},
        });
        assert!(!heard(&[token]).is_busy());
        let unheard_of = json!({
            "method": "item/somethingNew/request",
            "id": "ask-1",
            "params": {"threadId": MAIN, "turnId": null},
        });
        let asked = heard(&[joins(MAIN), unheard_of]);
        assert!(asked.is_waiting(), "whatever it asks");
    }

    #[test]
    fn a_question_of_somebody_elses_agent_is_not_for_this_conversation() {
        let mut work = heard(&[joins(MAIN), begins(OTHER), asks(json!(0), OTHER)]);
        assert!(!work.is_waiting());
        assert!(work.is_busy(), "nothing says yet whose agent it is");
        hear(&mut work, &[asks(json!(1), MAIN)]);
        assert!(work.is_waiting());
        hear(&mut work, &[settled(json!(1), MAIN)]);
        assert!(!work.is_waiting(), "only the other one is still open");
        assert!(work.is_busy());
    }

    #[test]
    fn an_agent_is_the_conversations_own_once_an_item_of_it_names_the_agent() {
        for names in [calls(MAIN, AGENT), called(MAIN, &[OTHER, AGENT])] {
            let mut work = heard(&[joins(MAIN), names.clone(), asks(json!(0), AGENT)]);
            assert!(work.is_waiting());
            hear(&mut work, &[settled(json!(0), AGENT)]);
            assert!(!work.is_waiting());

            let mut work = heard(&[joins(MAIN), begins(AGENT), asks(json!(0), AGENT)]);
            assert!(!work.is_waiting(), "it can ask before it is named");
            hear(&mut work, &[names]);
            assert!(work.is_waiting());
        }
    }

    #[test]
    fn the_agents_of_its_agents_are_its_own_in_whatever_order_they_are_told() {
        let told = [joins(MAIN), calls(MAIN, AGENT), calls(AGENT, DEEPER)];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let mut work = heard(&[asks(json!(0), DEEPER)]);
            for line in order {
                assert!(!work.is_waiting(), "{order:?}");
                hear(&mut work, &[told[line].clone()]);
            }
            assert!(work.is_waiting(), "{order:?}");
        }
    }

    /// An agent can write to the one that started it.
    #[test]
    fn who_names_one_of_its_threads_is_not_its_own_for_that() {
        let mut work = heard(&[calls(AGENT, DEEPER), calls(DEEPER, AGENT)]);
        hear(&mut work, &[joins(MAIN), calls(AGENT, MAIN)]);
        hear(&mut work, &[asks(json!(0), DEEPER)]);
        assert!(!work.is_waiting());
        hear(&mut work, &[calls(MAIN, AGENT)]);
        assert!(work.is_waiting());
    }

    #[test]
    fn an_agent_joined_after_a_reconnect_is_its_own() {
        let waits = joined(AGENT, active(&["waitingOnApproval"]));
        let mut work = heard(&[joins(MAIN), asks(json!(0), AGENT)]);
        assert!(!work.is_waiting());
        hear(&mut work, &[waits]);
        assert!(work.is_waiting());
    }

    #[test]
    fn an_item_that_names_no_agent_says_nothing() {
        assert_eq!(read(&called(MAIN, &[])), None);
        let mut nobody = calls(MAIN, AGENT);
        nobody["params"]["item"]["agentThreadId"] = Value::Null;
        assert_eq!(read(&nobody), None);
    }

    #[test]
    fn with_more_agents_than_can_be_kept_every_question_counts_as_its_own() {
        for (names, count, is_unsure) in [
            (MAIN, MAX_TRACKED - 1, false),
            (MAIN, MAX_TRACKED, true),
            (AGENT, MAX_TRACKED, false),
            (AGENT, MAX_TRACKED + 1, true),
        ] {
            let mut work = heard(&[joins(MAIN)]);
            for n in 0..count {
                hear(&mut work, &[calls(names, &format!("agent-{n}"))]);
            }
            hear(&mut work, &[asks(json!(0), OTHER)]);
            assert_eq!(work.is_waiting(), is_unsure, "{count} named by {names}");
            hear(&mut work, &[settled(json!(0), OTHER)]);
            assert!(!work.is_waiting());
            assert!(!work.is_busy(), "naming them is no work");
        }
        let long = "x".repeat(MAX_ID_BYTES + 1);
        for line in [
            joins(&long),
            calls(MAIN, &long),
            calls(AGENT, &long),
            calls(&long, AGENT),
        ] {
            let work = heard(&[joins(MAIN), line, asks(json!(0), OTHER)]);
            assert!(work.is_waiting());
        }
    }

    #[test]
    fn a_command_can_outlive_its_turn() {
        let mut work = heard(&[begins(MAIN), runs(MAIN, "call-1"), ends(MAIN)]);
        assert!(work.is_busy(), "it runs in the background");
        assert!(!work.is_waiting());
        hear(&mut work, &[begins(MAIN), ends(MAIN)]);
        assert!(work.is_busy(), "later turns leave it alone");
        hear(&mut work, &[ran(MAIN, "call-1")]);
        assert!(!work.is_busy());
    }

    #[test]
    fn a_command_that_ends_in_its_turn_leaves_nothing_running() {
        let lines = [runs(MAIN, "call-1"), ran(MAIN, "call-1"), ends(MAIN)];
        assert!(!heard(&lines).is_busy());
    }

    #[test]
    fn commands_are_told_apart_by_thread_and_item() {
        let mut work = heard(&[runs(MAIN, "call-1"), runs(AGENT, "call-1")]);
        hear(&mut work, &[ran(MAIN, "call-1"), ran(AGENT, "call-2")]);
        assert!(work.is_busy());
        hear(&mut work, &[ran(AGENT, "call-1")]);
        assert!(!work.is_busy());
    }

    #[test]
    fn other_items_are_no_work_of_their_own() {
        for kind in ["agentMessage", "fileChange", "mcpToolCall", "reasoning"] {
            let mut item = runs(MAIN, "call-1");
            item["params"]["item"]["type"] = json!(kind);
            assert_eq!(read(&item), None, "{kind}");
        }
    }

    #[test]
    fn joining_a_thread_tells_whether_a_turn_runs_in_it() {
        let mut work = heard(&[joined(MAIN, active(&[]))]);
        assert!(work.is_busy());
        hear(&mut work, &[ends(MAIN)]);
        assert!(!work.is_busy());
        for kind in ["idle", "systemError"] {
            let answer = joined(MAIN, json!({"type": kind}));
            assert!(!heard(&[begins(MAIN), answer]).is_busy(), "{kind}");
        }
    }

    #[test]
    fn a_question_still_open_comes_again_after_a_reconnect() {
        let mut work = heard(&[joined(MAIN, active(&["waitingOnApproval"]))]);
        assert!(work.is_busy());
        assert!(!work.is_waiting(), "the request itself is yet to come");
        hear(&mut work, &[asks(json!(0), MAIN), asks(json!(0), MAIN)]);
        assert!(work.is_waiting());
        hear(&mut work, &[settled(json!(0), MAIN)]);
        assert!(!work.is_waiting(), "it was one and the same");
        assert!(work.is_busy());
        hear(&mut work, &[ends(MAIN)]);
        assert!(!work.is_busy());
    }

    #[test]
    fn a_list_of_terminals_tells_what_ran_before_the_reconnect() {
        let mut work = heard(&[joins(MAIN), terminals(&["call-1", "call-2"])]);
        assert!(work.is_busy());
        assert!(!work.is_waiting());
        hear(&mut work, &[ran(MAIN, "call-1")]);
        assert!(work.is_busy(), "the other one still runs");
        hear(&mut work, &[ran(MAIN, "call-2")]);
        assert!(!work.is_busy());
        assert!(!heard(&[terminals(&[])]).is_busy());
    }

    /// Joining in the middle of a turn may tell the start of its commands once more.
    #[test]
    fn a_command_told_of_twice_still_ends_once() {
        let (told, listed) = (runs(MAIN, "call-1"), terminals(&["call-1"]));
        for lines in [[told.clone(), listed.clone()], [listed, told]] {
            let mut work = heard(&lines);
            assert!(work.is_busy());
            hear(&mut work, &[ran(MAIN, "call-1")]);
            assert!(!work.is_busy());
        }
    }

    #[test]
    fn a_list_does_not_bring_back_a_command_that_ended() {
        let ended = ran(MAIN, "call-1");
        let crossed = [ended.clone(), terminals(&["call-1"])];
        assert!(!heard(&crossed).is_busy());
        let mut work = heard(&[runs(MAIN, "call-1"), ended]);
        hear(&mut work, &[terminals(&["call-1", "call-2"])]);
        assert!(work.is_busy(), "the other one runs");
        hear(&mut work, &[ran(MAIN, "call-2")]);
        assert!(!work.is_busy());
    }

    #[test]
    fn answers_that_only_read_about_a_conversation_say_nothing() {
        let thread = json!({"id": OTHER, "status": active(&[]), "cwd": "/home/u/other"});
        let answers = [
            json!({"id": 5, "result": {"thread": thread, "readState": null}}),
            json!({"id": 6, "result": {"data": [thread], "nextCursor": null}}),
            json!({"id": 7, "result": {"data": [OTHER], "nextCursor": null}}),
            json!({"id": 8, "result": {"data": [{"itemId": "call-1"}]}}),
            json!({"id": 9, "result": null}),
            json!({"id": 10, "error": {"code": -32600, "message": "no such thread"}}),
        ];
        for answer in answers {
            assert_eq!(read(&answer), None, "{answer}");
        }
    }

    #[test]
    fn news_of_somebody_elses_conversation_starts_no_work() {
        let thread = json!({"id": OTHER, "status": active(&[]), "cwd": "/home/u/other"});
        let work = heard(&[
            json!({"method": "thread/started", "params": {"thread": thread}}),
            status(OTHER, active(&[])),
            status(OTHER, active(&["waitingOnApproval"])),
        ]);
        assert!(!work.is_busy());
        let mut own = heard(&[begins(MAIN)]);
        hear(&mut own, &[status(OTHER, json!({"type": "idle"}))]);
        assert!(own.is_busy(), "nor does it end any here");
    }

    #[test]
    fn a_status_ends_a_turn_whose_end_is_not_told() {
        for kind in ["idle", "systemError"] {
            let over = status(MAIN, json!({"type": kind}));
            let mut work = heard(&[begins(MAIN), asks(json!(0), MAIN), over.clone()]);
            assert!(!work.is_busy(), "{kind}");
            hear(&mut work, &[runs(MAIN, "call-1"), over]);
            assert!(work.is_busy(), "a command does not end with it");
        }
    }

    #[test]
    fn nothing_is_left_of_a_thread_the_server_put_away() {
        let closed = json!({"method": "thread/closed", "params": {"threadId": MAIN}});
        for over in [closed, status(MAIN, json!({"type": "notLoaded"}))] {
            let mut work = heard(&[
                joins(MAIN),
                begins(MAIN),
                asks(json!(0), MAIN),
                runs(MAIN, "call-1"),
                runs(AGENT, "call-2"),
                terminals(&["call-1"]),
                over,
                terminals(&["call-1"]),
            ]);
            assert!(!work.is_waiting());
            assert!(work.is_busy(), "the agent's command is not its own");
            hear(&mut work, &[ran(AGENT, "call-2")]);
            assert!(!work.is_busy());
        }
    }

    #[test]
    fn a_shortened_line_says_the_same() {
        let mut long = runs(MAIN, "call-1");
        long["params"]["item"]["command"] = json!("npm test && ".repeat(30));
        long["_cut"] = json!([{"at": "/params/item/command", "total": 2_000_000}]);
        assert_eq!(read(&long), read(&runs(MAIN, "call-1")));
        let mut answer = joined(MAIN, active(&[]));
        answer["_cut"] = json!([{"at": "/result/thread/turns", "total": 5000}]);
        assert!(heard(&[answer]).is_busy());
        let mut list = terminals(&["call-1"]);
        list["_cut"] = json!([{"at": "/result/data/0/command", "total": 2_000_000}]);
        assert!(!heard(&[list, ran(MAIN, "call-1")]).is_busy());
    }

    #[test]
    fn a_list_with_entries_left_out_keeps_the_conversation_busy() {
        let mut list = terminals(&["call-1"]);
        list["_cut"] = json!([{"at": "/result/data", "total": 5000}]);
        let work = heard(&[list, ran(MAIN, "call-1")]);
        assert!(work.is_busy(), "nobody knows of the others");
    }

    #[test]
    fn the_relays_own_lines_say_nothing() {
        let lines = [
            begins(MAIN),
            asks(json!(0), MAIN),
            runs(MAIN, "call-1"),
            joined(MAIN, active(&[])),
            calls(MAIN, AGENT),
            terminals(&["call-1"]),
            ends(MAIN),
        ];
        for mut line in lines {
            line["type"] = json!("closed");
            assert_eq!(read(&line), None, "{line}");
        }
    }

    #[test]
    fn messages_nobody_knows_say_nothing() {
        let server = json!({
            "method": "mcpServer/startupStatus/updated",
            "params": {"threadId": MAIN, "name": "docs", "status": "starting"},
        });
        let unheard_of = json!({
            "method": "turn/somethingNew",
            "params": {"threadId": MAIN, "status": active(&[])},
        });
        assert!(!heard(&[server, unheard_of]).is_busy());
    }

    #[test]
    fn a_line_nobody_can_read_says_nothing() {
        for line in ["", "not json", "null", "7", "[]", "{}", "[null, null]"] {
            assert_eq!(step(line.as_bytes()), None, "{line}");
        }
        assert_eq!(step(&[0xff, 0xfe, b'{']), None);
        let whole = serde_json::to_vec(&begins(MAIN)).unwrap();
        for end in 0..whole.len() {
            assert_eq!(step(&whole[..end]), None, "cut off at {end}");
        }
        let nested = "[".repeat(100_000);
        for field in ["id", "type", "method", "params"] {
            let line = format!(r#"{{"method": "turn/started", "{field}": {nested}"#);
            assert_eq!(step(line.as_bytes()), None, "{field}");
        }
        let odd = json!({"method": "turn/started", "params": {"threadId": 7}});
        assert_eq!(read(&odd), None);
    }

    #[test]
    fn what_does_not_fit_counts_as_work_from_then_on() {
        let threads: Vec<_> = (0..=MAX_TRACKED).map(|n| format!("thread-{n}")).collect();
        for (count, is_busy) in [(MAX_TRACKED, false), (MAX_TRACKED + 1, true)] {
            let mut work = Work::default();
            for thread in &threads[..count] {
                hear(&mut work, &[begins(thread)]);
            }
            for thread in &threads[..count] {
                hear(&mut work, &[ends(thread)]);
            }
            assert_eq!(work.is_busy(), is_busy, "{count} at once");
        }
        let long = "x".repeat(MAX_ID_BYTES + 1);
        assert!(heard(&[begins(&long), ends(&long)]).is_busy());
        assert!(heard(&[runs(MAIN, &long), ran(MAIN, &long)]).is_busy());
        assert!(heard(&[asks(json!(long), MAIN), ends(MAIN)]).is_busy());
    }

    #[test]
    fn a_server_gone_wrong_does_not_grow_it_without_end() {
        let mut work = Work::default();
        for n in 0..2 * MAX_TRACKED {
            let (thread, item) = (format!("thread-{n}"), format!("call-{n}"));
            hear(&mut work, &[joins(&thread), calls(&item, &thread)]);
            hear(&mut work, &[begins(&thread), asks(json!(n), &thread)]);
            hear(&mut work, &[runs(&thread, &item), terminals(&[&item])]);
            hear(&mut work, &[ran(&thread, &format!("other-{n}"))]);
        }
        assert_eq!(work.turns.len(), MAX_TRACKED);
        assert_eq!(work.asked.len(), MAX_TRACKED);
        assert_eq!(work.commands.len(), MAX_TRACKED);
        assert_eq!(work.listed.len(), MAX_TRACKED);
        assert_eq!(work.ended.len(), MAX_ENDED);
        assert_eq!(work.own.threads.len(), MAX_TRACKED);
        assert_eq!(work.own.elsewhere.len(), MAX_TRACKED);
    }

    #[test]
    fn the_commands_that_ended_last_are_the_ones_remembered() {
        let mut work = Work::default();
        for n in 0..=MAX_ENDED {
            hear(&mut work, &[ran(MAIN, &format!("call-{n}"))]);
        }
        let last = format!("call-{MAX_ENDED}");
        hear(&mut work, &[terminals(&["call-1", &last])]);
        assert!(!work.is_busy());
        hear(&mut work, &[terminals(&["call-0"])]);
        assert!(work.is_busy(), "only so many are");
    }
}
