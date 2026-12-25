//! What a conversation is fed. Every input comes with the clock's value at the time it happened;
//! the screen's observations are plain data, read by whatever watches the terminal.

use cm_chat_proto::desktop::{ChatDesktopCommand, DesktopWorktreeBase};
use cm_chat_proto::{
    Capability, CardAsk, ChatCommand, ChatImage, ChatRef, ModelChoice, PermissionModeId,
    TerminalPrompt, ViewerKind, ViewerRef, WorktreeChange,
};

use super::effects::TimerId;
use super::own_card::OwnCard;
use super::wanted::WantedSwitch;
use crate::wire::{BridgeMessage, LineRejected, parse_line};

#[derive(Debug, Clone)]
pub enum Input {
    /// One line of the bridge's log: its number there, from 1, and what it says. A line whose
    /// number was seen already is a replay and changes nothing.
    Bridge {
        line: u64,
        message: BridgeMessage,
    },
    Command(ViewerCommand),
    /// A `send` of the daemon's own that goes into the CLI's box also while a turn runs: the CLI
    /// queues what is entered then and reads it at its next step. Anything else in it is an
    /// ordinary command.
    NextStep(ViewerCommand),
    /// What of a `chat.desktopCommand` the engine carries out itself: Ultracode, fast mode, the
    /// output style, stopping a task and closing a menu. The other actions are the service's own.
    Desktop(ViewerDesktopCommand),
    /// `claude` starts again on the same conversation, as it runs: another sign-in is under it
    /// (`docs/engines.md`). Refused while a turn runs.
    Restart,
    /// The conversation this one was opened from asks for another model, effort or both: they come
    /// into force before the next turn, and never cut short the one that runs.
    SwitchWhenIdle(WantedSwitch),
    /// What the account's Claude Code offers now, whole: the first list is `Config::models`.
    Models(Vec<ModelChoice>),
    Screen(Observation),
    /// A timer this conversation asked for went off.
    Timer(TimerId),
    Fact(Fact),
    /// The daemon asks the person something itself, or says how that card stands now.
    OwnCard(OwnCard),
}

impl Input {
    /// A line of the bridge's log as it was written.
    pub fn bridge_line(line: u64, text: &str) -> Result<Input, LineRejected> {
        Ok(Input::Bridge {
            line,
            message: parse_line(text)?,
        })
    }
}

/// A viewer's `chat.command`, with what the daemon knows of the viewer.
#[derive(Debug, Clone)]
pub struct ViewerCommand {
    /// Who sends it, as the other viewers are told: a desktop window's place, or a phone.
    pub viewer: ViewerRef,
    pub kind: ViewerKind,
    /// The person's own, not a plugin's or the daemon's.
    pub is_persons: bool,
    /// What the daemon's `chat.hello` answer gave this viewer.
    pub capabilities: Vec<Capability>,
    pub command: ChatCommand,
    /// The images a `send` names, in its order, as the account's image store resolved them.
    pub images: Vec<ChatImage>,
    /// Where the conversation stood when something outside the engine checked the command (a
    /// phone's, by its switches): carried out only while it still stands so.
    pub checked: Option<Checked>,
}

/// Where a conversation stood when a command to it was checked: its mode and the mode it was
/// switching to, as its controls said, and for an answer the card as it asked then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub mode: Option<PermissionModeId>,
    pub switching_to: Option<PermissionModeId>,
    pub card: Option<CardAsk>,
}

/// A desktop window's `chat.desktopCommand`.
#[derive(Debug, Clone)]
pub struct ViewerDesktopCommand {
    pub viewer: ViewerRef,
    /// What the daemon's `chat.hello` answer gave this viewer.
    pub capabilities: Vec<Capability>,
    pub command: ChatDesktopCommand,
}

