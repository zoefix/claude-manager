#![allow(dead_code)]
//! A conversation driven as the daemon would drive it, with the bridge's lines as the desktop's
//! tests write them, a clock, timers that go off when time is advanced, and a viewer that applies
//! every event the way a viewer of the contract does.

pub mod own;
pub mod typing;
mod viewer;

pub use viewer::Viewer;

use cm_chat::conversation::{
    Checked, CommandOutcome, Config, Conversation, Effects, Fact, Input, Observation,
    PersonMessages, Request, TimerId, ViewerCommand, ViewerDesktopCommand,
};
use cm_chat_proto::Timestamp;
use cm_chat_proto::desktop::ChatDesktopCommand;
use cm_chat_proto::{
    Capability, ChatCommand, ChatEvent, ChatImage, ChatItem, ChatRef, ImageType, ItemBody,
    PermissionModeId, ViewerKind, ViewerRef, parse_request,
};
use serde_json::{Value, json};

pub const INSTANCE: &str = "11111111-2222-4333-8444-555555555555";
pub const SESSION: &str = "33333333-2222-4333-8444-555555555555";
pub const NEXT_SESSION: &str = "44444444-2222-4333-8444-555555555555";
pub const START_MS: i64 = 1_800_000_000_000;

pub fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("a time in range")
}

pub fn chat_ref(session: &str) -> ChatRef {
    ChatRef {
        instance: INSTANCE.parse().expect("an instance id"),
        session: session.to_owned(),
    }
}

pub fn config() -> Config {
    Config {
        chat: chat_ref(SESSION),
        epoch: "epoch1".to_owned(),
        cwd: "/work".to_owned(),
        title: String::new(),
        mode: Some(PermissionModeId::Default),
        model: None,
        effort: Some("xhigh".to_owned()),
        is_resumed: true,
        is_fork: false,
        request_prefix: "t".to_owned(),
        person: PersonMessages::AfterTurn,
        models: Vec::new(),
    }
}

pub fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

pub fn permission(id: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "permission", "tool": "Bash", "input": {}, "canRemember": false })
}

pub fn tool_start(id: &str, tool: &str, input: Value) -> Value {
    event(json!({ "kind": "tool_start", "id": id, "tool": tool, "input": input, "agent": null }))
}

pub fn tool_end(id: &str, fields: Value) -> Value {
    let mut raw = json!({ "kind": "tool_end", "id": id, "isError": false, "text": "", "agent": null, "task": null, "worktree": null });
    if let (Some(raw), Some(fields)) = (raw.as_object_mut(), fields.as_object()) {
        for (key, value) in fields {
            raw.insert(key.clone(), value.clone());
        }
    }
    event(raw)
}

pub fn turn_start(turn: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn }))
}

pub fn turn_end(turn: &str, reason: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": reason, "detail": "" }))
}

pub fn text(turn: &str, block: &str, text: &str) -> Value {
    event(json!({ "kind": "text", "turn": turn, "block": block, "text": text }))
}

pub fn user(text: &str) -> Value {
    event(json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 }))
}

pub fn ready() -> Value {
    json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r.json", "cli": "2.1.325", "marketplace": null })
}

pub fn hello() -> Value {
    json!({ "type": "hello", "protocol": 2, "cli": "2.1.325", "model": null, "effort": null, "session": null, "plugin": "0.1.3", "tier": "user", "managed": null, "baseRef": null })
}

/// The viewer each kind's commands come from, unless a test names another.
pub fn viewer_of(kind: ViewerKind) -> ViewerRef {
    ViewerRef {
        id: format!("{kind:?}").to_lowercase(),
        name: (kind == ViewerKind::Phone).then(|| "Zoe's phone".to_owned()),
    }
}

pub fn image(id: &str) -> ChatImage {
    ChatImage {
        id: id.to_owned(),
        media_type: ImageType::Png,
        bytes: 3,
        thumbnail: None,
    }
}

pub struct Harness {
    pub conversation: Conversation,
    pub now: i64,
    pub line: u64,
    /// The events of the conversation's log, from its first.
    pub events: Vec<ChatEvent>,
    pub requests: Vec<Request>,
    pub replies: Vec<CommandOutcome>,
    /// Conversations `/clear` ended, with their logs.
    pub cleared: Vec<(Conversation, Vec<ChatEvent>)>,
    timers: Vec<(i64, TimerId)>,
}

impl Harness {
    pub fn with(config: Config) -> Self {
        let (conversation, effects) = Conversation::new(at(START_MS), config);
        let mut harness = Self {
            conversation,
            now: START_MS,
            line: 0,
            events: Vec::new(),
            requests: Vec::new(),
            replies: Vec::new(),
            cleared: Vec::new(),
            timers: Vec::new(),
        };
        harness.take(effects);
        harness
    }

