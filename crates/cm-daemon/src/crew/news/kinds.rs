//! The things 駕駛員 is told of, and what of each is kept.

use cm_store::CrewNewsRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::crew::board::record::json;
use crate::crew::threads::BoardNews;

/// One thing to tell 駕駛員.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(in crate::crew) enum News {
    Question {
        task: String,
        title: String,
        member: String,
        question: String,
        options: Vec<String>,
        /// A command it asks to run, to approve or deny.
        #[serde(default)]
        command: Option<String>,
        /// The id approving that command takes.
        #[serde(default)]
        asked: Option<String>,
        /// What the command does, in the member's words.
        #[serde(default)]
        summary: Option<String>,
    },
    Done {
        task: String,
        title: String,
        member: String,
        failed: bool,
        report: String,
        /// From its structured report.
        #[serde(default)]
        standing: Option<String>,
        #[serde(default)]
        conclusion: Option<String>,
        #[serde(default)]
        for_lead: Option<String>,
        #[serde(default)]
        for_boss: Option<String>,
        /// "1 of 2" for a variant.
        #[serde(default)]
        variant: Option<String>,
        /// What to do next, as the facts have it.
        #[serde(default)]
        next: Option<String>,
        /// A review's.
        #[serde(default)]
        verdict: Option<String>,
        #[serde(default)]
        comments: usize,
    },
    Stopped {
        task: String,
        title: String,
        member: String,
        reason: String,
        detail: Option<String>,
    },
    /// What it waits for will not come by itself.
    Stuck {
        task: String,
        title: String,
        member: String,
        /// Tasks it depends on that were discarded; none when its member is gone.
        discarded: Vec<String>,
    },
    MemberUnavailable {
        worker: String,
        members: Vec<String>,
        tasks: Vec<String>,
        /// A usage limit, not trouble.
        resting: bool,
        until: Option<Timestamp>,
        why: String,
        /// The model family whose limit it is, when only that family's tasks rest.
        #[serde(default)]
        family: Option<String>,
        /// The goal's cards of the worker on another model family, which keep taking work.
        #[serde(default)]
        others: Vec<String>,
    },
    Lineup {
        applied: bool,
        cards: Vec<String>,
    },
    Paused {
        paused: bool,
    },
    /// A host job of the goal's ended, or was lost.
    JobEnded {
        job: String,
        command: String,
        /// A member's job; none for the lead's own.
        task: Option<String>,
        exit_code: Option<i32>,
        /// Someone stopped it, or its session ended.
        #[serde(default)]
        is_stopped: bool,
        tail: String,
    },
    /// A watch of the lead's was met, its time ran out, or the person cancelled it.
    Watch {
        watch: String,
        what: String,
        met: bool,
        #[serde(default)]
        is_cancelled: bool,
        detail: Option<String>,
        note: Option<String>,
    },
    /// The project's queue merged or rejected a task that was handed in.
    HandIn {
        task: String,
        title: String,
        merged: bool,
        reason: Option<String>,
        commit: Option<String>,
    },
    /// The person took a hand-in back, or the queue's merge cannot be taken in here yet.
    HandInNote {
        task: String,
        title: String,
        /// Why it waits; none once the person withdrew it.
        waits: Option<String>,
    },
    /// A member has put nothing out for a while.
    Silent {
        task: String,
        title: String,
        member: String,
        minutes: u32,
        last_tool: Option<String>,
    },
    /// A sign-in is close to its usage limit.
    Quota {
        worker: String,
        /// `five_hour` or `weekly`.
        window: String,
        percent: u32,
        resets_at: Option<Timestamp>,
        members: Vec<String>,
        /// New starts on it wait now.
        #[serde(default)]
        is_held: bool,
    },
    /// A window of a sign-in the goal works with runs out within the hour at the rate it is
    /// used, before it resets.
    QuotaRunsOut {
        worker: String,
        /// `five_hour` or `weekly`, with the model family a named window is of.
        window: String,
        runs_out_at: Timestamp,
        resets_at: Option<Timestamp>,
        members: Vec<String>,
        /// The goal's cards that could take more now.
        room: Vec<String>,
    },
    /// Where a review of a task stands.
    Review {
        task: String,
        title: String,
        text: String,
    },
    /// Every variant of one fan-out is settled; `tasks` are those still open once one is merged.
    Variants {
        title: String,
        tasks: Vec<String>,
        #[serde(default)]
        is_merged: bool,
    },
    /// A run changed files outside its task's scope.
    OutsideScope {
        task: String,
        title: String,
        member: String,
        files: Vec<String>,
    },
    /// Tasks wait because every chat host of the crew is in use.
    ChatsBusy {
        tasks: Vec<String>,
    },
    /// The person answered, or dismissed, a question of `ask_user`.
    UserAnswered {
        question: String,
        answer: Option<String>,
    },
    /// Another goal's lead moved tasks to this goal.
    MovedIn {
        from: String,
        /// That goal's title.
        title: String,
        tasks: Vec<String>,
    },
    /// The conversion from before the rewrite.
    Converted {
        text: String,
        /// The tasks that were stopped, one a line; their words are data.
        #[serde(default)]
        tasks: Vec<String>,
        /// How many more there are.
        #[serde(default)]
        more: usize,
    },
    /// Disks the project's work lands on are nearly full (`machines/disks`).
    DisksLow {
        /// One a line: where, and how much is free; names are data.
        disks: Vec<String>,
    },
    /// The board (`docs/crew-board.md`): a question passed up to 駕駛員, which wakes it, or a
    /// line that goes with its next news.
    Board {
        board: BoardNews,
    },
    /// Where a task's verification is (`docs/crew-board.md`〈驗證員〉); `passed` and `to_lead` wake
    /// 駕駛員.
    Verify {
        task: String,
        title: String,
        /// The author's card.
        member: String,
        /// The verifier's card.
        verifier: String,
        step: VerifyStep,
        /// 1 to 3.
        #[serde(default)]
        round: u32,
        /// The verification review.
        #[serde(default)]
        review: Option<String>,
    },
    /// A task went turns without changing a file, committing or reporting.
    NoProgress {
        task: String,
        title: String,
        member: String,
        turns: u32,
        #[serde(default)]
        last_tool: Option<String>,
    },
}

