//! `deskNotice.*`: the app's own notice window, a small stack of cards above every program
//! (`docs/daemon-chat/remote.md`〈桌面的通知小窗〉). The daemon decides what is worth a card, by
//! the rules the phones' notifications follow, and when it is taken back. The window draws the
//! cards and answers them with the methods the app's own pages use (`chat.command`, `crew.*`):
//! there is no other way to answer.
//!
//! What Claude, members and plugins wrote is plain text here, without control characters or
//! characters that turn the writing direction, and no longer than the limits below. Show it as
//! text, never as markup or links. Who a card is about is in `source`, which only the daemon
//! fills: nothing written in a card says it.

use std::collections::BTreeMap;

use cm_chat_proto::{ChatRef, PermissionModeId, SubSessionRefusal};
use cm_model::{Color, InstanceId, Provider};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::crew::CrewProblem;
use crate::crew_asks::CrewDueStage;
use crate::crew_overview::CrewInboxKind;
use crate::crew_tasks::CrewAdvice;
use crate::disk_move::{DiskMoveFailure, DiskMoveOutcome};
use crate::teams::TeamRoleAvatar;

/// Most notices of one list; `more` counts those left out.
pub const MAX_DESK_NOTICES: usize = 60;
/// Most of `left`.
pub const MAX_DESK_NOTICES_LEFT: usize = 60;
/// Most ids of one `deskNotice.dismiss`.
pub const MAX_DESK_NOTICE_IDS: usize = 200;
/// Longest id of a notice, in bytes.
pub const MAX_DESK_NOTICE_ID_BYTES: usize = 300;
/// Longest text of a card, in characters; `isCut` says when it is only the start.
pub const MAX_DESK_NOTICE_CHARS: usize = 2000;
/// Most lines of the end of a reply.
pub const MAX_DESK_NOTICE_REPLY_LINES: usize = 3;
/// Longest `who` and `what` of a card on one line, in characters.
pub const MAX_DESK_NOTICE_WHO_CHARS: usize = 24;
pub const MAX_DESK_NOTICE_WHAT_CHARS: usize = 60;
/// How long a card stays that asks nothing of the person.
pub const DESK_NOTICE_STAYS_SECS: u32 = 8;
/// Most conversations of one `deskNotice.setSight`.
pub const MAX_DESK_SIGHT_CHATS: usize = 16;

/// `deskNotice.list` and the event `deskNotice.changed`: everything the window is to show now,
/// always whole. Nothing while the notices are switched off or quiet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNotices {
    /// The run of the daemon this list is of: with another one, every list before is void.
    pub epoch: String,
    /// Of two lists of one epoch the higher is the newer, whichever came first.
    pub revision: u32,
    /// What needs the person first, then the rest; the oldest first in each.
    pub notices: Vec<DeskNotice>,
    /// How many more there are than the list holds.
    #[serde(default)]
    pub more: u32,
    /// Those that left within the last minute, for a card with words half written in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<DeskNoticeLeft>>"))]
    pub left: Vec<DeskNoticeLeft>,
    /// Nobody is signed in to Claude Manager: no card stays, not even one with words half
    /// written in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_signed_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeLeft {
    pub id: String,
    pub why: DeskNoticeEnd,
    /// `answered`, of a `subSession`: why it did not start, though the person may have said yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub refusal: Option<SubSessionRefusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeskNoticeEnd {
    /// It was answered: here, in the app or on a phone.
    Answered,
    /// It was looked at elsewhere, or is in sight in the app now.
    Seen,
    /// Nothing waits there any more: the turn ended, it moved to the terminal, it was taken back.
    Over,
    /// It was dismissed, or its kind was switched off.
    PutAway,
}

