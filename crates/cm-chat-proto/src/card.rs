use std::collections::BTreeMap;
use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits;
use crate::provider::Provider;
use crate::status::PermissionModeId;
use crate::version::Capability;

/// Something Claude waits on the person for. The card's id is its item's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub ask: CardAsk,
    pub state: CardState,
    /// What the computer itself says on a card of Codex's, line by line, so that the viewer says
    /// it in the person's language; `ask` holds the same lines in Chinese. Claude's cards have
    /// none. Sent only to a phone given [`Capability::Codex`]; the desktop reads them beside the
    /// card.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_unknown"
    )]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub words: Vec<CardWords>,
}

/// One line of a card (`docs/daemon-chat/remote.md`, Codex). The lines without a `place` are,
/// in their order, the whole of the permission's description.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardWords {
    /// What the line says, with `params`. Absent for words of the agent's or a tool's own. A
    /// viewer shows `text` for a code it does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Value>,
    /// The line as it stands in `ask`.
    #[serde(default)]
    pub text: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_unknown"
    )]
    pub place: Option<CardPlace>,
}

/// Where on the card a line stands that is not of its description.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardPlace {
    /// It is the whole subject, and the first line of the detail.
    Subject,
    /// It stands once in the detail, word for word.
    Detail,
    #[serde(other)]
    Unknown,
}

