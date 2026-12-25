//! What runs a member's conversation (`docs/crew.md`〈執行〉): one interface over an account's
//! conversation in the chat engine and the programs of agents on this computer. An engine keeps
//! a run across turns, whether its program lives on between them or starts anew for each, and
//! says why the run ended; what to do about it is the crew's to decide.

mod account;
mod codex;
mod ends;
mod frame;
mod host;
mod program;
mod quota;
mod select;
mod steps;
#[cfg(test)]
#[cfg(unix)]
mod testing;

pub(in crate::crew) use self::account::{
    Failure, READY, codex as account_codex, program as program_name, ready_wait,
};
pub(in crate::crew) use self::ends::{
    LINUX_BUSY_DETAIL, NOT_READY_DETAIL, OPEN_FILES_DETAIL, ORG_SETTINGS_DETAIL, cause_of,
    is_limit, is_org_settings, is_slow_start, passes,
};
pub(in crate::crew) use self::frame::without_pictures;
pub(crate) use self::select::{Engines, Unfit};

use std::path::PathBuf;

use cm_proto::chat::{AttentionReason, ChatRef, TerminalPrompt};
use cm_proto::{
    CrewActivityKind, CrewProblem, CrewQuestionKind, CrewQuestionTo, CrewSpeaker, TeamImage,
    TeamJobItem, TeamMemberRef, TeamQuotaReading,
};
use futures::future::BoxFuture;
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};

/// The one answer to a menu of Claude Code's own that holds a member's terminal: Esc, which
/// picks nothing.
pub(crate) const CLOSE_MENU: &str = "close the menu";

/// One run to start, or to take up again.
#[derive(Debug, Clone)]
pub(crate) struct RunSpec {
    pub(crate) task: String,
    pub(crate) goal: String,
    pub(crate) project: String,
    pub(crate) title: String,
    pub(crate) worker: TeamMemberRef,
    /// Where it works, a path on this computer: the task's worktree, or the goal's.
    pub(crate) worktree: PathBuf,
    /// `None`: the worker's own default.
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) tier: Option<String>,
    /// An account's: whose sign-in it works with; `None` follows the account's setting.
    pub(crate) engine: Option<cm_proto::ClaudeEngine>,
    /// Who it is, its worktree, how to ask and report; every start and resume gets it.
    pub(crate) instructions: String,
    pub(crate) start: Start,
    /// Messages whose words are in the first prompt: [`Output::Delivered`] once the worker has it.
    pub(crate) carried: Vec<String>,
    /// Its `task` MCP server, for workers that take one.
    pub(crate) tools: ToolsGrant,
    /// Variables its program gets besides its own: a git identity, where git has none.
    pub(crate) env: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub(crate) enum Start {
    /// A new conversation that begins with `prompt`.
    Fresh { prompt: String },
    /// The same conversation goes on, with `message` when there is one (else it is told to
    /// continue). A worker that keeps no conversation never said a session: its next run is a
    /// fresh one, whose prompt holds what came before.
    Resume {
        session: String,
        message: Option<Message>,
    },
}

/// One run's `task` server: `builtin:task/<task>/<token>`.
#[derive(Clone)]
pub(crate) struct ToolsGrant {
    pub(crate) token: String,
}

impl std::fmt::Debug for ToolsGrant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ToolsGrant(…)")
    }
}

/// Words on their way into a conversation; the engine frames who speaks.
#[derive(Debug, Clone)]
pub(crate) struct Message {
    /// 1–64 letters, digits, `-` or `_`.
    pub(crate) id: String,
    pub(crate) from: CrewSpeaker,
    pub(crate) text: String,
    pub(crate) images: Vec<Picture>,
}

/// A picture in a message, already decoded and drawn again.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub(crate) view: TeamImage,
    pub(crate) media_type: String,
    pub(crate) data: std::sync::Arc<[u8]>,
}

/// What the crew asks of a run under way.
#[derive(Debug)]
pub(crate) enum Input {
    /// Read at the next step, or at the end of the turn when the worker cannot
    /// ([`Engine::is_live`]); `interrupt` ends the turn under way first. Between turns it
    /// starts the next one.
    Message { message: Message, interrupt: bool },
    /// End the turn once no tool runs, at the latest by `deadline`, and end the run as
    /// [`End::Paused`]; the conversation can be resumed.
    PauseSoon { deadline: tokio::time::Instant },
    /// End now as [`End::Stopped`]; the conversation can be resumed.
    Stop,
    /// Close the menu of Claude Code's own that holds its terminal with Esc; anything else that
    /// holds it stays for the person. A run without a terminal drops the reply.
    CloseMenu(oneshot::Sender<MenuClosing>),
}

/// What became of a menu a run was asked to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuClosing {
    /// Esc went in: the menu closes, and the message it turned away goes in again.
    Closed,
    /// What holds the terminal is no menu: only the person answers it there.
    AnswerThere,
    /// Nothing holds the terminal any more.
    Gone,
    Failed,
}

/// What holds a member's conversation in its terminal, and since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TerminalHold {
    pub(crate) since: Timestamp,
    pub(crate) reason: AttentionReason,
    /// A menu's title and options, once read off the screen.
    pub(crate) prompt: Option<TerminalPrompt>,
}