/// One card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNotice {
    /// The same for as long as it stands. Another question of the same conversation is another
    /// notice. Opaque.
    pub id: String,
    pub group: DeskNoticeGroup,
    /// Since when it waits, or when it happened.
    pub at: Timestamp,
    #[serde(default)]
    pub source: DeskNoticeSource,
    pub brief: DeskNoticeBrief,
    pub body: DeskNoticeBody,
    /// What an answer given on the card goes to. Absent: it is not answered there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub answer: Option<DeskNoticeAnswer>,
    /// 允許 (or 批准, 同意) may stand on the card. Never offer it without this, nor unless all of
    /// `body` shows.
    #[serde(default)]
    pub can_allow: bool,
    /// Why its main button opens it in the app instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub open_for: Option<DeskNoticeOpenFor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reminder: Option<DeskNoticeReminder>,
    /// How long its card stays once it is on screen, not counting while the pointer or the
    /// keyboard is in it. The window counts, then dismisses it. Absent: until it is handled or
    /// put away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub stays_secs: Option<u32>,
    /// Where 打開 leads.
    pub opens: DeskNoticePlace,
}

/// The five switches of 設定 › 通知.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeskNoticeGroup {
    NeedsYou,
    Finished,
    Failed,
    /// Usage limits, and this computer's own troubles.
    Computer,
    Plugin,
}

/// The card on one line, worded in the app's language and cut to fit; `at` says when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeBrief {
    /// The account's, member's or plugin's name, or the app's.
    pub who: String,
    pub what: String,
}

/// Who and what a card is about, as names to show; the ids to act on are in `answer` and
/// `opens`. None of them: the app itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub account: Option<DeskNoticeAccount>,
    /// The member who asks or cannot work; 駕駛員 for what a goal itself asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<DeskNoticeMember>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<DeskNoticePlugin>,
    /// The conversation's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat: Option<String>,
    /// The project's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub project: Option<String>,
    /// The goal's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// The task's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeAccount {
    pub id: InstanceId,
    pub name: String,
    pub color: Color,
    /// The version of its picture (`instance.avatar`); without one its initial on its color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeMember {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_lead: bool,
    /// Its card, while the project has one: a picture is `crew.memberImage`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub card: Option<DeskNoticeMemberCard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeMemberCard {
    pub project: String,
    pub member: String,
    pub avatar: TeamRoleAvatar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticePlugin {
    /// Its id in the store.
    pub id: String,
    pub slug: String,
    /// As its manifest names it.
    pub name: String,
}