/// What the terminal's screen shows, as read from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
    /// The permission mode the footer under the prompt box shows; none while a menu hides it.
    Mode(Option<PermissionModeId>),
    /// The dialog the terminal ends with, or none.
    Dialog(Option<TerminalDialog>),
    /// How many `[Image #N]` markers the end of the terminal shows.
    ImageMarkers(u32),
    /// Fast mode as the CLI's own words last drew it.
    Fast(bool),
    /// The CLI drew why it turned fast mode down ("Fast mode requires …"), in its words.
    FastRefused(String),
    Ultracode(UltracodeOutcome),
    /// The menu of the CLI's own the terminal ends with, or none.
    Menu(Option<TerminalPrompt>),
    /// What the CLI asks in its terminal before it begins, whether to trust the folder, or none;
    /// without a title where it stays there at something that could not be read.
    Trust(Option<TerminalPrompt>),
}

/// A dialog of the CLI's, from the line under the rule above it to its footer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalDialog {
    /// Its first line.
    pub title: String,
    /// The numbered options, in order.
    pub options: Vec<DialogOption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogOption {
    pub number: u8,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UltracodeOutcome {
    On,
    Off,
    /// The CLI's sentence saying why not.
    Refused(String),
}

/// What happened to the conversation's processes, and what the daemon learned for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// The bridge's session is open; its `ready` should follow.
    BridgeOpened,
    /// The bridge's process ended.
    BridgeExited,
    /// The conversation's `claude` ended.
    ProgramExited { is_failure: bool },
    /// The `claude` that is started again waits for its account's conversations to be in place
    /// before it runs, or no longer does.
    AwaitsRecords { is_waiting: bool },
    /// The account is stopping, and everything in it with it.
    AccountStopping,
    /// The conversation's title, as the daemon names it.
    Title(String),
    /// The linked worktree the session's directory is in; none in the folder's own checkout.
    Worktree(Option<SessionWorktree>),
    /// The session started in a worktree: the row that says so goes first, once.
    StartedInWorktree {
        change: WorktreeChange,
        name: String,
        branch: Option<String>,
        /// What the start asked a new worktree to start from; the session's own settings
        /// (`hello`'s `baseRef`) win over it. Only a `created` one says.
        base: Option<DesktopWorktreeBase>,
        /// The repository's default branch, as `repo_info` said.
        default_branch: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionWorktree {
    /// A Linux path.
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
}

/// How a conversation begins: its identity and how its `claude` was started.
#[derive(Debug, Clone)]
pub struct Config {
    pub chat: ChatRef,
    /// The random name the daemon gives this log; a new one tells viewers to start over.
    pub epoch: String,
    pub cwd: String,
    pub title: String,
    /// The mode `claude` was started in; none when it was left to choose, as its settings or
    /// the session it takes up say: not known then until its footer shows it.
    pub mode: Option<PermissionModeId>,
    /// The model `--model` named, in its spelling; none for the CLI's own default.
    pub model: Option<String>,
    /// The effort `--effort` started it at.
    pub effort: Option<String>,
    /// It takes up a saved session, whose past is the daemon's to load.
    pub is_resumed: bool,
    /// `--fork-session`: the CLI gives the conversation its own session id, which its plugin's
    /// `hello` (or its first turn) names. Until then `chat` stands in for it: a name the daemon
    /// made, never the session it came from. Being named is no change of session: no `Cleared`.
    pub is_fork: bool,
    /// Starts every id this conversation gives a bridge request, so that a replayed answer is
    /// never taken for a new one: up to 12 of `[0-9a-z]`.
    pub request_prefix: String,
    pub person: PersonMessages,
    /// What the account's Claude Code offers, as the daemon last read it; empty when unknown.
    pub models: Vec<ModelChoice>,
}

/// What becomes of a message a person sends while a turn runs (`reach`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PersonMessages {
    /// It waits in the queue until the turn ends.
    #[default]
    AfterTurn,
    /// It is entered at once, for the CLI's next step.
    NextStep,
    /// Entered at once; unread, what runs goes to the background for it, then the turn is
    /// stopped.
    AtOnce,
}