/// What a run says while it goes on.
#[derive(Debug)]
pub(crate) enum Output {
    /// Its program is up: the conversation it goes on with (a new one is said by
    /// [`Output::Session`]), and for an account's where to watch it.
    Started {
        session: Option<String>,
        chat: Option<ChatRef>,
        host: Option<String>,
        model: Option<String>,
    },
    /// Its conversation has another id from now on (`/clear`, a fork), or has one now: a new one
    /// has taken what it begins with, and can be resumed.
    Session(String),
    /// The model and reasoning effort it works with now, as its program said; what is unsaid
    /// stays as it was said last.
    Settings {
        model: Option<String>,
        effort: Option<String>,
    },
    /// For the transcript of an agent on this computer; an account's is the chat engine's.
    Items(Vec<TeamJobItem>),
    /// An account's conversation's subagents as its task panel has them now.
    Agents(Vec<cm_proto::CrewAgent>),
    Activity {
        kind: CrewActivityKind,
        text: Option<String>,
    },
    /// The worker read this message.
    Delivered { id: String },
    /// It will not be read: why, in plain words. A message neither delivered nor undelivered when
    /// the run ends was not read either; it can go with the next start.
    Undelivered { id: String, reason: String },
    /// Someone watches the conversation, or stopped.
    Watched(bool),
    /// A message came into the conversation that the crew did not send: the person typed it.
    PersonSpoke { text: String },
    /// It asks in its program's own way rather than with its `task` tools (Codex's request for
    /// input, Claude Code's question dialog): the next message is the answer, or only the person
    /// can give it there (an approval, a prompt in its terminal).
    Asked {
        text: String,
        options: Vec<String>,
        to: CrewQuestionTo,
        /// It holds the turn until it is answered; activity follows once it is.
        is_open: bool,
    },
    /// Claude Code asks for the person in a way of its own (a permission, a plan, its
    /// terminal) and holds the turn until they answer there; said again, the same wait shows
    /// something else now. `options` are what 駕駛員 may answer it with.
    Needs {
        kind: CrewQuestionKind,
        text: String,
        options: Vec<String>,
    },
    /// Claude Code's terminal holds the conversation, said again as what it shows changes, or
    /// frees it (`None`): messages wait meanwhile.
    Held(Option<TerminalHold>),
    /// The turn ended by itself, with its last words; the run waits for the next message, or
    /// goes on with those it has not read.
    TurnEnded { text: Option<String> },
    /// Usage windows it reported.
    Quota(Vec<TeamQuotaReading>),
    /// Something still comes from it, said now and then.
    Heard,
    /// It put nothing out for this long: said once for each silence. Nothing ends for it.
    Silent { minutes: u32 },
    /// Whether its sandbox lets it write less than it should (`.git` read-only).
    Restricted(bool),
    /// Whether its program runs its commands in a sandbox, as it said: a program that says
    /// nothing of one may have one all the same.
    Sandboxed(bool),
}

/// Why a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    /// Asked to ([`Input::Stop`]).
    Stopped,
    /// Asked to ([`Input::PauseSoon`]).
    Paused,
    /// A usage limit, until it resets when it said.
    Limit {
        until: Option<Timestamp>,
        detail: String,
    },
    /// The worker as a whole cannot go on.
    Unavailable {
        problem: CrewProblem,
        detail: String,
    },
    /// The provider refuses this conversation's request (flagged content, say).
    Refused { detail: String },
    /// Every chat host the crew may have is in use: it starts once one frees.
    ChatsFull,
    /// Overload, network, a passing error of the service: worth another try.
    Transient { detail: String },
    /// It never got going: the worktree, Linux, program, or what it begins with.
    CannotStart { detail: String },
    /// The conversation to go on with is not there any more: only a new one can go on.
    ConversationGone { detail: String },
    /// The conversation to go on with is too large to take up again: a new one goes on at once.
    Anew { detail: String },
    /// Its program ended.
    Exited { detail: String },
}

impl End {
    /// The end of a run that began as `start`: only one that was to be resumed can be gone.
    fn of_run(self, start: &Start) -> Self {
        match (self, start) {
            (Self::ConversationGone { detail }, Start::Fresh { .. }) => Self::Exited { detail },
            (end, _) => end,
        }
    }
}

/// Runs members' conversations; one for each kind of worker.
pub(crate) trait Engine: Send + Sync {
    /// The worker reads messages while it works.
    fn is_live(&self, worker: &TeamMemberRef) -> bool;

    /// Runs until asked to stop or something ends it. `output` closes when it returns.
    fn run<'a>(
        &'a self,
        spec: RunSpec,
        input: mpsc::Receiver<Input>,
        output: mpsc::Sender<Output>,
    ) -> BoxFuture<'a, End>;

    /// Reads the workers on this computer anew: as the daemon starts and once they changed.
    fn refresh(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    /// Whether `worker` could run with that sign-in now, as far as can be told without a run.
    fn check<'a>(
        &'a self,
        _sign_in: &'a super::workers::SignIn,
    ) -> BoxFuture<'a, Result<(), Unfit>> {
        Box::pin(async { Ok(()) })
    }

    /// How many more conversations of accounts could start now.
    fn chat_room(&self) -> usize {
        usize::MAX
    }
}