/// What a card says, as data; the window words what is not given as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeskNoticeBody {
    /// `needsYou`: questions to answer one by one, a conversation's or 協作's alike. The
    /// person's own words may always take the options' place.
    Question {
        questions: Vec<DeskNoticeQuestion>,
        /// Where the daemon itself asks: each line of the card by a code. An answer still goes by
        /// the words in `questions`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "ts", ts(as = "Option<Vec<DeskNoticeWords>>", optional))]
        words: Vec<DeskNoticeWords>,
    },
    /// `needsYou`: may this run?
    Approval {
        /// Claude Code's name for the tool; absent for a member's command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        tool: Option<String>,
        /// The command, or everything the tool was given.
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_cut: bool,
        /// What whoever asks says it is for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        why: Option<String>,
        /// What 駕駛員 advises on a command it passed on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        advice: Option<CrewAdvice>,
    },
    /// `needsYou`: Claude's plan waits for a yes, or for what to change.
    Plan {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_cut: bool,
        /// The mode 批准 goes on in: of those the plan offers, the one that asks the most.
        then: PermissionModeId,
    },
    /// `needsYou`: Claude wants to start a conversation of its own. A yes is only the start of
    /// it: that it started, or why not (`DeskNoticeLeft::refusal`), is told as the notice leaves.
    SubSession {
        title: String,
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_cut: bool,
        /// It starts in a new git worktree.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_worktree: bool,
        /// Whose agent it is to be with, where that is not the conversation's own: Claude's name
        /// written too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
    },
    /// `needsYou`: Claude Code waits in its terminal for what only the person answers there.
    Terminal {
        /// The first line of its menu, once read off the screen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        menu: Option<String>,
    },
    /// `needsYou`: a report's line for the person: 知道了, or words back.
    Report { text: String },
    /// `needsYou`: a goal's branch waits for the person's yes before it lands.
    Merge {
        /// The branch it lands in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        into: Option<String>,
    },
    /// `needsYou`: a task's work waits for the person's yes, and then this command runs.
    HandIn {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_cut: bool,
    },
    /// `needsYou`: something of 協作 that is decided on its own page. `what` `hand_in` is a task
    /// the project's merge queue has: with `text` the queue merged it and that is why it cannot
    /// be taken in here, without it only a person can say how it went.
    Waits {
        what: CrewInboxKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `finished`: a conversation's turn ended and nobody saw it. `text`: its last lines.
    ChatFinished {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `finished`: 駕駛員 answered the person and nobody saw it.
    LeadReplied {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `finished`: nothing of the goal is open any more, and its 駕駛員 rests.
    GoalFinished {
        /// How many tasks it had.
        tasks: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `finished`: the account's Linux disk is at its new place.
    DiskMoved {
        /// The place it is in now.
        to: String,
        /// That is the default one, which people know by name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_default: bool,
        /// Bytes that came free where it was; 0 while the original is still there.
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        freed: u64,
        /// The account could not be started there to check, so the original waits for its next
        /// start.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_unchecked: bool,
    },
    /// `failed`: a turn failed, or Claude Code ended. `text`: what Claude Code said of it.
    ChatFailed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `failed`: the account has to sign in again.
    SignInNeeded {
        /// To whom; absent for Claude.
        #[serde(default, skip_serializing_if = "Provider::is_claude")]
        #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
        provider: Provider,
        /// The conversation that stopped for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        chat: Option<ChatRef>,
    },
    /// `failed`: a member of a project cannot work.
    MemberDown {
        /// Whose agent it is in its account; absent for a program of this computer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        problem: Option<CrewProblem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        text: Option<String>,
    },
    /// `failed`: the account's Linux disk is still where it was, though it was to move.
    DiskNotMoved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        why: Option<DiskMoveFailure>,
    },
    /// `failed`: the account's Linux disk is at its new place, where the account did not start.
    DiskNotStarted,
    /// `computer`: the account's `window` (Claude Code's name for it, such as `five_hour`;
    /// `other` for one of another length) is used up until then.
    QuotaReached {
        /// Whose window it is, where that is to be said: of an account that has Claude alone
        /// nothing is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        window: String,
        until: Timestamp,
    },
    /// `computer`: the same, where nobody says until when. `window` `workspace` is what the
    /// company or the workspace allows.
    QuotaReachedUndated {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        window: String,
    },
    /// `computer`: the account's `window` has room again.
    QuotaRestored {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        window: String,
        /// Messages kept for it in the account's conversations, which the person sends.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        waiting: Option<u32>,
        /// It is a limit of the account's second sign-in, Claude Desktop's.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_desktop: bool,
    },
    /// `computer`: what a member, or a goal's 駕駛員, runs on is nearly used up.
    QuotaNearlyFull {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        provider: Option<Provider>,
        /// Whose sign-in: an account's or an agent's name.
        name: String,
        window: String,
        percent: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        resets_at: Option<Timestamp>,
        /// New tasks on it wait now.
        #[serde(default)]
        holds: bool,
    },
    /// `computer`: this computer has almost used up the files it can have open at once.
    FilesLow {
        percent: u32,
        open: u32,
        limit: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        resume_below: Option<u32>,
        /// Those with the most open, by name alone.
        #[serde(default)]
        programs: Vec<String>,
    },
    /// `plugin`: its own words, always shown beside its name.
    Plugin {
        title: String,
        #[serde(default)]
        text: String,
    },
    /// 「在通知裡顯示內容」is off: `group`, `source` and `brief` are all there is to say.
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeQuestion {
    pub text: String,
    /// A word or two for it, where several questions show side by side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub header: Option<String>,
    /// None: only the person's own words answer it.
    #[serde(default)]
    pub options: Vec<DeskNoticeOption>,
    #[serde(default)]
    pub is_multi: bool,
}

/// One line of a card of the daemon's own, for the window to say in the person's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeWords {
    pub code: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))]
    pub params: BTreeMap<String, Value>,
    /// The line as it stands on the card: what is shown for a code nobody knows.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeskNoticeOption {
    /// As it was given: an answer names the option by it.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_recommended: bool,
}

