//! The conversation itself: what it holds and what each input does to it.

mod access;
mod cards;
mod commands;
mod desktop;
mod emit;
mod folder;
mod history;
mod in_passing;
mod lines;
mod link;
mod mcp;
mod memory;
mod mend;
mod orders;
mod plan;
mod restore;
mod retry;
mod rows;
mod send;
mod skills;
mod status;
mod steer;
mod stop;
mod streams;
mod subagents;
mod threads;
mod timers;
mod turns;
mod view;
mod warnings;

use std::collections::{BTreeMap, BTreeSet};

use cm_chat_proto::desktop::{DesktopModes, DesktopUsageLimit};
use cm_chat_proto::{
    ChatControls, ChatEndReason, ChatEvent, ChatRef, ChatStatus, QueuedMessage, Timestamp,
};
use serde_json::{Map, Value};

use super::controls::Controls;
use super::in_passing::Questions;
use super::running::Running;
use super::slash::Skills;
use super::subagents::Subagents;
use super::usage::Usage;
use super::{CodexConfig, CodexEffects, CodexInput, CodexRefusal, CodexRequest, CodexStart};
use crate::conversation::items::Items;
use crate::conversation::keys::Keys;
use crate::conversation::queue::Queue;
use crate::conversation::{Log, PersonMessages};

pub use cards::WORDS as CARD_WORDS;

use cards::Cards;
use desktop::Desktop;
use folder::Folder;
use history::Reading;
use lines::Ask;
use link::Link;
use plan::Plans;
use retry::Retrying;
use send::Outgoing;
use steer::Steered;
use stop::Stopping;
use streams::Stream;
use threads::Threads;
use timers::Timers;
use turns::Turn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No relay runs, or it has not said `ready`.
    Waiting,
    /// The server was asked to open the conversation, or to read on in its history.
    Opening,
    Open,
    Ended(ChatEndReason),
}

/// What the log last said of the derived values, which snapshots give as they are.
#[derive(Debug, Clone)]
struct Shown {
    status: ChatStatus,
    controls: ChatControls,
    queue: Vec<QueuedMessage>,
    /// In the desktop's state, which only counts its changes.
    modes: DesktopModes,
}

#[derive(Debug, Default)]
struct Outbox {
    events: Vec<ChatEvent>,
    requests: Vec<CodexRequest>,
    named: Option<ChatRef>,
}

#[derive(Debug)]
pub struct CodexConversation {
    chat: ChatRef,
    /// What viewers knew it by before the server named it.
    aliases: Vec<ChatRef>,
    title: String,
    folder: Folder,
    /// How the server is asked for it once a relay is ready: by its own id as soon as it has one.
    start: CodexStart,
    settings: Map<String, Value>,
    /// The server has it open already, and is asked for it without any of its settings.
    is_kept: bool,
    instructions: Option<String>,
    person: PersonMessages,
    now: Timestamp,
    phase: Phase,
    link: Link,
    reading: Option<Reading>,
    out: Outbox,
    log: Log,
    /// A run of streamed text not yet numbered: (when, item, text).
    unnumbered: Option<(Timestamp, String, String)>,
    shown: Shown,
    items: Items,
    streams: Vec<Stream>,
    /// The official id of the conversation itself; the other threads are its subagents.
    main: String,
    threads: Threads,
    turn: Turn,
    /// While the server asks the model again by itself.
    retrying: Option<Retrying>,
    /// What the server was asked, by the ids it answers to.
    asks: BTreeMap<String, Ask>,
    request_prefix: String,
    next_ask: u64,
    next_id: u64,
    cards: Cards,
    plans: Plans,
    /// What the model asked in passing.
    questions: Questions,
    queue: Queue,
    /// The message on its way to the server.
    going: Option<Outgoing>,
    /// Messages the turn that runs took and has not read yet, oldest first.
    steered: Vec<Steered>,
    /// Where images are in Linux, by their ids.
    stored: BTreeMap<String, String>,
    stopping: Option<Stopping>,
    is_closing: bool,
    /// The used-up limit the queue is kept for.
    limit: Option<DesktopUsageLimit>,
    /// What the server had been given as the conversation ended, by its keys.
    handed: BTreeSet<String>,
    /// The turn of its own that ran last, unless it is known to be over: of this engine, or of
    /// the one before it.
    last_turn: Option<String>,
    controls: Controls,
    /// What a message can name with a slash beside the app's own commands.
    skills: Skills,
    /// What the server warned of and the conversation says, the newest last.
    warned: Vec<String>,
    usage: Usage,
    running: Running,
    subagents: Subagents,
    desktop: Desktop,
    keys: Keys,
    desktop_keys: Keys,
    timers: Timers,
    has_announced_worktree: bool,
    refusal: Option<CodexRefusal>,
    older: Option<String>,
}

