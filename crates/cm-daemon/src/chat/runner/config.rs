//! How a runner's conversation begins: whether `claude` starts a new conversation or takes one
//! up, what it was asked to start with, and what a restart left waiting.

use std::time::Duration;

use cm_chat::conversation::{SessionWorktree, SwitchReport, WithdrawnKey};
use cm_model::Provider;
use cm_proto::TtySize;
use cm_proto::chat::desktop::DesktopUsageLimit;
use cm_proto::chat::{ChatImage, ClaudeEngine, PermissionModeId};
use serde::{Deserialize, Serialize};

use crate::chat::recovery::{Breakage, RecoveryPolicy};
use crate::mcp::codex::ConversationToken;

/// How `claude` starts, by Claude Code's session id in lower case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum LaunchStart {
    /// A new conversation under an id the daemon made (`--session-id`); the bridge is asked
    /// whether the CLI wrote it already (`claim`), and then it is taken up instead.
    New { session: String },
    /// Writes on in a saved conversation (`--resume`).
    Resume { session: String },
    /// A new conversation from a saved one's past (`--resume --fork-session`). Its own id is
    /// known once its plugin says `hello`; until then it answers to `session`'s.
    Fork { session: String },
}

impl LaunchStart {
    pub(crate) fn session(&self) -> &str {
        match self {
            Self::New { session } | Self::Resume { session } | Self::Fork { session } => session,
        }
    }

    /// The id a new conversation was to start under, for `init`'s `claim`.
    pub(crate) fn claim(&self) -> Option<&str> {
        match self {
            Self::New { session } => Some(session),
            _ => None,
        }
    }

    pub(crate) fn is_resumed(&self) -> bool {
        !matches!(self, Self::New { .. })
    }

    /// The saved conversation a fork is made from.
    pub(crate) fn origin(&self) -> Option<&str> {
        match self {
            Self::Fork { session } => Some(session),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum WorktreeBase {
    #[default]
    Fresh,
    Head,
}

/// `WorktreeLaunch` of `worktreeModel.ts`: a worktree `claude --worktree` starts in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorktreeLaunch {
    /// None lets the CLI pick one.
    pub(crate) name: Option<String>,
    pub(crate) base: WorktreeBase,
    /// Pass `worktree.baseRef`: the person chose a base other than the session's own.
    pub(crate) sets_base: bool,
    /// The name was a listed worktree's.
    pub(crate) is_existing: bool,
}

/// What the person chose to start `claude` with; none of it leaves the CLI's own choice.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchChoice {
    /// Whom the conversation is with, for good: whose starter starts it
    /// (`crate::chat::by_provider`). Left out for Claude, so that one kept before reads as Claude's.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    pub(crate) provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mode: Option<PermissionModeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effort: Option<String>,
    /// The speed chosen for it, the standard one too (`STANDARD_TIER`); only a conversation with
    /// Codex has any to choose from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worktree: Option<WorktreeLaunch>,
    /// Whose sign-in it works with; `None` follows the account's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) engine: Option<ClaudeEngine>,
    /// What the conversation last ran with, which it goes on with while it chose none: it never
    /// moves to another sign-in by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_engine: Option<ClaudeEngine>,
    /// A plugin opened it: its `claude` only reads, whatever else this asks for, for as long as
    /// it runs and whoever takes it over (`crate::chat::plugin_tier`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) plugin: Option<crate::chat::plugin_tier::PluginLaunch>,
}

/// An image of a waiting message, kept in the host's `images/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedImage {
    pub(crate) image: ChatImage,
    /// The host's own id for the file.
    pub(crate) stored: String,
}

/// A message that waits to be sent, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedMessage {
    pub(crate) key: String,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) images: Vec<SavedImage>,
    /// It goes only once the person sends it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) is_held: bool,
    /// Codex's server was given it, and has not said yet that the model read it: it may have it
    /// still, as it goes on when only its relay ends. Never so with Claude.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) is_handed: bool,
}

