#![allow(dead_code, unused_imports)]
//! A Codex conversation driven as the daemon drives it: the relay's lines, a clock, timers that go
//! off when time is advanced, and a viewer that applies every event the way a viewer of the
//! contract does. [`Player`] drives it by what the official server was recorded to say.

mod answers;
mod commands;
mod cuts;
mod history;
mod next;
mod orders;
mod otherwise;
mod ours;
mod own_turn;
mod parts;
mod picture;
mod player;
mod press;
mod record;
mod sample;
mod shake;
mod start;
mod turn;
#[path = "../support/viewer.rs"]
mod viewer;
mod watch;

pub use history::{assert_history_is_what_was_seen, why_it_fails};
pub use otherwise::otherwise;
pub use parts::{Part, parts_of};
pub use picture::picture_of;
pub use player::Player;
pub use record::{Records, Told, told_in};
pub use sample::{Line, Sample, folder, names};
pub use shake::Slip;
pub use start::{chat_ref, config, config_of, opened, page};
pub use viewer::Viewer;

use cm_chat::codex::{
    CodexConfig, CodexConversation, CodexEffects, CodexFact, CodexInput, CodexRequest, CodexStart,
};
use cm_chat::conversation::{CommandOutcome, TimerId};
use cm_chat_proto::{
    ChatEvent, ChatImage, ChatItem, ChatOpened, ChatRef, ConversationState, ImageType, ItemBody,
    OpenChat, Timestamp,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use watch::Watch;

pub const START_MS: i64 = 1_800_000_000_000;
/// The conversation of the tests that play no recording.
pub const THREAD: &str = "01a00000-0000-7000-8000-00000000000a";

pub fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("a time in range")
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
    pub conversation: CodexConversation,
    config: CodexConfig,
    pub now: i64,
    /// The number of the relay's last line.
    pub line: u64,
    pub events: Vec<ChatEvent>,
    /// The names the conversation was given.
    pub named: Vec<ChatRef>,
    /// Images the engine wants stored, and nobody has yet.
    pub images: Vec<ChatImage>,
    pub is_closed: bool,
    viewer: Viewer,
    watch: Watch,
    sent: Vec<Value>,
    /// How many of `sent` were taken.
    taken: usize,
    replies: Vec<CommandOutcome>,
    timers: Vec<(i64, TimerId)>,
    keys: u32,
}

impl Harness {
    pub fn new(config: CodexConfig) -> Self {
        Self::starting_at(START_MS, config)
    }

    pub fn starting_at(now: i64, config: CodexConfig) -> Self {
        let watch = Watch::new(&config.request_prefix);
        let (conversation, effects) = CodexConversation::new(at(now), config.clone());
        let viewer = Viewer::from_snapshot(&conversation.snapshot());
        let mut harness = Self {
            conversation,
            config,
            now,
            line: 0,
            events: Vec::new(),
            named: Vec::new(),
            images: Vec::new(),
            is_closed: false,
            viewer,
            watch,
            sent: Vec::new(),
            taken: 0,
            replies: Vec::new(),
            timers: Vec::new(),
            keys: 0,
        };
        harness.take(effects);
        harness
    }

    /// A new conversation, open and idle.
    pub fn started() -> Self {
        let mut harness = Self::new(config(CodexStart::New));
        harness.connect();
        harness.open_with(&opened(THREAD, None));
        harness
    }

    /// One taken up, with `turns` of its history, the oldest first.
    pub fn resumed(turns: &[Value]) -> Self {
        let thread = THREAD.to_owned();
        let mut harness = Self::new(config(CodexStart::Resume { thread }));
        harness.connect();
        harness.open_with(&opened(THREAD, Some(turns)));
        harness
    }

    /// One forked off another, with `turns` of its history, the oldest first.
    pub fn forked(turns: &[Value]) -> Self {
        let mut harness = Self::new(config(CodexStart::Fork {
            thread: "01a00000-0000-7000-8000-000000000001".to_owned(),
            before_turn: None,
        }));
        harness.connect();
        harness.open_with(&opened(THREAD, None));
        if let Some(asked) = harness.last("thread/turns/list") {
            harness.answer(&asked["id"], page(turns));
            harness.answer_lists();
        }
        harness
    }

    /// A relay that has found the server.
    pub fn connect(&mut self) {
        self.fact(CodexFact::RelayOpened);
        self.feed(json!({ "type": "ready", "version": "0.180.0", "home": "/home/lab/.codex" }));
    }

    fn open_with(&mut self, answer: &Value) {
        let opening = self.sent.iter().rev().find(|line| {
            let method = line["method"].as_str().unwrap_or_default();
            ["thread/start", "thread/resume", "thread/fork"].contains(&method)
        });
        let id = opening.expect("an opening")["id"].clone();
        self.answer(&id, answer.clone());
        self.answer_lists();
    }

    /// Nothing else of the conversation runs: whatever it asks for next is empty.
    fn answer_lists(&mut self) {
        const LISTS: [&str; 3] = [
            "skills/list",
            "thread/list",
            "thread/backgroundTerminals/list",
        ];
        for line in self.take_sent() {
            let method = line["method"].as_str().unwrap_or_default();
            if LISTS.contains(&method) {
                self.answer(&line["id"], json!({ "data": [], "nextCursor": null }));
            }
        }
        self.taken = self.sent.len();
    }