impl CodexConversation {
    /// A conversation whose relay is about to start; its first events say how it stands.
    pub fn new(now: Timestamp, config: CodexConfig) -> (Self, CodexEffects) {
        let main = match &config.start {
            CodexStart::Resume { thread } | CodexStart::Unheard { thread } => thread.clone(),
            CodexStart::New | CodexStart::Fork { .. } => String::new(),
        };
        let link = Link {
            has_run: !matches!(config.start, CodexStart::New | CodexStart::Unheard { .. }),
            ..Link::default()
        };
        let mut conversation = Self {
            chat: config.chat,
            aliases: Vec::new(),
            title: config.title,
            folder: Folder::new(config.cwd),
            start: config.start,
            settings: config.settings,
            is_kept: false,
            instructions: config.instructions,
            person: config.person,
            now,
            phase: Phase::Waiting,
            link,
            reading: None,
            out: Outbox::default(),
            log: Log::new(config.epoch),
            unnumbered: None,
            shown: Shown {
                status: status::initial(),
                controls: ChatControls::default(),
                queue: Vec::new(),
                modes: DesktopModes::default(),
            },
            items: Items::default(),
            streams: Vec::new(),
            main,
            threads: Threads::default(),
            turn: Turn::default(),
            retrying: None,
            asks: BTreeMap::new(),
            request_prefix: request_prefix(&config.request_prefix),
            next_ask: 1,
            next_id: 1,
            cards: Cards::default(),
            plans: Plans::default(),
            questions: Questions::default(),
            queue: Queue::default(),
            going: None,
            steered: Vec::new(),
            stored: BTreeMap::new(),
            stopping: None,
            is_closing: false,
            limit: None,
            handed: BTreeSet::new(),
            last_turn: None,
            controls: Controls::new(
                config.mode,
                config.model,
                config.effort,
                config.tier,
                config.models,
            ),
            skills: Skills::default(),
            warned: Vec::new(),
            usage: Usage::default(),
            running: Running::default(),
            subagents: Subagents::default(),
            desktop: Desktop::default(),
            keys: Keys::default(),
            desktop_keys: Keys::default(),
            timers: Timers::default(),
            has_announced_worktree: false,
            refusal: None,
            older: None,
        };
        conversation.announce();
        let effects = conversation.take_effects();
        (conversation, effects)
    }

    pub fn handle(&mut self, now: Timestamp, input: CodexInput) -> CodexEffects {
        self.now = now;
        let reply = match input {
            CodexInput::Line { line, value } => {
                self.on_line(line, value);
                None
            }
            CodexInput::Command(command) => Some(self.on_command(command, false)),
            CodexInput::NextStep(command) => Some(self.on_command(command, true)),
            CodexInput::Desktop(command) => Some(self.on_desktop_command(command)),
            CodexInput::SwitchWhenIdle(wanted) => Some(self.want_switch(wanted)),
            CodexInput::Models(models) => {
                // An ended log says nothing more.
                if !self.is_ended() {
                    self.controls.offer(models);
                }
                None
            }
            CodexInput::Timer(timer) => {
                self.on_timer(timer);
                None
            }
            CodexInput::Fact(fact) => {
                self.on_fact(fact);
                None
            }
            CodexInput::OwnCard(own) => {
                self.on_own_card(own);
                None
            }
        };
        self.pump();
        self.ask_about_plan();
        self.subagents.fit();
        self.refresh();
        let mut effects = self.take_effects();
        effects.reply = reply;
        effects
    }

    fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }
}

/// The prefix kept to what a request id may hold.
fn request_prefix(given: &str) -> String {
    given
        .chars()
        .filter(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        .take(12)
        .collect()
}
