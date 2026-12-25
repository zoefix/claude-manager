#![allow(dead_code)]
//! A Codex conversation driven as the daemon drives it, against an official server the test
//! plays: it sees what the engine asks, answers it or not, and tells what happens. Time passes
//! only when it is let pass.

mod next;
mod panel;
pub mod past;
#[path = "../support/viewer.rs"]
mod viewer;

use cm_chat::codex::{
    CodexConfig, CodexConversation, CodexEffects, CodexFact, CodexInput, CodexRequest, CodexStart,
};
use cm_chat::conversation::{CommandOutcome, PersonMessages, TimerId, ViewerCommand};
use cm_chat_proto::{
    Capability, Card, CardState, ChatCommand, ChatEvent, ChatImage, ChatItem, ChatRef,
    ConversationState, ImageType, ItemBody, PermissionModeId, Timestamp, ViewerKind, ViewerRef,
    parse_request,
};
use serde_json::{Map, Value, json};

pub use viewer::Viewer;

pub const MAIN: &str = "01a00000-0000-7000-8000-00000000000a";
pub const SUB: &str = "01a00000-0000-7000-8000-00000000000b";
pub const START_MS: i64 = 1_800_000_000_000;
/// What the server says of a conversation it has nothing of.
pub const GONE: &str = "no rollout found for thread id x";
/// Every one of them says who decides.
const DECIDED: [&str; 5] = [
    "thread/start",
    "thread/resume",
    "thread/fork",
    "thread/settings/update",
    "turn/start",
];

pub struct Bed {
    pub conversation: CodexConversation,
    pub now: i64,
    pub is_closed: bool,
    person: PersonMessages,
    line: u64,
    keys: u32,
    events: Vec<ChatEvent>,
    /// What went to the relay and the test has not looked at yet, in order.
    sent: Vec<Value>,
    /// The questions which skills there are, asked whenever the conversation opens.
    skills_asked: Vec<Value>,
    /// Images the engine wants stored, and nobody has yet.
    images: Vec<ChatImage>,
    replies: Vec<CommandOutcome>,
    timers: Vec<(i64, TimerId)>,
}

pub fn config(start: CodexStart, person: PersonMessages) -> CodexConfig {
    CodexConfig {
        chat: ChatRef {
            instance: "11111111-2222-4333-8444-555555555555"
                .parse()
                .expect("an instance id"),
            session: "22222222-2222-4333-8444-555555555555".to_owned(),
        },
        epoch: "epoch1".to_owned(),
        cwd: "/work".to_owned(),
        title: String::new(),
        start,
        mode: Some(PermissionModeId::Default),
        model: None,
        effort: None,
        tier: None,
        request_prefix: "t".to_owned(),
        person,
        models: Vec::new(),
        settings: Map::new(),
        instructions: None,
    }
}

pub fn page(turns: Value) -> Value {
    json!({ "data": turns, "nextCursor": null, "backwardsCursor": null })
}

/// The answer that opens `thread`, with the newest of its turns first.
pub fn opened(thread: &str, status: &str, turns: Option<Value>) -> Value {
    let mut answer = json!({
        "thread": { "id": thread, "status": { "type": status }, "turns": [] },
        "model": "gpt-5.5",
        "cwd": "/work",
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandbox": { "type": "readOnly" },
        "reasoningEffort": null,
    });
    if let Some(turns) = turns {
        answer["initialTurnsPage"] = page(turns);
    }
    answer
}

impl Bed {
    pub fn with(config: CodexConfig) -> Self {
        let person = config.person;
        let (conversation, effects) = CodexConversation::new(at(START_MS), config);
        let mut bed = Self {
            conversation,
            now: START_MS,
            is_closed: false,
            person,
            line: 0,
            keys: 0,
            events: Vec::new(),
            sent: Vec::new(),
            skills_asked: Vec::new(),
            images: Vec::new(),
            replies: Vec::new(),
            timers: Vec::new(),
        };
        bed.take(effects);
        bed
    }

