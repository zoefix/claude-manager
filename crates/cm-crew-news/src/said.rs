//! What a piece of news says, as `newsLines.ts` has it (`NewsSaid`): its kind and what it names.
//! Names, titles and times stay as the daemon typed them; times are RFC 3339 instants as the
//! daemon writes them, read without checking. A number past what its field holds leaves the
//! piece unknown, where the desktop would show it.

/// What one piece of news says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A member asks the pilot something about a task.
    Question {
        member: String,
        title: String,
    },
    /// A member asks to run a command; the command is the first part.
    Approval {
        member: String,
        title: String,
    },
    /// Another member asks to run the command asked just before it.
    ApprovalSame {
        member: String,
        title: String,
    },
    /// A member reports on a task.
    Done {
        how: Standing,
        member: String,
        title: String,
        variant: Option<Variant>,
        /// A review's verdict, which only reviews have.
        verdict: Option<Verdict>,
    },
    Stopped {
        reason: StopReason,
        member: String,
        title: String,
    },
    /// A task waits for a member who left the project.
    StuckGone {
        title: String,
        member: String,
    },
    /// A task waits for others that were discarded.
    StuckDiscarded {
        title: String,
        count: u32,
    },
    /// An account, or one model family of it, is at its usage limit until `until`.
    Resting {
        rest: Rest,
        until: String,
    },
    RestingUnknown {
        rest: Rest,
    },
    /// An account cannot work for another reason; the person was told.
    Unavailable {
        rest: Rest,
    },
    /// An account, or one model family of it, that rested or could not work can again; `count`
    /// of the goal's tasks on it go on.
    MemberBack {
        rest: Rest,
    },
    /// The person applied the pilot's lineup: the cards it set.
    LineupApplied {
        cards: Vec<String>,
    },
    LineupDismissed,
    Paused,
    Resumed,
    /// Another goal's pilot moved `count` tasks to this goal.
    MovedIn {
        title: String,
        count: u32,
    },
    JobExited {
        code: i32,
    },
    JobStopped,
    JobUnknown,
    WatchMet,
    WatchCancelled,
    WatchMissed,
    /// A watch that goes on held again: `count` times so far.
    WatchAgain {
        count: u32,
    },
    /// A watch that went on ended as its time ran out, having held `count` times.
    WatchEnded {
        count: u32,
    },
    /// The project's queue merged a task's hand-in, as `commit` when it says.
    HandInMerged {
        title: String,
        commit: Option<String>,
    },
    HandInRejected {
        title: String,
    },
    /// The queue rejected it, and it went back to its member by itself: the `round`th time of
    /// at most `of`.
    HandInReturned {
        title: String,
        member: String,
        round: u32,
        of: u32,
    },
    /// The queue rejected it, and it did not go back to its member; `times` it went back
    /// already, when that is why.
    HandInKept {
        title: String,
        member: String,
        why: Kept,
        times: Option<u32>,
    },
    HandInWithdrawn {
        title: String,
    },
    /// The queue merged it, but it cannot be taken in here yet.
    HandInWaits {
        title: String,
    },
    /// Claude Manager's own word on a review; its words are the first part.
    Review {
        title: String,
    },
    Silent {
        member: String,
        title: String,
        minutes: u32,
    },
    /// An account's share of a usage window, and whether new tasks wait for its reset.
    Quota {
        worker: String,
        members: Vec<String>,
        percent: u32,
        window: Window,
        resets: Option<String>,
        is_held: bool,
    },
    /// At this rate an account runs out of a window at `runs_out_at`.
    QuotaRunsOut {
        worker: String,
        members: Vec<String>,
        window: Window,
        /// The model family a window of its own is of: `Claude/GPT`.
        window_name: Option<String>,
        runs_out_at: String,
        /// Before it resets then.
        resets: Option<String>,
        /// The goal's cards that could take more now, once that line is read.
        room: Option<Vec<String>>,
    },
    /// One variant of a task is merged; `count` are still open.
    VariantsMerged {
        title: String,
        count: u32,
    },
    VariantsSettled {
        title: String,
        count: u32,
    },
    /// A member's changes go beyond its scope; the files are the first part.
    OutsideScope {
        member: String,
        title: String,
    },
    /// Every crew conversation is in use, so `count` tasks wait.
    ChatsBusy {
        count: u32,
    },
    /// The person answered the pilot's question.
    UserAnswered,
    UserDismissed,
    DisksLow,
    /// A merge of the pilot's that it did not hear all of: `merged` of the `count` tasks told
    /// went in; the others came in its answer first when `is_rest`, else its answer was lost.
    Merges {
        merged: u32,
        count: u32,
        is_rest: bool,
    },
    /// The person decided on a rule of the pilot's; the rule is the first part.
    RuleDecided {
        rule: String,
        decision: RuleDecision,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleDecision {
    Confirmed,
    Declined,
    Revoked,
}

/// How a member's report says the task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Standing {
    Done,
    Unverified,
    WaitingExternal,
    NeedsDecision,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StopReason {
    /// Its turns ended without a report or a question.
    Quiet,
    /// Its program ended by itself.
    Exited,
    /// The same error three times in a row.
    Error,
    /// The provider refuses the conversation.
    Refused,
    CannotStart,
    /// The person stopped it.
    ByYou,
    /// Claude Manager was updated.
    Update,
    Other,
}

/// Why a rejected hand-in did not go back to its member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kept {
    /// It went back as often as it may.
    Rounds,
    /// Its member card left the project.
    Gone,
    /// Its member's account cannot work now.
    Unavailable,
    /// The message could not reach it.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Window {
    FiveHour,
    Weekly,
}

/// One of several variants of a task: `number` of `of`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Variant {
    pub number: u32,
    pub of: u32,
}

/// A review's verdict as the daemon names it (`ready`, `fix_then_merge`, or one this side does
/// not know), and how many comments it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub verdict: String,
    pub comments: u32,
}

/// Who is at a limit: an account and its members, or one model family of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rest {
    pub worker: String,
    pub members: Vec<String>,
    /// The model family whose limit it is, when only its tasks rest.
    pub family: Option<String>,
    /// The account's cards on other model families, which keep working.
    pub others: Option<Vec<String>>,
    /// How many of the goal's tasks wait for it.
    pub count: u32,
}
