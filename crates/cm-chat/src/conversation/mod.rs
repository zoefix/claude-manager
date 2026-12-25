//! One conversation, as the daemon runs it: a deterministic, synchronous state machine without
//! I/O. It is fed the bridge's lines, the viewers' commands, what the terminal's screen shows,
//! timers and the processes' lifecycle, and answers with [`Effects`]: the numbered events of its
//! [`Log`] and requests for the world, as data (`protocol.md`, 事件與快照 and 指令).

mod access;
mod background;
mod bridge;
mod cards;
mod checked;
mod clear;
mod commands;
mod controls;
mod delivery;
mod desktop;
mod desktop_command;
mod desktop_view;
mod effects;
mod emit;
mod events;
pub(crate) mod fit;
mod history;
mod input;
mod interest;
pub(crate) mod items;
pub(crate) mod keys;
pub(crate) mod limit;
mod log;
mod mcp_reconnect;
pub(crate) mod memory;
mod menu;
mod modes;
pub(crate) mod own_card;
mod plan;
mod print;
pub(crate) mod queue;
mod reach;
mod relaunch;
mod restore;
mod screen;
mod send_state;
pub(crate) mod status;
mod switch;
mod task_stop;
pub(crate) mod tasks;
pub(crate) mod text;
mod timers;
pub(crate) mod tools;
pub(crate) mod turn;
pub(crate) mod typing;
mod ultracode;
mod unrecorded;
pub(crate) mod view;
mod wanted;

use cm_chat_proto::Timestamp;
use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::{
    ChatControls, ChatEndReason, ChatItem, ChatRef, ChatStatus, ItemBody, QueuedMessage,
    TerminalPrompt,
};

pub use desktop::{Announcements, Desktop, OrgStatus, SessionModes, UltracodeReply};
pub use desktop_command::{DesktopOutcome, DesktopSwitch, SwitchResult};
pub use effects::{CommandOutcome, CommandRefused, Effects, Request, TimerId};
pub use events::PERSON_ORIGINS;
pub use history::HistoryBoundary;
pub use input::{
    Checked, Config, DialogOption, Fact, Input, Observation, PersonMessages, SessionWorktree,
    TerminalDialog, UltracodeOutcome, ViewerCommand, ViewerDesktopCommand,
};
pub use interest::{Interest, ScreenFact};
pub use log::{Log, Page};
pub use own_card::{OWN_CARD, OwnCard};
pub use print::TextPrint;
pub use restore::{WaitingMessage, WithdrawnKey};
pub use send_state::SendState;
pub use tasks::{Step, Task, TaskKind, TaskState};
pub use text::BlockKind;
pub use view::{ItemText, LetGo, text_page};
pub use wanted::{SwitchPart, SwitchReport, SwitchStanding, WantedSwitch};

use controls::Controls;
use delivery::Delivery;
use desktop_command::DesktopSwitches;
use items::Items;
use keys::Keys;
use plan::PlanFollow;
use queue::Queue;
use reach::Reach;
use relaunch::Relaunching;
use tasks::Tasks;
use text::OpenBlock;
use timers::Timers;
use turn::Turn;
use wanted::Wanted;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The bridge has not said `ready`.
    Starting,
    /// `claude` is starting; its plugin has not said `hello`.
    Waiting,
    Active,
    Ended(ChatEndReason),
    /// `/clear`: the same `claude` went on as another conversation.
    Cleared,
}

/// What the CLI waits for in its terminal, as the plugin said, or as a card that expired left it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Attention {
    reason: crate::wire::AttentionReason,
    message: String,
    /// A card nobody answered in time moved there (`ChatNeed::Terminal`'s `isExpired`).
    is_expired: bool,
}

/// What the log last said of the derived values, which snapshots give as they are.
#[derive(Debug, Clone)]
struct Shown {
    status: ChatStatus,
    controls: ChatControls,
    queue: Vec<QueuedMessage>,
}

#[derive(Debug, Default)]
struct Outbox {
    events: Vec<cm_chat_proto::ChatEvent>,
    requests: Vec<Request>,
}