    fn take(&mut self, effects: CodexEffects) {
        for event in &effects.events {
            self.watch.event(event);
            self.viewer.apply(event);
        }
        self.events.extend(effects.events);
        self.named.extend(effects.named);
        self.replies.extend(effects.reply);
        for request in effects.requests {
            match request {
                CodexRequest::Send(line) => {
                    self.watch.sent(&line);
                    self.sent.push(line);
                }
                CodexRequest::StoreImage { image } => self.images.push(image),
                CodexRequest::StartTimer { id, after } => {
                    let after = i64::try_from(after.as_millis()).expect("a time in range");
                    self.timers.push((self.now + after, id));
                }
                CodexRequest::Close => self.is_closed = true,
            }
        }
    }

    pub fn input(&mut self, input: CodexInput) {
        let effects = self.conversation.handle(at(self.now), input);
        self.take(effects);
    }

    pub fn fact(&mut self, fact: CodexFact) {
        if matches!(fact, CodexFact::RelayOpened) {
            self.line = 0;
            self.watch.reconnected();
        }
        self.input(CodexInput::Fact(fact));
    }

    /// The relay's next line.
    pub fn feed(&mut self, value: Value) {
        self.line += 1;
        self.replay(self.line, value);
    }

    /// A line of the relay's under the number given.
    pub fn replay(&mut self, line: u64, mut value: Value) {
        cuts::take_up(&mut value);
        self.watch.heard(&value);
        self.input(CodexInput::Line { line, value });
    }

    pub fn note(&mut self, method: &str, params: Value) {
        self.feed(json!({ "method": method, "params": params }));
    }

    pub fn answer(&mut self, id: &Value, result: Value) {
        self.feed(json!({ "id": id, "result": result }));
    }

    pub fn refuse(&mut self, id: &Value, error: Value) {
        self.feed(json!({ "id": id, "error": error }));
    }

    /// What the engine sent so far, answers and all.
    pub fn sent(&self) -> &[Value] {
        &self.sent
    }

    /// What it sent since the last time this was asked.
    pub fn take_sent(&mut self) -> Vec<Value> {
        let new = self.sent[self.taken..].to_vec();
        self.taken = self.sent.len();
        new
    }

    /// Its last request of `method`.
    pub fn last(&self, method: &str) -> Option<Value> {
        let mut sent = self.sent.iter().rev();
        sent.find(|line| line["method"] == method).cloned()
    }

    /// When the next timer goes off.
    pub fn next_timer(&self) -> Option<i64> {
        self.timers.iter().map(|(due, _)| *due).min()
    }

    /// Lets `ms` pass, timers going off in their order.
    pub fn advance(&mut self, ms: i64) {
        self.advance_to(self.now + ms);
    }

    /// Goes on to a time; one that has passed changes nothing.
    pub fn advance_to(&mut self, until: i64) {
        loop {
            self.timers.sort();
            let Some(&(due, timer)) = self.timers.first().filter(|(due, _)| *due <= until) else {
                break;
            };
            self.timers.remove(0);
            self.now = due.max(self.now);
            self.input(CodexInput::Timer(timer));
        }
        self.now = until.max(self.now);
    }

    pub fn items(&self) -> Vec<ChatItem> {
        self.viewer.ordered().into_iter().cloned().collect()
    }

    pub fn viewer(&self) -> &Viewer {
        &self.viewer
    }

    pub fn state(&self) -> ConversationState {
        self.viewer.status.as_ref().expect("a status").state
    }

    /// The cards the server waits on somebody for.
    pub fn waiting_cards(&self) -> Vec<ChatItem> {
        let is_waiting = |item: &ChatItem| match &item.body {
            ItemBody::Card(card) => card.is_waited_for(),
            _ => false,
        };
        self.items().into_iter().filter(is_waiting).collect()
    }

    /// The whole screen in words, one line for each thing in it.
    pub fn picture(&mut self) -> String {
        self.check();
        picture_of(&self.viewer, &self.conversation)
    }

    /// The screen put together from the events is the one a viewer that opens now is given.
    pub fn check(&mut self) {
        let request = OpenChat {
            chat: self.conversation.chat().clone(),
            epoch: None,
            after: None,
        };
        let (opened, effects) = self.conversation.open(at(self.now), &request);
        self.take(effects);
        let snapshot = match opened {
            ChatOpened::Snapshot(snapshot) => snapshot,
            other => panic!("no snapshot, but {other:?}"),
        };
        let given = Viewer::from_snapshot(&snapshot).seen();
        let mut seen = self.viewer.seen();
        // A snapshot has no end in it, and only the newest of a long conversation.
        seen.end = None;
        if snapshot.earlier.is_some() || given.items.len() < seen.items.len() {
            let is_given = |item: &ChatItem| given.items.iter().any(|other| other.id == item.id);
            seen.items.retain(is_given);
        }
        assert_eq!(seen, given);
    }
}