    /// A new conversation, open and idle.
    pub fn open() -> Self {
        Self::open_for(PersonMessages::AfterTurn)
    }

    pub fn open_for(person: PersonMessages) -> Self {
        let mut bed = Self::with(config(CodexStart::New, person));
        bed.connect();
        bed.answer("thread/start", opened(MAIN, "idle", None));
        bed
    }

    /// One from before, with `turns` of its history, the newest first; nothing else of it runs.
    pub fn resumed(status: &str, turns: Value) -> Self {
        let start = CodexStart::Resume {
            thread: MAIN.to_owned(),
        };
        let mut bed = Self::with(config(start, PersonMessages::AfterTurn));
        bed.come_back(status, turns);
        bed
    }

    /// A new relay that has found the server.
    pub fn connect(&mut self) {
        self.sent.clear();
        self.skills_asked.clear();
        self.line = 0;
        self.fact(CodexFact::RelayOpened);
        self.hear(json!({ "type": "ready", "version": "0.180.0" }));
    }

    /// The conversation is taken up over a new connection, and nothing else of it runs.
    pub fn come_back(&mut self, status: &str, turns: Value) {
        self.connect();
        self.answer("thread/resume", opened(MAIN, status, Some(turns)));
        if self.is_asked("thread/list") {
            self.answer("thread/backgroundTerminals/list", page(json!([])));
            self.answer("thread/list", page(json!([])));
        }
    }

    fn take(&mut self, effects: CodexEffects) {
        self.events.extend(effects.events);
        for request in effects.requests {
            match request {
                CodexRequest::Send(line) => {
                    let method = line["method"].as_str().unwrap_or_default();
                    if DECIDED.contains(&method) {
                        assert_eq!(line["params"]["approvalsReviewer"], "user", "{line}");
                    }
                    if method == "skills/list" {
                        self.skills_asked.push(line);
                    } else {
                        self.sent.push(line);
                    }
                }
                CodexRequest::StartTimer { id, after } => {
                    let after = i64::try_from(after.as_millis()).unwrap_or(i64::MAX);
                    self.timers.push((self.now + after, id));
                }
                CodexRequest::Close => self.is_closed = true,
                CodexRequest::StoreImage { image } => self.images.push(image),
            }
        }
        self.replies.extend(effects.reply);
    }

    pub fn input(&mut self, input: CodexInput) {
        let effects = self.conversation.handle(at(self.now), input);
        self.take(effects);
    }

    pub fn fact(&mut self, fact: CodexFact) {
        self.input(CodexInput::Fact(fact));
    }

    /// The next line of the relay.
    pub fn hear(&mut self, value: Value) {
        self.line += 1;
        let line = self.line;
        self.input(CodexInput::Line { line, value });
    }

    pub fn note(&mut self, method: &str, params: Value) {
        self.hear(json!({ "method": method, "params": params }));
    }

    pub fn is_asked(&self, method: &str) -> bool {
        self.sent.iter().any(|line| line["method"] == method)
    }

    /// Takes the oldest request of `method`: its id and what it says.
    pub fn asked(&mut self, method: &str) -> (Value, Value) {
        let at = self.sent.iter().position(|line| line["method"] == method);
        let sent: Vec<&Value> = self.sent.iter().map(|line| &line["method"]).collect();
        let at = at.unwrap_or_else(|| panic!("{method} was not asked, but {sent:?}"));
        let line = self.sent.remove(at);
        (line["id"].clone(), line["params"].clone())
    }

    /// Answers the oldest request of `method`; what it said.
    pub fn answer(&mut self, method: &str, result: Value) -> Value {
        let (id, params) = self.asked(method);
        self.hear(json!({ "id": id, "result": result }));
        params
    }

    pub fn refuse(&mut self, method: &str, message: &str) -> Value {
        let (id, params) = self.asked(method);
        self.hear(json!({ "id": id, "error": { "code": -32600, "message": message } }));
        params
    }

