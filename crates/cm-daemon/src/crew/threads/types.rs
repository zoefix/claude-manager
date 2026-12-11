//! The board's types: what callers give and get besides cm-proto's.

use cm_proto::{CrewPassUp, CrewPost, CrewPostKind, CrewThread};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// What `read` gives at most at once.
pub(crate) const MAX_READ_POSTS: usize = 10;
pub(crate) const MAX_READ_BYTES: usize = 8 * 1024;
/// The size of the teammates list and of the goal's decisions in a member's messages.
pub(crate) const MAX_TEAMMATES_BYTES: usize = 1536;
pub(crate) const MAX_DECISIONS_BYTES: usize = 2048;

/// Whether a recipient must read a post of this kind before its report settles and before it is
/// merged: questions, answers and decisions; never warnings, claims or Claude Manager's own.
pub(crate) fn blocks(kind: CrewPostKind) -> bool {
    matches!(
        kind,
        CrewPostKind::Question | CrewPostKind::Answer | CrewPostKind::Decision
    )
}

/// A post as a member or 駕駛員 gives it (the `board` tools). `to` is as it was said: a task id,
/// or a card's name when one open task of the goal has it; `is_to_lead` asks 駕駛員, `is_to_all`
/// (駕駛員 and the person only) is every open task of the goal.
#[derive(Debug, Clone)]
pub(crate) struct NewPost {
    pub(crate) kind: CrewPostKind,
    pub(crate) text: String,
    pub(crate) to: Vec<String>,
    pub(crate) is_to_lead: bool,
    pub(crate) is_to_all: bool,
    /// Relative to the repository, the goal's folder in full, or the member's own worktree in
    /// full.
    pub(crate) paths: Vec<String>,
    /// The thread it joins; `None` opens one (a question, a warning, a decision, a claim). An
    /// answer always joins one.
    pub(crate) thread: Option<String>,
}

impl From<cm_proto::PostCrewBoard> for NewPost {
    fn from(post: cm_proto::PostCrewBoard) -> Self {
        Self {
            kind: post.kind,
            text: post.text,
            to: post.to,
            is_to_lead: post.is_to_lead,
            is_to_all: post.is_to_all,
            paths: post.paths,
            thread: post.thread,
        }
    }
}

/// A `system` post (agent D: merge impact, overlaps). Said once for its `once` key in the goal.
/// With no `to` it is only on the board: nobody gets it, no digest changes.
#[derive(Debug, Clone)]
pub(crate) struct SystemPost {
    pub(crate) goal: String,
    /// Task ids; closed ones are left out.
    pub(crate) to: Vec<String>,
    pub(crate) paths: Vec<String>,
    /// Claude Manager's English words; what others wrote in it went through `not_a_notice`.
    pub(crate) text: String,
    pub(crate) fact: Option<cm_proto::CrewPostFact>,
    /// Such as `overlap:<a>:<b>` or `merged:<task>:<to>`; `None` is said every time.
    pub(crate) once: Option<String>,
    /// A thread of the goal to join (a review's rounds); an unknown one, or another goal's,
    /// opens a new thread.
    pub(crate) thread: Option<String>,
    /// The line 駕駛員 gets with its next news (never waking), when any.
    pub(crate) for_lead: Option<String>,
}

/// When one recipient reads a post (〈送達〉's table), for the poster's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReadWhen {
    /// At its next step: it works and reads while it works.
    NextStep,
    /// When this turn ends.
    TurnEnd,
    /// It waits for this very answer and goes on with it now.
    GoesOn,
    /// When it next starts, or wakes from what it waits for.
    AtStart,
    /// After the answer to its own question.
    AfterItsAnswer,
    /// When it goes on, which this does not make it do.
    Later,
    /// The question went to 駕駛員 instead.
    PassedUp,
    /// 駕駛員 or the person reads it on the board.
    OnTheBoard,
}

/// One recipient a post reached, and when it reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reached {
    /// A task id; `None`: 駕駛員 (or the person, with `is_person`).
    pub(crate) task: Option<String>,
    pub(crate) is_person: bool,
    /// The card's name, `pilot` or `you`.
    pub(crate) name: String,
    pub(crate) when: ReadWhen,
}

/// What became of a post, for the tool's or the app's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Posted {
    pub(crate) post: String,
    /// The thread as it is now, with the post.
    pub(crate) thread: CrewThread,
    pub(crate) reached: Vec<Reached>,
    /// English lines for the poster: refused paths and why, owners kept for 駕駛員 only, the
    /// thread handed to 駕駛員, the board 駕駛員's only for the rest of the hour.
    pub(crate) notes: Vec<String>,
    /// The same words from the same author within 30 minutes: nothing was sent again.
    pub(crate) is_duplicate: bool,
}

