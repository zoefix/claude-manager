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
    /// A plugin stopped a task: not the person, and not the pilot. `plugin` is its name.
    StoppedByPlugin {
        plugin: String,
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
    /// A plugin paused all work, by its name.
    PausedByPlugin {
        plugin: String,
    },
    ResumedByPlugin {
        plugin: String,
    },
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
    /// A plugin cancelled what the pilot watched, by its name.
    WatchCancelledByPlugin {
        plugin: String,
    },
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
    /// A board question that is the pilot's to answer; its words are the first part.
    BoardQuestion {
        member: String,
        /// The asker is not a member but the person, the pilot or Claude Manager.
        role: Option<Role>,
        why: PassUp,
        /// The task it was meant for, when another one was.
        meant_for: Option<String>,
        /// Read from the member's last words, not posted with the tool.
        is_from_text: bool,
    },
    /// A member's board post that reached the pilot only; its words are the first part.
    BoardPost {
        member: String,
        role: Option<Role>,
        /// Read from the member's last words, not posted with the tool.
        is_from_text: bool,
        /// Owners of its paths beyond those a post may reach, who were not told.
        left: Option<u32>,
    },
    /// A board warning reached `count` tasks that are done or stopped; `names` are their cards.
    BoardSettled {
        names: Vec<String>,
        count: u32,
    },
    /// The board used its turns of the hour: members' posts reach only the pilot until `until`.
    BoardBraked {
        turns: u32,
        until: String,
    },
    /// A line of Claude Manager's on the board; its words are the first part.
    BoardLine,
    /// A member answered the pilot's board question; its words are the first part.
    BoardAnswered {
        member: String,
        role: Option<Role>,
    },
    /// Merging a task changed files that `count` open tasks change too; each was told.
    BoardMerged {
        title: String,
        count: u32,
    },
    /// Another goal landed on `into` with files that `count` tasks of this goal change too.
    BoardLanded {
        goal: String,
        into: String,
        count: u32,
    },
    /// Two tasks change the same files: who does what is the pilot's to decide.
    BoardOverlap {
        one: String,
        other: String,
        files: Files,
    },
    /// Claude Manager's post to a member: a task merged into the goal's `branch` changed files
    /// it changes too.
    PostMerged {
        title: String,
        branch: String,
        files: Files,
    },
    /// The goal's worktree changed: a task was merged into it.
    PostGoalMerged {
        title: String,
    },
    /// Another goal landed on `into` with files the member changes too.
    PostLanded {
        goal: String,
        into: String,
        files: Files,
    },
    /// Two tasks change the same files.
    PostOverlap {
        one: String,
        other: String,
        files: Files,
    },
    /// A task the member waited for is done.
    PostHandoff {
        title: String,
    },
    /// A review's verdict on a task (`ready`, `fix_then_merge`), or none, in round `round` of 3.
    ReviewVerdict {
        reviewer: String,
        title: String,
        verdict: Option<String>,
        round: u32,
    },
    /// A task went back to its author with `comments` of a review; the comments are the parts.
    ReviewSentBack {
        title: String,
        comments: u32,
        reviewer: String,
        round: u32,
    },
    /// A task went back to its author with a note after a review.
    ReviewNote {
        title: String,
        reviewer: String,
        round: u32,
    },
    /// A task reported its fix and went back to its review.
    ReviewFixed {
        title: String,
        reviewer: String,
        round: u32,
    },
    /// A task reported its fix after its review's last round: the pilot reads it.
    ReviewRoundsOver {
        title: String,
        reviewer: String,
    },
    /// Where a task's verification is: who verifies it, and in which round.
    Verify {
        step: VerifyStep,
        verifier: String,
        title: String,
        /// `sent_back`: the author it went back to.
        member: Option<String>,
        round: Option<u32>,
    },
    /// A member went `turns` turns on a task without changing a file, committing or reporting;
    /// its last step, when known, is the part labelled `step`.
    NoProgress {
        member: String,
        title: String,
        turns: u32,
    },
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
    /// A task that had not started went to a member of the account `to` by itself, as the usage
    /// of its own, `worker`, is used up, or nearly.
    NextAccount {
        title: String,
        worker: String,
        members: Vec<String>,
        to: String,
        to_members: Vec<String>,
        is_nearly: bool,
    },
}

/// How far a task's verification is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifyStep {
    Started,
    /// Waiting for the verifier's free seat.
    Waiting,
    Passed,
    SentBack,
    /// Its rounds are used up: the pilot judges it.
    ToLead,
}

/// Files a post names: the first ones, and how many more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub names: Vec<String>,
    pub more: u32,
}

/// Who wrote on the board when it was no member: the daemon names them by these words
/// (`the person`, `the pilot`, `Claude Manager`), which whoever shows it words as a role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    You,
    Pilot,
    System,
}

impl Role {
    /// The role a name of the daemon's stands for, when it is one.
    pub fn of(name: &str) -> Option<Self> {
        match name {
            "the person" => Some(Self::You),
            "the pilot" => Some(Self::Pilot),
            "Claude Manager" => Some(Self::System),
            _ => None,
        }
    }
}

/// Why a board question is the pilot's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassUp {
    /// It was asked of the pilot.
    Named,
    /// The task asked cannot answer now.
    CannotAnswer,
    /// The task asked did not answer in time.
    Unanswered,
    /// The task asked was moved, stopped or closed before it read it.
    Withdrawn,
    /// Its thread went past four posts of members.
    TooLong,
    /// The board reaches only the pilot for now.
    LeadOnly,
    /// The person passed it to the pilot.
    ByYou,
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