#[derive(Debug)]
pub struct Conversation {
    chat: ChatRef,
    /// A conversation `/clear` or a fork started knows its session id only once `hello` or a
    /// turn reports it.
    is_named: bool,
    /// The plugin said `hello`.
    has_hello: bool,
    /// `/clear` ran here: what is said next belongs to the conversation that goes on.
    is_cleared: bool,
    /// What a successor answers to until it is named: its predecessor's.
    alias: Option<ChatRef>,
    request_prefix: String,
    launched_mode: cm_chat_proto::PermissionModeId,
    launched_model: Option<String>,
    launched_effort: Option<String>,
    /// Claude Code's record holds a past older than anything memory has.
    has_past: bool,
    now: Timestamp,
    out: Outbox,
    log: Log,
    /// A run of streamed text not yet numbered: (when, item, text).
    unnumbered: Option<(Timestamp, String, String)>,
    shown: Shown,
    items: Items,
    open_block: Option<OpenBlock>,
    tasks: Tasks,
    queue: Queue,
    /// The used-up limit the queue is kept for.
    limit: Option<DesktopUsageLimit>,
    person: PersonMessages,
    reach: Reach,
    delivery: Delivery,
    controls: Controls,
    /// The switch the conversation this one was opened from asked for last.
    wanted: Wanted,
    turn: Turn,
    phase: Phase,
    attention: Option<Attention>,
    /// A dialog the chat would not answer waits in the terminal.
    is_dialog_waiting: bool,
    /// The CLI asks in the terminal whether to trust the folder, or stays there at something that
    /// could not be read; its plugin runs only then.
    trust: Option<TerminalPrompt>,
    menu: Option<menu::Menu>,
    /// The queue's entry a menu closed with Esc turned away, which goes again in a moment.
    menu_resend: Option<String>,
    plan_follow: Option<PlanFollow>,
    desktop: Desktop,
    /// Changes whenever what [`Conversation::chat_desktop`] gives may have.
    desktop_revision: u64,
    switches: DesktopSwitches,
    relaunch: Option<Relaunching>,
    keys: Keys,
    desktop_keys: Keys,
    timers: Timers,
    last_line: u64,
    next_id: u64,
    next_request: u64,
    successors: u64,
    title: String,
    cwd: String,
    worktree: Option<SessionWorktree>,
    has_announced_worktree: bool,
    successor: Option<Box<Conversation>>,
}

impl Conversation {
    /// A conversation whose bridge is about to start; its first events say how it stands.
    pub fn new(now: Timestamp, config: Config) -> (Self, Effects) {
        let mut chat = config.chat;
        chat.session = chat.session.to_ascii_lowercase();
        let mut conversation = Self {
            chat,
            is_named: !config.is_fork,
            has_hello: false,
            is_cleared: false,
            alias: None,
            request_prefix: request_prefix(&config.request_prefix),
            launched_mode: config
                .mode
                .unwrap_or(cm_chat_proto::PermissionModeId::Default),
            launched_model: config.model,
            launched_effort: config.effort,
            has_past: config.is_resumed,
            now,
            out: Outbox::default(),
            log: Log::new(config.epoch),
            unnumbered: None,
            shown: Shown {
                status: status::initial(),
                controls: ChatControls::default(),
                queue: Vec::new(),
            },
            items: Items::default(),
            open_block: None,
            tasks: Tasks::default(),
            queue: Queue::default(),
            limit: None,
            person: config.person,
            reach: Reach::default(),
            delivery: Delivery::default(),
            controls: Controls::new(config.mode, config.models),
            wanted: Wanted::default(),
            turn: Turn::default(),
            phase: Phase::Starting,
            attention: None,
            is_dialog_waiting: false,
            trust: None,
            menu: None,
            menu_resend: None,
            plan_follow: None,
            desktop: Desktop::default(),
            desktop_revision: 0,
            switches: DesktopSwitches::default(),
            relaunch: None,
            keys: Keys::default(),
            desktop_keys: Keys::default(),
            timers: Timers::default(),
            last_line: 0,
            next_id: 1,
            next_request: 1,
            successors: 0,
            title: config.title,
            cwd: config.cwd,
            worktree: None,
            has_announced_worktree: false,
            successor: None,
        };
        conversation.announce();
        let effects = conversation.take_effects();
        (conversation, effects)
    }

    pub fn handle(&mut self, now: Timestamp, input: Input) -> Effects {
        self.now = now;
        if self.successor.is_some() {
            return self.forward(input);
        }
        if self.is_session_change(&input) {
            self.begin_successor();
            return self.forward(input);
        }
        let was_held = self.is_switch_first();
        let reply = match input {
            Input::Bridge { line, message } => {
                self.on_bridge(line, message);
                None
            }
            Input::Command(command) => Some(self.on_command(command, false)),
            Input::NextStep(command) => Some(self.on_command(command, true)),
            Input::Desktop(command) => Some(self.on_desktop_command(command)),
            Input::Restart => Some(self.restart()),
            Input::SwitchWhenIdle(wanted) => Some(self.want_switch(wanted)),
            Input::Models(models) => {
                // An ended log says nothing more.
                if !self.is_ended() {
                    self.controls.offered = models;
                }
                None
            }
            Input::Screen(observation) => {
                self.on_screen(observation);
                None
            }
            Input::Timer(timer) => {
                self.on_timer(timer);
                None
            }
            Input::Fact(fact) => {
                self.on_fact(fact);
                None
            }
            Input::OwnCard(own) => {
                self.on_own_card(own);
                None
            }
        };
        self.go_on_switching();
        // Whatever held the next step may be over, also where no line of the bridge says so; what
        // waited for a switch goes once that is over.
        if self.takes_next_step() || (was_held && !self.is_switch_first()) {
            self.pump();
        }
        self.climb();
        self.settle_cut_short();
        self.refresh();
        let mut effects = self.take_effects();
        effects.reply = reply;
        effects
    }
}

fn new_item(id: String, body: ItemBody) -> ChatItem {
    ChatItem {
        id,
        order: 0,
        at: Timestamp::UNIX_EPOCH,
        fallback: None,
        body,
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