/// How far a task's verification is, as 駕駛員 is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::crew) enum VerifyStep {
    /// Its verifier started on it.
    Started,
    /// It waits for its verifier card's seat.
    Waiting,
    /// Its verifier said `ready`.
    Passed,
    /// Its verifier said `fix_then_merge`: the comments went back to its author.
    SentBack,
    /// Its rounds are used up: 駕駛員 judges it.
    ToLead,
}

impl News {
    fn kind(&self) -> &'static str {
        match self {
            Self::Question { .. } => "question",
            Self::Done { .. } => "done",
            Self::Stopped { .. } => "stopped",
            Self::Stuck { .. } => "stuck",
            Self::MemberUnavailable { .. } => "member_unavailable",
            Self::Lineup { .. } => "lineup",
            Self::Paused { .. } => "paused",
            Self::JobEnded { .. } => "job_ended",
            Self::Watch { .. } => "watch",
            Self::HandIn { .. } => "hand_in",
            Self::HandInNote { .. } => "hand_in_note",
            Self::Silent { .. } => "silent",
            Self::Quota { .. } => "quota",
            Self::QuotaRunsOut { .. } => "quota_runs_out",
            Self::Review { .. } => "review",
            Self::Variants { .. } => "variants",
            Self::OutsideScope { .. } => "outside_scope",
            Self::ChatsBusy { .. } => "chats_busy",
            Self::UserAnswered { .. } => "user_answered",
            Self::MovedIn { .. } => "moved_in",
            Self::Converted { .. } => "converted",
            Self::DisksLow { .. } => "disks_low",
            Self::Board { .. } => "board",
            Self::Verify { .. } => "verify",
            Self::NoProgress { .. } => "no_progress",
        }
    }

    fn task(&self) -> Option<&str> {
        match self {
            Self::Question { task, .. }
            | Self::Done { task, .. }
            | Self::Stopped { task, .. }
            | Self::Stuck { task, .. }
            | Self::HandIn { task, .. }
            | Self::HandInNote { task, .. }
            | Self::Silent { task, .. }
            | Self::Review { task, .. }
            | Self::OutsideScope { task, .. }
            | Self::Verify { task, .. }
            | Self::NoProgress { task, .. } => Some(task),
            Self::JobEnded { task, .. } => task.as_deref(),
            Self::Board {
                board:
                    BoardNews::PassedUp { from, .. }
                    | BoardNews::Warned { from, .. }
                    | BoardNews::Answered { by: from, .. },
            } => from.as_deref(),
            _ => None,
        }
    }

    /// Whether it reaches the lead during its turn; the rest comes as one once the turn ends.
    pub(super) fn is_urgent(&self) -> bool {
        matches!(
            self,
            Self::Question { .. }
                | Self::Stopped { .. }
                | Self::Stuck { .. }
                | Self::UserAnswered { .. }
                | Self::Lineup { .. }
                | Self::Paused { .. }
                | Self::JobEnded { .. }
                | Self::Watch { .. }
                | Self::Board {
                    board: BoardNews::PassedUp { .. } | BoardNews::Answered { .. }
                }
        )
    }

    pub(in crate::crew) fn record(&self, goal: &str, wakes: bool) -> CrewNewsRecord {
        CrewNewsRecord {
            id: 0,
            goal: goal.to_owned(),
            kind: self.kind().to_owned(),
            task: self.task().map(str::to_owned),
            body: json(self),
            wakes,
            at: Timestamp::now(),
        }
    }
}