/// What an answer goes to, and by which of the app's methods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeskNoticeAnswer {
    /// `chat.command`'s `answer`, of the kind `body` asks for.
    ChatCard { chat: ChatRef, card: String },
    /// Another message: `chat.command`'s `send`.
    Chat { chat: ChatRef },
    /// `crew.answer`.
    CrewQuestion { task: String, question: String },
    /// `crew.approve`.
    CrewApproval { task: String, question: String },
    /// `crew.answerAsk`, or `crew.dismissAsk` for 知道了.
    CrewAsk { goal: String, ask: String },
    /// `crew.boardPost`, as an `answer`.
    CrewThread { goal: String, thread: String },
    /// `crew.mergeTasks` with this task alone.
    CrewHandIn { task: String },
    /// `crew.landGoal`.
    CrewMerge { goal: String },
    /// Another message to its 駕駛員: `crew.sendGoal`.
    CrewGoal { goal: String },
}

/// Why a card is worth another look, or came back after it was put away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeskNoticeReminder {
    /// 駕駛員 needs the answer by then.
    Due { stage: CrewDueStage, due: Timestamp },
    /// A member has waited in Claude Code's terminal this long.
    Waited { minutes: u32 },
}

/// Why a card's main button opens it in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeskNoticeOpenFor {
    /// It does not all fit on a card.
    TooLong,
    /// It holds characters that show as nothing or turn the text around: what shows is not what
    /// would run, or be answered.
    HiddenCharacters,
    /// It changes files.
    WritesFiles,
    /// Claude runs commands without asking in this conversation: what still asks is worth more
    /// than a glance.
    FullAccess,
    /// It is decided where all of it shows: a lineup, a folder, a rule, a sign-in, a menu in the
    /// terminal, a command that runs a script.
    AppOnly,
    /// 「在通知裡顯示內容」is off.
    ContentHidden,
}

/// Where 打開 leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeskNoticePlace {
    Chat {
        chat: ChatRef,
    },
    Goal {
        project: String,
        goal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        task: Option<String>,
    },
    /// 協作's own page, on `project` when one is given.
    Crew {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        project: Option<String>,
    },
    /// 協作's 陣容: who can work and what is wrong with them.
    Lineup,
    /// The account, where it signs in.
    Account {
        instance: InstanceId,
        /// To whom; absent for Claude.
        #[serde(default, skip_serializing_if = "Provider::is_claude")]
        #[cfg_attr(feature = "ts", ts(as = "Option<Provider>", optional))]
        provider: Provider,
    },
    /// The account's page after a move of its Linux disk. With `trouble`, how that went wrong,
    /// also the sheet that says so, from where it moves again or back.
    DiskMove {
        instance: InstanceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        trouble: Option<DiskMoveOutcome>,
    },
    Plugin {
        plugin: String,
        /// The page it opens, the first its manifest declares.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        page: Option<String>,
    },
    /// The main window as it is.
    App,
}

/// `deskNotice.dismiss`: cards leave the window. What needs the person still does: the app and
/// the Dock's number keep it. Ids it does not know are passed over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DismissDeskNotices {
    pub ids: Vec<String>,
    /// The person read them: a conversation's end counts as seen everywhere, as `chat.seen` has
    /// it. Absent for 稍後 and for a card whose time was up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_seen: bool,
}

/// `deskNotice.setQuiet`: no cards until then; what still needs the person comes after it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDeskQuiet {
    /// Absent: quiet ends now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<DeskQuiet>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeskQuiet {
    /// An hour from now.
    Hour,
    /// The next 08:00 by this computer's clock.
    Morning,
}

/// Changes to the notices' switches; absent fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(optional_fields))]
#[serde(rename_all = "camelCase", default)]
pub struct NoticesPatch {
    pub is_on: Option<bool>,
    pub needs_you: Option<bool>,
    pub finished: Option<bool>,
    pub failed: Option<bool>,
    pub computer: Option<bool>,
    pub plugins: Option<bool>,
    pub shows_content: Option<bool>,
    pub sound: Option<bool>,
}