    pub fn new() -> Self {
        Self::with(config())
    }

    /// Ready, `hello` and nothing heard since: an idle conversation.
    pub fn started() -> Self {
        let mut harness = Self::new();
        harness.line(ready());
        harness.line(hello());
        harness.requests.clear();
        harness
    }

    fn take(&mut self, effects: Effects) {
        self.events.extend(effects.events);
        for request in effects.requests {
            if let Request::StartTimer { timer, after_ms } = &request {
                self.timers.push((
                    self.now + i64::try_from(*after_ms).unwrap_or(i64::MAX),
                    *timer,
                ));
            }
            self.requests.push(request);
        }
        if let Some(reply) = effects.reply {
            self.replies.push(reply);
        }
        if let Some(successor) = effects.successor {
            let ended = std::mem::replace(&mut self.conversation, *successor);
            let events = std::mem::take(&mut self.events);
            self.cleared.push((ended, events));
            let opened = self.conversation.open(
                at(self.now),
                &cm_chat_proto::OpenChat {
                    chat: self.conversation.chat().clone(),
                    epoch: Some(self.conversation.log().epoch().to_owned()),
                    after: Some(0),
                },
            );
            if let cm_chat_proto::ChatOpened::Events { events, .. } = opened.0 {
                self.events = events;
            }
            self.events.extend(opened.1.events);
        }
    }

    pub fn input(&mut self, input: Input) -> usize {
        let before = self.events.len();
        let effects = self.conversation.handle(at(self.now), input);
        self.take(effects);
        self.events.len().saturating_sub(before)
    }

    /// The next line of the bridge's log.
    pub fn line(&mut self, raw: Value) {
        self.line += 1;
        let line = self.line;
        self.replay(line, &raw);
    }

    /// A line of the bridge's log under the number given.
    pub fn replay(&mut self, line: u64, raw: &Value) {
        let input = Input::bridge_line(line, &raw.to_string()).expect("a sound bridge line");
        self.input(input);
    }

    pub fn lines(&mut self, raws: Vec<Value>) {
        for raw in raws {
            self.line(raw);
        }
    }

    pub fn screen(&mut self, observation: Observation) {
        self.input(Input::Screen(observation));
    }

    pub fn fact(&mut self, fact: Fact) {
        self.input(Input::Fact(fact));
    }

    pub fn command_from(
        &mut self,
        kind: ViewerKind,
        key: &str,
        action: Value,
        images: Vec<ChatImage>,
    ) -> CommandOutcome {
        self.command_by(viewer_of(kind), kind, key, action, images)
    }