/// A conversation started again after something ended under it (stage2.md, 執行者當掉後的重建).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rebuild {
    pub(crate) cause: Breakage,
    /// How long its bridge waits before it opens.
    pub(crate) delay: Duration,
    /// A fork its plugin has not named, or that said nothing yet, goes on under the name its
    /// viewers know until its plugin names it.
    pub(crate) stand_in: Option<String>,
    /// A turn ran as it broke, of which nothing goes on.
    pub(crate) was_answering: bool,
    /// It broke too often: nothing is opened, and the conversation ends at once.
    pub(crate) is_given_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunnerConfig {
    pub(crate) start: LaunchStart,
    pub(crate) launch: LaunchChoice,
    /// The Linux path of the worktree `launch` opens, when `claude` made and named that itself.
    pub(crate) made_worktree: Option<String>,
    pub(crate) title: String,
    /// The terminal's size to start `claude` at; else the host's last, else 120×40.
    pub(crate) size: Option<TtySize>,
    /// The session of the conversation that started this one.
    pub(crate) parent: Option<String>,
    /// Claude opened it itself: it counts toward the account's task limit while it runs.
    pub(crate) is_sub_session: bool,
    /// A conversation with another agent started it, maybe in a folder Claude Code was never in:
    /// the person is told where Claude Code asks whether to trust that (`runner::start_prompt`).
    pub(crate) tells_trust: bool,
    /// Messages to send once `claude` can take them, oldest first: a restart's queue.
    pub(crate) queue: Vec<SavedMessage>,
    /// The used-up limit they are kept for: then they go once the person sends them.
    pub(crate) limit: Option<DesktopUsageLimit>,
    /// The turn Codex ran as the conversation broke or ended, by its server's id.
    pub(crate) running_turn: Option<String>,
    /// The id Codex's server gave a new conversation before any turn of it was heard: one may
    /// have begun there all the same.
    pub(crate) named: Option<String>,
    /// What the MCP programs of a conversation with Codex show, to say whose they are; none
    /// before one was opened.
    pub(crate) mcp_token: Option<ConversationToken>,
    /// Another model or effort its opener asked for, which a restart came before.
    pub(crate) switch: Option<SwitchReport>,
    /// Messages taken back before the restart, by their keys.
    pub(crate) withdrawn: Vec<WithdrawnKey>,
    pub(crate) is_unseen: bool,
    /// The last turn of the conversation it takes up did not finish.
    pub(crate) is_turn_unfinished: bool,
    /// The person has the conversation back that Codex has in its archive, before it opens.
    pub(crate) brings_back: bool,
    /// The sessions the host ran before this one, oldest first.
    pub(crate) chain: Vec<String>,
    /// How what ends under the conversation is rebuilt.
    pub(crate) recovery: RecoveryPolicy,
    pub(crate) rebuild: Option<Rebuild>,
    /// A conversation the daemon runs itself, a goal's 駕駛員 (`crate::crew::lead`) or a task's
    /// member (`crate::crew::engine`): what its `claude` gets besides the account's own. Kept in memory
    /// only, never in `conversation.json`.
    pub(crate) owned: Option<OwnedLaunch>,
}

/// The server a conversation the daemon runs gets in its session's MCP configuration, by its id
/// with its token: open to this run's own session alone.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum OwnServer {
    /// A 駕駛員's `builtin:crew/lead/<goal>/<token>`.
    Lead(String),
    /// A member's `builtin:task/<task>/<token>`.
    Member(String),
}

impl OwnServer {
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Lead(id) | Self::Member(id) => id,
        }
    }
}

impl std::fmt::Debug for OwnServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Lead(_) => "Lead(…)",
            Self::Member(_) => "Member(…)",
        })
    }
}

/// What the `claude` of a conversation the daemon runs itself starts with: its server and its
/// instructions (`docs/crew.md`〈執行〉).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OwnedLaunch {
    pub(crate) server: OwnServer,
    /// What `--append-system-prompt` adds.
    pub(crate) instructions: String,
    /// Variables of its session, such as a git identity; empty for a 駕駛員.
    pub(crate) env: Vec<(String, String)>,
    /// What becomes of a message a person sends while a turn runs.
    pub(crate) person: cm_chat::conversation::PersonMessages,
    /// Its `claude` is stuck when its plugin has not said `hello` this long after its terminal
    /// opened (`runner::lead_start`).
    pub(crate) ready_within: std::time::Duration,
    /// The mode its Claude Code takes when launched with full access while the account's
    /// organization disables that (`permissions.disableBypassPermissionsMode`): `defaultMode`
    /// of the launch's own settings. `None` leaves Claude Code's own fallback.
    pub(crate) fallback_mode: Option<PermissionModeId>,
}

impl std::fmt::Debug for OwnedLaunch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OwnedLaunch")
            .field("instructions_bytes", &self.instructions.len())
            .field("ready_within", &self.ready_within)
            .field("fallback_mode", &self.fallback_mode)
            .finish_non_exhaustive()
    }
}

impl RunnerConfig {
    pub(crate) fn new(start: LaunchStart, launch: LaunchChoice) -> Self {
        Self {
            start,
            launch,
            made_worktree: None,
            title: String::new(),
            size: None,
            parent: None,
            is_sub_session: false,
            tells_trust: false,
            queue: Vec::new(),
            limit: None,
            running_turn: None,
            named: None,
            mcp_token: None,
            switch: None,
            withdrawn: Vec::new(),
            is_unseen: false,
            is_turn_unfinished: false,
            brings_back: false,
            chain: Vec::new(),
            recovery: RecoveryPolicy::default(),
            rebuild: None,
            owned: None,
        }
    }

    /// Whether the conversation begins under a stand-in's id, its own known only once its
    /// program names it: a fork's, and a new one's with Codex, which names every conversation
    /// itself.
    pub(crate) fn has_stand_in(&self) -> bool {
        match self.start {
            LaunchStart::Fork { .. } => true,
            LaunchStart::New { .. } => {
                self.launch.provider == Provider::Codex && self.named.is_none()
            }
            LaunchStart::Resume { .. } => false,
        }
    }

    /// `claude` made `worktree` and named it itself: started again as new, the conversation opens
    /// that one. The base stays, or the CLI may reset a worktree without work to its own.
    pub(crate) fn opens_again(&mut self, worktree: SessionWorktree) {
        if matches!(self.start, LaunchStart::New { .. })
            && let Some(launch) = &mut self.launch.worktree
        {
            launch.name = Some(worktree.name);
            launch.is_existing = true;
            self.made_worktree = Some(worktree.path);
        }
    }

    /// The worktree `claude` made was removed: it makes another, as first chosen.
    pub(crate) fn forget_made_worktree(&mut self) {
        self.made_worktree = None;
        if let Some(launch) = &mut self.launch.worktree {
            launch.name = None;
            launch.is_existing = false;
        }
    }
}