/// What `read` looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadQuery {
    /// What waits for the reader; reading it counts as read.
    Unread,
    Thread(String),
    /// Words in posts and paths of the goal's board, newest first.
    Search(String),
    /// 駕駛員's: the threads passed up to it that it has not settled.
    Passed,
}

/// What `read` gives: posts oldest first, and how many more there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadPage {
    pub(crate) posts: Vec<CrewPost>,
    pub(crate) more: usize,
}

/// A teammate, as a member's messages and `board{op: peers}` list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Teammate {
    pub(crate) task: String,
    pub(crate) title: String,
    pub(crate) card: String,
    /// The task's state word: `waiting`, `working`, ….
    pub(crate) state: String,
    /// What `start` declared.
    pub(crate) scope: Vec<String>,
    pub(crate) claims: Vec<String>,
}

/// What a finished predecessor hands a task that depended on it (〈成員知道的事〉).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Handoff {
    pub(crate) task: String,
    pub(crate) title: String,
    pub(crate) card: String,
    /// Its report's conclusion, else its summary.
    pub(crate) conclusion: Option<String>,
    /// At most 20 files it changed; `more_files` says how many were left out.
    pub(crate) files: Vec<String>,
    pub(crate) more_files: usize,
    /// The words of the warnings it posted.
    pub(crate) warnings: Vec<String>,
}

/// A question to the task that it has not answered (`report`'s answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Owed {
    pub(crate) post: String,
    pub(crate) thread: String,
    pub(crate) from_name: String,
    pub(crate) text: String,
}

/// What `report`'s answer tells a member of the board (〈等回覆〉, 〈系統主動提醒〉 1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReportNotes {
    pub(crate) owed: Vec<Owed>,
    /// Files the goal's branch changed since the task's start that it changed too, which its
    /// branch has not taken in yet.
    pub(crate) behind: Vec<String>,
}

/// A thread that waits for the person: the inbox's `thread` kind (〈介面〉 等你決定).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PersonThread {
    pub(crate) thread: String,
    pub(crate) goal: String,
    /// The task that opened it, when a member did.
    pub(crate) task: Option<String>,
    /// Its opening post's words, at most 500 characters.
    pub(crate) text: String,
    /// Since when it waits for the person.
    pub(crate) at: Timestamp,
}

/// What 駕駛員 hears of the board (`News::Board`, worded by the news layer). Only
/// [`BoardNews::PassedUp`] and [`BoardNews::Answered`] wake it; the others go with its next
/// news.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "board", rename_all = "snake_case")]
pub(crate) enum BoardNews {
    /// A question that is 駕駛員's to answer. Wakes it.
    PassedUp {
        thread: String,
        post: String,
        why: CrewPassUp,
        /// Who asked: the task, when a member did.
        from: Option<String>,
        from_name: String,
        /// The task it was meant for, when one was.
        meant_for: Option<String>,
        meant_for_name: Option<String>,
        text: String,
        paths: Vec<String>,
        /// A member without MCP wrote it as a `CM-POST` line.
        #[serde(default)]
        from_text: bool,
    },
    /// A member's post that reached 駕駛員 only: a warning in `lead_only`, a post in a thread
    /// with 駕駛員, a warning with more owners than it may reach.
    Warned {
        thread: String,
        post: String,
        from: Option<String>,
        from_name: String,
        text: String,
        paths: Vec<String>,
        /// Owners found by its paths that it did not go to: past 6.
        owners_left: usize,
        /// A member without MCP wrote it as a `CM-POST` line.
        #[serde(default)]
        from_text: bool,
    },
    /// An answer to a question 駕駛員 asked on the board. Wakes it: it asked because it needs it.
    Answered {
        thread: String,
        post: String,
        /// The task that answered, when a member did.
        by: Option<String>,
        by_name: String,
        text: String,
    },
    /// A warning reached tasks that are done or stopped: they read it if they go on.
    WarnedSettled {
        thread: String,
        tasks: Vec<String>,
        names: Vec<String>,
    },
    /// The goal used its hour's board turns: members' posts go to 駕駛員 only until `until`.
    Braked { turns: u32, until: Timestamp },
    /// A `system` post's line for 駕駛員.
    Line { text: String },
}

/// Who settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settler {
    Lead,
    Person,
}

/// Who posts, besides members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Poster {
    Lead,
    Person,
}

/// Who reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reader {
    Task(String),
    Lead(String),
}