    pub fn command_by(
        &mut self,
        viewer: ViewerRef,
        kind: ViewerKind,
        key: &str,
        action: Value,
        images: Vec<ChatImage>,
    ) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let command: ChatCommand =
            parse_request(&json!({ "chat": chat, "key": key, "action": action }).to_string())
                .expect("a sound command");
        let mut capabilities = Capability::V1.to_vec();
        if kind == ViewerKind::Desktop {
            capabilities.extend_from_slice(Capability::DESKTOP);
        }
        self.input(Input::Command(ViewerCommand {
            viewer,
            kind,
            is_persons: true,
            capabilities,
            command,
            images,
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    /// A plugin's `send`, which the daemon passes on as a phone's.
    pub fn send_from_a_plugin(&mut self, key: &str, text: &str) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let action = json!({ "kind": "send", "text": text });
        let command: ChatCommand =
            parse_request(&json!({ "chat": chat, "key": key, "action": action }).to_string())
                .expect("a sound command");
        self.input(Input::Command(ViewerCommand {
            viewer: viewer_of(ViewerKind::Phone),
            kind: ViewerKind::Phone,
            is_persons: false,
            capabilities: vec![Capability::Queue],
            command,
            images: Vec::new(),
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    /// A `send` of the daemon's own for the next step.
    pub fn next_step(&mut self, key: &str, text: &str) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let action = json!({ "kind": "send", "text": text, "images": [], "when": "queue" });
        let command: ChatCommand =
            parse_request(&json!({ "chat": chat, "key": key, "action": action }).to_string())
                .expect("a sound command");
        self.input(Input::NextStep(ViewerCommand {
            viewer: viewer_of(ViewerKind::Desktop),
            kind: ViewerKind::Desktop,
            is_persons: false,
            capabilities: vec![Capability::Queue],
            command,
            images: Vec::new(),
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    /// A phone's command as the daemon passes it on once it checked it against `checked`.
    pub fn command_checked(
        &mut self,
        key: &str,
        action: Value,
        checked: Checked,
    ) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let command: ChatCommand =
            parse_request(&json!({ "chat": chat, "key": key, "action": action }).to_string())
                .expect("a sound command");
        self.input(Input::Command(ViewerCommand {
            viewer: viewer_of(ViewerKind::Phone),
            kind: ViewerKind::Phone,
            is_persons: true,
            capabilities: Capability::V1.to_vec(),
            command,
            images: Vec::new(),
            checked: Some(checked),
        }));
        self.replies.pop().expect("a reply")
    }

    /// A desktop window's `chat.desktopCommand`, with the desktop's capabilities.
    pub fn desktop_command(&mut self, key: &str, action: Value) -> CommandOutcome {
        let mut capabilities = Capability::V1.to_vec();
        capabilities.extend_from_slice(Capability::DESKTOP);
        self.desktop_command_with(capabilities, key, action)
    }

    pub fn desktop_command_with(
        &mut self,
        capabilities: Vec<Capability>,
        key: &str,
        action: Value,
    ) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let command: ChatDesktopCommand =
            parse_request(&json!({ "chat": chat, "key": key, "action": action }).to_string())
                .expect("a sound desktop command");
        self.input(Input::Desktop(ViewerDesktopCommand {
            viewer: viewer_of(ViewerKind::Desktop),
            capabilities,
            command,
        }));
        self.replies.pop().expect("a reply")
    }

    /// A command as a viewer could write it, unchecked: the conversation checks it itself.
    pub fn raw_command(&mut self, kind: ViewerKind, key: &str, action: Value) -> CommandOutcome {
        let chat = self.conversation.chat().clone();
        let command: ChatCommand =
            serde_json::from_value(json!({ "chat": chat, "key": key, "action": action }))
                .expect("a command of the right shape");
        self.input(Input::Command(ViewerCommand {
            viewer: viewer_of(kind),
            kind,
            is_persons: true,
            capabilities: Capability::V1.to_vec(),
            command,
            images: Vec::new(),
            checked: None,
        }));
        self.replies.pop().expect("a reply")
    }

    pub fn command(&mut self, key: &str, action: Value) -> CommandOutcome {
        self.command_from(ViewerKind::Desktop, key, action, Vec::new())
    }

    pub fn send(&mut self, key: &str, text: &str) -> CommandOutcome {
        self.command(key, json!({ "kind": "send", "text": text }))
    }

    /// Lets `ms` pass, timers going off in their order.
    pub fn advance(&mut self, ms: i64) {
        let until = self.now + ms;
        loop {
            self.timers.sort();
            let Some(&(due, timer)) = self.timers.first() else {
                break;
            };
            if due > until {
                break;
            }
            self.timers.remove(0);
            self.now = due.max(self.now);
            self.input(Input::Timer(timer));
        }
        self.now = until;
    }

    /// Lets streamed text be numbered.
    pub fn flush(&mut self) {
        self.advance(100);
    }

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

    pub fn kinds(&self) -> Vec<&'static str> {
        self.items()
            .iter()
            .map(|item| kind_of(&item.body))
            .collect()
    }

    /// Everything typed into the terminal, in order.
    pub fn typed(&self) -> Vec<String> {
        self.requests
            .iter()
            .filter_map(|request| match request {
                Request::Type(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The bridge commands of `kind` sent so far, as JSON.
    pub fn sent(&self, kind: &str) -> Vec<Value> {
        self.requests
            .iter()
            .filter_map(|request| match request {
                Request::Bridge(command) => {
                    let line = command.encode().expect("encodes");
                    serde_json::from_str::<Value>(&line).ok()
                }
                _ => None,
            })
            .filter(|command| command["type"] == kind)
            .collect()
    }
}

pub fn kind_of(body: &ItemBody) -> &'static str {
    match body {
        ItemBody::User { .. } => "user",
        ItemBody::Assistant { .. } => "assistant",
        ItemBody::Thinking { .. } => "thinking",
        ItemBody::Tool(_) => "tool",
        ItemBody::Card(_) => "card",
        ItemBody::Notice { .. } => "notice",
        ItemBody::TurnEnd { .. } => "turnEnd",
        ItemBody::Command { .. } => "command",
        ItemBody::Worktree { .. } => "worktree",
        ItemBody::TaskResult { .. } => "taskResult",
        ItemBody::Unknown => "unknown",
    }
}

/// An item as JSON, for `matches`.
pub fn json_of(item: &ChatItem) -> Value {
    serde_json::to_value(item).expect("serializes")
}

/// Jest's `toMatchObject`: every field `expected` names is in `actual`, recursively.
pub fn matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|found| matches(found, value))),
        (Value::Array(actual), Value::Array(expected)) => {
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(found, value)| matches(found, value))
        }
        (actual, expected) => actual == expected,
    }
}

#[track_caller]
pub fn assert_matches(item: &ChatItem, expected: Value) {
    let actual = json_of(item);
    assert!(
        matches(&actual, &expected),
        "{actual}\ndoes not match\n{expected}"
    );
}