    /// How often the engine asked which skills there are since they were last told.
    pub fn times_asked_for_skills(&self) -> usize {
        self.skills_asked.len()
    }

    /// The folders it asked for the skills of when it last did.
    pub fn skills_asked_in(&self) -> &Value {
        let last = self.skills_asked.last();
        &last.expect("the skills were asked for")["params"]["cwds"]
    }

    /// Answers with the skills of these names, each at [`skill_path`].
    pub fn has_skills(&mut self, names: &[&str]) {
        let skill = |name: &&str| {
            json!({
                "name": name,
                "description": format!("What {name} does"),
                "path": skill_path(name),
                "scope": "user",
                "enabled": true,
            })
        };
        let skills: Vec<Value> = names.iter().map(skill).collect();
        let asked = std::mem::take(&mut self.skills_asked);
        let last = asked.last().expect("the skills were asked for");
        assert_eq!(last["params"], json!({ "cwds": ["/work"] }));
        let result = json!({ "data": [{ "cwd": "/work", "skills": skills, "errors": [] }] });
        self.hear(json!({ "id": last["id"], "result": result }));
    }

    /// The server has nothing of the conversation, nor of what it was given for it, however often
    /// it is asked.
    pub fn is_forgotten(&mut self) {
        for _ in 0..10 {
            self.refuse("thread/resume", GONE);
            assert_eq!(self.state(), ConversationState::Replying);
            assert!(!self.is_asked("thread/resume") && !self.is_asked("thread/start"));
            self.wait(1_000);
        }
        self.refuse("thread/resume", GONE);
    }