/// `deskNotice.setSight`: what a window of the app shows while it is the one in front, sent
/// whenever that changes and again after every `snapshot`; with nothing but `window` once it is
/// not in front. Nothing in sight gets a card. It is forgotten when the app's connection ends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDeskSight {
    /// The window's label, such as `main`.
    pub window: String,
    /// It is in front, whatever it shows: what it tells of by itself gets no card.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_front: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<ChatRef>>"))]
    pub chats: Vec<ChatRef>,
    /// The project whose page it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub project: Option<String>,
    /// The goal it shows of it; without one, nothing of any goal is in sight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ACCOUNT: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";

    #[test]
    fn a_notice_leaves_out_what_it_has_not() {
        let chat = json!({"instance": ACCOUNT, "session": "s-1"});
        let value = json!({
            "id": "chat:1",
            "group": "finished",
            "at": "2026-12-12T08:00:00Z",
            "source": {
                "account": {"id": ACCOUNT, "name": "Work", "color": "blue"},
                "chat": "Fix login",
            },
            "brief": {"who": "Work", "what": "All tests pass."},
            "body": {"kind": "chatFinished", "text": "Done.\nAll tests pass."},
            "answer": {"kind": "chat", "chat": chat},
            "canAllow": false,
            "staysSecs": 8,
            "opens": {"kind": "chat", "chat": chat},
        });
        let notice: DeskNotice = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(notice.group, DeskNoticeGroup::Finished);
        assert_eq!(notice.stays_secs, Some(DESK_NOTICE_STAYS_SECS));
        assert_eq!(serde_json::to_value(&notice).unwrap(), value);
    }

    #[test]
    fn a_notice_that_says_nothing_allows_nothing() {
        let notice: DeskNotice = serde_json::from_value(json!({
            "id": "chat:1",
            "group": "needsYou",
            "at": "2026-12-12T08:00:00Z",
            "brief": {"who": "Work", "what": "Needs you"},
            "body": {"kind": "hidden"},
            "opens": {"kind": "app"},
        }))
        .unwrap();
        assert_eq!(notice.answer, None);
        assert!(!notice.can_allow);
        assert_eq!(notice.stays_secs, None);
    }

    #[test]
    fn only_a_question_of_the_daemons_own_has_words_by_codes() {
        let asked = json!([{"text": "继续吗？", "options": [], "isMulti": false}]);
        for wire in [
            json!({"kind": "question", "questions": asked}),
            json!({"kind": "question", "questions": asked, "words": [
                {"code": "sub_session_exchanges", "params": {"count": 10}, "text": "继续吗？"},
            ]}),
        ] {
            let body: DeskNoticeBody = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(&body).unwrap(), wire);
        }
    }

    /// Claude's read as they always did, without a word of the provider.
    #[test]
    fn only_a_sign_in_that_is_not_to_claude_names_the_provider() {
        let chat = json!({"instance": ACCOUNT, "session": "s-1"});
        for (wire, to) in [
            (json!({"kind": "signInNeeded"}), Provider::Claude),
            (
                json!({"kind": "signInNeeded", "chat": chat}),
                Provider::Claude,
            ),
            (
                json!({"kind": "signInNeeded", "provider": "codex"}),
                Provider::Codex,
            ),
        ] {
            let body: DeskNoticeBody = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(&body).unwrap(), wire);
            let DeskNoticeBody::SignInNeeded { provider, .. } = body else {
                panic!("{body:?}");
            };
            assert_eq!(provider, to);
        }
        for (wire, to) in [
            (
                json!({"kind": "account", "instance": ACCOUNT}),
                Provider::Claude,
            ),
            (
                json!({"kind": "account", "instance": ACCOUNT, "provider": "codex"}),
                Provider::Codex,
            ),
        ] {
            let place: DeskNoticePlace = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(&place).unwrap(), wire);
            let DeskNoticePlace::Account { provider, .. } = place else {
                panic!("{place:?}");
            };
            assert_eq!(provider, to);
        }
    }

    /// Of an account that has Claude alone they read as they always did.
    #[test]
    fn a_limit_names_the_provider_only_where_that_is_to_be_said() {
        let until = "2026-12-22T14:00:00Z";
        for (wire, to) in [
            (
                json!({"kind": "quotaReached", "window": "five_hour", "until": until}),
                None,
            ),
            (
                json!({
                    "kind": "quotaReached", "provider": "codex", "window": "five_hour",
                    "until": until,
                }),
                Some(Provider::Codex),
            ),
            (
                json!({"kind": "quotaReachedUndated", "provider": "codex", "window": "workspace"}),
                Some(Provider::Codex),
            ),
            (
                json!({"kind": "quotaRestored", "window": "seven_day"}),
                None,
            ),
            (
                json!({"kind": "quotaRestored", "provider": "claude", "window": "seven_day"}),
                Some(Provider::Claude),
            ),
            (
                json!({
                    "kind": "quotaNearlyFull", "name": "Work", "window": "seven_day",
                    "percent": 95, "holds": true,
                }),
                None,
            ),
            (
                json!({
                    "kind": "quotaNearlyFull", "provider": "codex", "name": "Work",
                    "window": "seven_day", "percent": 95, "holds": true,
                }),
                Some(Provider::Codex),
            ),
        ] {
            let body: DeskNoticeBody = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(&body).unwrap(), wire);
            let (DeskNoticeBody::QuotaReached { provider, .. }
            | DeskNoticeBody::QuotaReachedUndated { provider, .. }
            | DeskNoticeBody::QuotaRestored { provider, .. }
            | DeskNoticeBody::QuotaNearlyFull { provider, .. }) = body
            else {
                panic!("{body:?}");
            };
            assert_eq!(provider, to);
        }
    }

    /// As a window reads what a newer daemon says.
    #[test]
    fn a_card_shows_all_the_same_with_more_on_it_than_the_window_knows() {
        let body: DeskNoticeBody =
            serde_json::from_value(json!({"kind": "signInNeeded", "later": {"a": 1}})).unwrap();
        assert!(matches!(body, DeskNoticeBody::SignInNeeded { .. }));
        let place: DeskNoticePlace =
            serde_json::from_value(json!({"kind": "account", "instance": ACCOUNT, "later": 1}))
                .unwrap();
        assert!(matches!(place, DeskNoticePlace::Account { .. }));
    }

    #[test]
    fn a_list_says_so_only_when_nobody_is_signed_in() {
        let value = json!({"epoch": "e", "revision": 1, "notices": [], "more": 0});
        let mut list: DeskNotices = serde_json::from_value(value.clone()).unwrap();
        assert!(!list.is_signed_out);
        assert_eq!(serde_json::to_value(&list).unwrap(), value);
        list.is_signed_out = true;
        assert_eq!(serde_json::to_value(&list).unwrap()["isSignedOut"], true);
    }

    #[test]
    fn requests_refuse_what_they_do_not_know() {
        let put_away: DismissDeskNotices = serde_json::from_value(json!({"ids": ["a"]})).unwrap();
        assert!(!put_away.is_seen);
        assert_eq!(
            serde_json::to_value(&put_away).unwrap(),
            json!({"ids": ["a"]})
        );
        assert!(
            serde_json::from_value::<DismissDeskNotices>(json!({"ids": [], "later": true}))
                .is_err()
        );
        let quiet: SetDeskQuiet = serde_json::from_value(json!({"until": "morning"})).unwrap();
        assert_eq!(quiet.until, Some(DeskQuiet::Morning));
        let over: SetDeskQuiet = serde_json::from_value(json!({})).unwrap();
        assert_eq!(over.until, None);
        assert!(serde_json::from_value::<SetDeskQuiet>(json!({"until": "week"})).is_err());
        let gone: SetDeskSight = serde_json::from_value(json!({"window": "main"})).unwrap();
        assert!(!gone.is_front && gone.chats.is_empty() && gone.project.is_none());
        assert_eq!(
            serde_json::to_value(&gone).unwrap(),
            json!({"window": "main"})
        );
    }
}