impl Card {
    /// Whether the agent stands still until the person answers: not for what it asks in passing.
    pub fn is_waited_for(&self) -> bool {
        self.state == CardState::Pending && !self.ask.is_in_passing()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardAsk {
    /// May a tool run? `subject` is what it acts on, in one line.
    Permission {
        tool: String,
        subject: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        description: Option<String>,
        /// Ways to remember the answer, as the CLI suggested them.
        #[serde(default)]
        options: Vec<PermissionOption>,
        /// Everything the call was given, as text: what is approved, beyond its first line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        detail: Option<String>,
        /// The whole detail's length when `detail` holds only its start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        detail_total: Option<u32>,
    },
    Question {
        questions: Vec<Question>,
        /// Asked in passing: the agent works on and waits for no answer. An answer goes to it as
        /// the person's next message, and any other message of theirs ends the card.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_in_passing: bool,
    },
    PlanReview {
        plan: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        plan_total: Option<u32>,
        /// The modes the work may go on in once the plan is approved.
        #[serde(default)]
        then: Vec<PermissionModeId>,
    },
    /// Claude wants to start a conversation of its own, a sub-session of this one. What came of
    /// the card is the daemon's to say once it is answered: the `session` it started as, or why
    /// it could not start. A viewer without `subSessions` gets none of the fields past `prompt`,
    /// and a phone without `codex` neither `provider` nor `resetsAt`.
    SubSession {
        title: String,
        prompt: String,
        /// The folder Claude named for it, as Linux names it; none for where this conversation
        /// works now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        folder: Option<String>,
        /// It starts in a new git worktree of that folder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_worktree: bool,
        /// The session it started in, once started.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        session: Option<String>,
        /// Why it did not start though asked, or though Start was pressed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        refusal: Option<SubSessionRefusal>,
        /// With `refusal` `chatLimit`: how many of the person's conversations may run at once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        limit: Option<u32>,
        /// Whose agent it is with where that is not this conversation's own, Claude's name
        /// written too; none for one with the same as this conversation. The refusals that are
        /// about an agent are about this one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        /// With `refusal` `nearLimit`: when the agent has room again, where that is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        resets_at: Option<Timestamp>,
    },
    #[serde(other)]
    Unknown,
}

impl CardAsk {
    /// Whether the agent works on without an answer to it.
    pub fn is_in_passing(&self) -> bool {
        matches!(
            self,
            CardAsk::Question {
                is_in_passing: true,
                ..
            }
        )
    }

    /// Whether a viewer other than the desktop may answer it: within the card limits of
    /// `protocol.md` (大小限制), nothing the person approves is cut short, and nothing secret is
    /// asked, which a viewer that does not know so would show as it is typed.
    pub fn is_answerable_away(&self) -> bool {
        self.is_answerable_by(&[])
    }

    /// The same for one given `granted`: with [`Capability::Codex`] it hides a secret as it is
    /// typed and keeps it nowhere, and shows however many options there are, so it may answer that
    /// too. Codex asks questions with none, to be answered in the person's own words.
    pub fn is_answerable_by(&self, granted: &[Capability]) -> bool {
        let knows_codex = granted.contains(&Capability::Codex);
        let is_shown = |question: &Question| {
            let count = limits::MIN_QUESTION_OPTIONS..=limits::MAX_QUESTION_OPTIONS;
            knows_codex || (!question.is_secret && count.contains(&question.options.len()))
        };
        match self {
            CardAsk::Permission {
                options,
                detail_total,
                ..
            } => options.len() <= limits::MAX_PERMISSION_OPTIONS && detail_total.is_none(),
            CardAsk::Question { questions, .. } => {
                (1..=limits::MAX_QUESTIONS).contains(&questions.len())
                    && questions.iter().all(|question| {
                        is_shown(question)
                            && question.options.iter().all(|option| {
                                option.label.chars().count() <= limits::MAX_LINE_CHARS
                            })
                    })
            }
            CardAsk::PlanReview { plan_total, .. } => plan_total.is_none(),
            // Its title is a line; what it would do is the card's whole question.
            CardAsk::SubSession { .. } => true,
            CardAsk::Unknown => false,
        }
    }
}

/// One way to remember a permission answer; `index` is the CLI's suggestion it applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub index: u8,
    pub kind: OptionKind,
    pub scope: OptionScope,
    /// `Bash(npm test)` or `Bash` for a whole tool; a mode; paths.
    #[serde(default)]
    pub subjects: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OptionKind {
    Rule,
    Mode,
    Directory,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OptionScope {
    Session,
    Local,
    Project,
    User,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub is_multi: bool,
    /// The answer is a secret, such as a password: hidden as it is typed, and kept nowhere. The
    /// card's own [`CardState::Answered`] has nothing in its place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardState {
    Pending,
    /// The first answer, from whichever viewer gave it; later ones get `alreadyAnswered`.
    Answered {
        answer: CardAnswer,
        by: ViewerKind,
        at: Timestamp,
        /// Which viewer of its kind: a viewer tells its own answer from another window's or
        /// another phone's by comparing `id` with its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        viewer: Option<ViewerRef>,
        /// How the answer read on its card, in words, when that is all the daemon knows of it:
        /// an answer it learned from the bridge's log rather than took itself, whose `answer`
        /// then holds only the decision. Show it in place of what `answer` lacks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        label: Option<String>,
    },
    /// Allowed here, and the hooks beneath the plugin decided otherwise.
    Settled {
        answer: CardAnswer,
        outcome: Overruled,
        #[serde(default)]
        reason: String,
    },
    /// Handed to the CLI's own dialog in the terminal.
    InTerminal {
        /// Nobody answered it while the plugin's hook could wait, so it moved there by itself:
        /// an answer sent after that is refused (`busy`, `expired`). Older viewers leave it out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_expired: bool,
    },
    /// Nobody will answer it now: the turn ended or was stopped.
    Cancelled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ViewerKind {
    Desktop,
    Phone,
    #[serde(other)]
    Unknown,
}

/// One viewer among a conversation's, as the others are told of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ViewerRef {
    /// The daemon's id for it: a desktop window's place, or a paired phone's id. Opaque; compare
    /// it, never show it.
    pub id: String,
    /// A phone's name as it was paired, at most [`limits::MAX_VIEWER_NAME_CHARS`], for
    /// "allowed on Zoe's iPhone". Desktop windows have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Overruled {
    Denied,
    /// The CLI asks again, in the terminal.
    Ask,
    #[serde(other)]
    Unknown,
}

/// The person's answer to a card. A viewer never sends `Unknown`: [`crate::parse_request`]
/// refuses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardAnswer {
    Permission {
        decision: PermissionDecision,
        /// The [`PermissionOption::index`] to apply as well; only with `allow`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        option: Option<u8>,
        /// Why not, for the model to read; only with `deny`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        note: Option<String>,
    },
    /// One answer per question, in their order; or none, `isSkipped`, when the person declines
    /// to answer at all (Claude hears that they did). Skipping needs `skipQuestions`.
    Question {
        #[serde(default)]
        answers: Vec<QuestionAnswer>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_skipped: bool,
    },
    Plan {
        decision: PlanDecision,
    },
    /// Start the sub-session, or skip it.
    SubSession {
        is_started: bool,
    },
    /// Hand it to the CLI's dialog in the terminal (desktop).
    Terminal,
    #[serde(other)]
    Unknown,
}

/// Why a sub-session did not start. A word each, never with fields: a side that does not know
/// one reads it as `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubSessionRefusal {
    /// The request was out of bounds.
    Invalid,
    /// Its folder is not shared with the account.
    Folder,
    /// The conversation has as many sub-sessions open as it may.
    Limit,
    /// The account has as many sub-sessions open as it may.
    Account,
    /// The account runs as much of Claude's own work at once as the person set.
    Busy,
    /// Too many were asked for in the account lately.
    Rate,
    /// Nested too deep.
    Depth,
    /// A worktree was asked for where there is no git repository with a commit.
    Repo,
    /// The conversation is no longer open.
    Closed,
    /// As many of the person's conversations run at once as may, ended ones not counted; the
    /// card's `limit` says how many. Closing the tab of a running one makes room.
    ChatLimit,
    /// The account does not have the agent it was to be with.
    ProviderMissing,
    /// That agent is not installed in the account yet.
    NotInstalled,
    /// Nobody is signed in to that agent in the account.
    SignedOut,
    /// That agent's program does not start in the account.
    ServerFailed,
    /// That agent cannot work in a new worktree yet.
    NoWorktree,
    /// That agent's limits are nearly used up; the card's `resetsAt` says until when.
    NearLimit,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermissionDecision {
    Allow,
    AllowSession,
    Deny,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    /// The options picked, by their labels.
    #[serde(default)]
    pub labels: Vec<String>,
    /// The person's own words instead of, or with, the options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub other: Option<String>,
}

/// How long the person's own words are, not what they say: this may end in a log, and they may be
/// a secret ([`Question::is_secret`]).
impl fmt::Debug for QuestionAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.other.as_ref().map(|other| other.chars().count());
        f.debug_struct("QuestionAnswer")
            .field("labels", &self.labels)
            .field("other_chars", &length)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanDecision {
    /// Go ahead, in `then`.
    Approve { then: PermissionModeId },
    /// Not yet: `note` says what to change.
    KeepPlanning {
        #[serde(default)]
        note: String,
    },
    #[serde(other)]
    Unknown,
}