    /// Lines of the engine's that are no requests: answers, and what is for the relay itself.
    pub fn other_lines(&mut self) -> Vec<Value> {
        let (other, asked) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|line| line.get("method").is_none());
        self.sent = asked;
        other
    }

    pub fn has_nothing_to_send(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn act(&mut self, action: Value) -> CommandOutcome {
        self.act_with(action, Vec::new())
    }

    fn act_with(&mut self, action: Value, images: Vec<ChatImage>) -> CommandOutcome {
        self.keys += 1;
        let key = format!("key-{}", self.keys);
        self.act_under(&key, action, images)
    }

    /// As by a page that never heard what became of the action.
    pub fn act_again(&mut self, key: &str, action: Value) -> CommandOutcome {
        self.act_under(key, action, Vec::new())
    }

    fn act_under(&mut self, key: &str, action: Value, images: Vec<ChatImage>) -> CommandOutcome {
        let command = self.command(key, action, images);
        self.input(CodexInput::Command(command));
        self.replies.pop().expect("a reply")
    }

    /// As by a phone that may do whatever the desktop may.
    pub fn act_on_the_phone(&mut self, action: Value) -> CommandOutcome {
        self.act_on_a_phone_given(&[], action)
    }

    /// The same by one that was given `more`.
    pub fn act_on_a_phone_given(&mut self, more: &[Capability], action: Value) -> CommandOutcome {
        self.keys += 1;
        let key = format!("key-{}", self.keys);
        let mut command = ViewerCommand {
            kind: ViewerKind::Phone,
            ..self.command(&key, action, Vec::new())
        };
        command.capabilities.extend_from_slice(more);
        self.input(CodexInput::Command(command));
        self.replies.pop().expect("a reply")
    }

    /// A message of the daemon's own, for the model's next step.
    pub fn next_step(&mut self, text: &str) {
        self.keys += 1;
        let key = format!("key-{}", self.keys);
        let action = json!({ "kind": "send", "text": text });
        let command = ViewerCommand {
            is_persons: false,
            ..self.command(&key, action, Vec::new())
        };
        self.input(CodexInput::NextStep(command));
        let outcome = self.replies.pop().expect("a reply");
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    fn command(&self, key: &str, action: Value, images: Vec<ChatImage>) -> ViewerCommand {
        let chat = self.conversation.chat().clone();
        let command = json!({ "chat": chat, "key": key, "action": action });
        let command: ChatCommand = parse_request(&command.to_string()).expect("a sound command");
        let mut capabilities = Capability::V1.to_vec();
        capabilities.extend_from_slice(Capability::DESKTOP);
        ViewerCommand {
            viewer: ViewerRef {
                id: "desktop".to_owned(),
                name: None,
            },
            kind: ViewerKind::Desktop,
            is_persons: true,
            capabilities,
            command,
            images,
            checked: None,
        }
    }

    pub fn send(&mut self, text: &str) {
        let outcome = self.act(json!({ "kind": "send", "text": text }));
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    pub fn send_with_image(&mut self, text: &str, image: &str) {
        self.send_with_images(text, &[image]);
    }

    pub fn send_with_images(&mut self, text: &str, images: &[&str]) {
        let action = json!({ "kind": "send", "text": text, "images": images });
        let image = |id: &&str| ChatImage {
            id: (*id).to_owned(),
            media_type: ImageType::Png,
            bytes: 3,
            thumbnail: None,
        };
        let outcome = self.act_with(action, images.iter().map(image).collect());
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Takes the images the engine wants stored: their ids.
    pub fn wanted_images(&mut self) -> Vec<String> {
        let images = std::mem::take(&mut self.images).into_iter();
        images.map(|image| image.id).collect()
    }

    /// Every image the engine wants stored is; how many there were.
    pub fn store_images(&mut self) -> usize {
        let images = std::mem::take(&mut self.images);
        for ChatImage { id: image, .. } in images.iter().cloned() {
            let path = format!("/images/{image}.png");
            self.fact(CodexFact::ImageStored { image, path });
        }
        images.len()
    }

    pub fn stop(&mut self) {
        let outcome = self.act(json!({ "kind": "stop" }));
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Lets `ms` pass, timers going off in their order.
    pub fn wait(&mut self, ms: i64) {
        let until = self.now + ms;
        loop {
            self.timers.sort();
            let Some(&(due, timer)) = self.timers.first().filter(|(due, _)| *due <= until) else {
                break;
            };
            self.timers.remove(0);
            self.now = due.max(self.now);
            self.input(CodexInput::Timer(timer));
        }
        self.now = until;
    }

    // What the server tells.

    pub fn turn_started(&mut self, thread: &str, turn: &str) {
        let turn = json!({ "id": turn, "status": "inProgress", "items": [] });
        self.note("turn/started", json!({ "threadId": thread, "turn": turn }));
    }

    pub fn turn_ended(&mut self, thread: &str, turn: &str, status: &str) {
        let turn = json!({
            "id": turn,
            "status": status,
            "items": [],
            "error": null,
            "completedAt": self.now / 1000,
        });
        self.note(
            "turn/completed",
            json!({ "threadId": thread, "turn": turn }),
        );
    }

    /// `item` begins, a moment after whatever happened before it.
    pub fn begins(&mut self, thread: &str, turn: &str, mut item: Value) {
        self.now += 10;
        item["startedAtMs"] = json!(self.now);
        item["completedAtMs"] = Value::Null;
        self.note(
            "item/started",
            json!({ "threadId": thread, "turnId": turn, "item": item }),
        );
    }

    pub fn ends(&mut self, thread: &str, turn: &str, mut item: Value) {
        item["startedAtMs"] = json!(self.now);
        self.now += 10;
        item["completedAtMs"] = json!(self.now);
        self.note(
            "item/completed",
            json!({ "threadId": thread, "turnId": turn, "item": item }),
        );
    }

    pub fn whole(&mut self, thread: &str, turn: &str, item: &Value) {
        self.begins(thread, turn, item.clone());
        self.ends(thread, turn, item.clone());
    }

    /// Our message, from the send to its place in the conversation, in a turn of its own.
    pub fn runs(&mut self, words: &str, turn: &str) {
        self.send(words);
        let asked = self.answer(
            "turn/start",
            json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } }),
        );
        self.turn_started(MAIN, turn);
        let said = person(&format!("item-of-{turn}-0000"), &asked);
        self.whole(MAIN, turn, &said);
    }

    // What the viewers see.

    pub fn viewer(&self) -> Viewer {
        let mut viewer = Viewer::default();
        for event in &self.events {
            viewer.apply(event);
        }
        viewer
    }

    pub fn items(&self) -> Vec<ChatItem> {
        self.viewer().ordered().into_iter().cloned().collect()
    }

    pub fn kinds(&self) -> Vec<String> {
        self.items().iter().map(|item| kind(&item.body)).collect()
    }

    pub fn state(&self) -> ConversationState {
        self.viewer().status.expect("a status").state
    }

    /// What waits: each message's words, and whether it waits for the person.
    pub fn queue(&self) -> Vec<(String, bool)> {
        let queue = self.viewer().queue.into_iter();
        queue.map(|entry| (entry.text, entry.is_failed)).collect()
    }

    pub fn cards(&self) -> Vec<(String, Card)> {
        let card = |item: ChatItem| match item.body {
            ItemBody::Card(card) => Some((item.id, *card)),
            _ => None,
        };
        self.items().into_iter().filter_map(card).collect()
    }

    pub fn card_states(&self) -> Vec<CardState> {
        let cards = self.cards().into_iter();
        cards.map(|(_, card)| card.state).collect()
    }
}

pub fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("a time in range")
}

pub fn skill_path(name: &str) -> String {
    format!("/home/lab/.codex/skills/{name}/SKILL.md")
}

/// The message a `turn/start` or `turn/steer` asked for, as the server's item.
pub fn person(id: &str, asked: &Value) -> Value {
    json!({
        "type": "userMessage",
        "id": id,
        "clientId": asked["clientUserMessageId"],
        "content": asked["input"],
    })
}

pub fn words(id: &str, text: &str) -> Value {
    json!({ "type": "agentMessage", "id": id, "text": text })
}

pub fn command(id: &str, status: &str) -> Value {
    json!({
        "type": "commandExecution",
        "id": id,
        "command": format!("/bin/bash -lc 'run {id}'"),
        "status": status,
        "processId": null,
    })
}

/// The item of the conversation itself that names its subagent.
pub fn names_the_subagent() -> Value {
    json!({
        "type": "subAgentActivity",
        "id": "call_000000000000sub",
        "kind": "started",
        "agentThreadId": SUB,
        "agentPath": "/root/counter",
    })
}

/// A command that waits for a yes, as the server asks for it.
pub fn asks_to_run(request: u32, thread: &str, turn: &str, item: &str) -> Value {
    json!({
        "id": request,
        "method": "item/commandExecution/requestApproval",
        "params": {
            "kind": "exec",
            "threadId": thread,
            "turnId": turn,
            "itemId": item,
            "command": "touch made.txt",
            "cwd": "/work",
            "reason": null,
            "proposedExecpolicyAmendment": null,
            "availableDecisions": ["accept", "decline"],
        },
    })
}

/// An item's kind, with what else tells it apart.
pub fn kind(body: &ItemBody) -> String {
    match body {
        ItemBody::User { text, .. } => format!("user {text}"),
        ItemBody::Assistant { text, .. } => format!("says {text}"),
        ItemBody::Thinking { .. } => "thinks".to_owned(),
        ItemBody::Tool(call) => format!("{} {:?}", call.name, call.state).to_lowercase(),
        ItemBody::Card(card) => format!("card {}", state_name(&card.state)),
        ItemBody::Notice { code, .. } => format!("notice {code}"),
        ItemBody::TurnEnd { reason, .. } => format!("end {reason:?}").to_lowercase(),
        other => format!("{other:?}"),
    }
}

fn state_name(state: &CardState) -> &'static str {
    match state {
        CardState::Pending => "waits",
        CardState::Answered { .. } => "answered",
        CardState::Cancelled => "cancelled",
        _ => "other",
    }
}
