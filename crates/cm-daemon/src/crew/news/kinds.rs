//! The things 駕駛員 is told of, and what of each is kept.

use cm_model::Provider;
use cm_proto::CrewMergeResult;
use cm_proto::CrewRuleState;
use cm_store::CrewNewsRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::crew::allow::ToldScript;
use crate::crew::board::record::json;
use crate::crew::threads::BoardNews;

/// What holds a task's conversation in its terminal, as 駕駛員 is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::crew) enum Held {
    /// A menu of Claude Code's own, which Esc closes.
    Menu,
    /// What only the person answers there.
    Person,
}

/// How soon 駕駛員 hears a kind of news (`docs/crew.md`〈規則〉 7), its project's pace being N
/// minutes ([`News::tier`] places each kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Tier {
    /// At once, also in the middle of a turn: the person answered or paused, a task stopped or
    /// can go no further. The lead's own merges that end late, and a stuck terminal, are such.
    Now,
    /// A member's question or a command to approve: together, one message every `min(2, N)`
    /// minutes at most.
    Asks,
    /// Reports, what it watches, jobs that ended, and the rest: together, one message every N
    /// minutes at most.
    Reports,
}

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
        /// Claude Code's terminal has long held its conversation with it.
        #[serde(default)]
        held: Option<Held>,
        /// The project's script the command runs, as it was read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        script: Option<ToldScript>,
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
        /// With `by_plugin`: which, as 駕駛員 reads it (`plugin “Tidy”`).
        #[serde(default)]
        plugin: Option<String>,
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
        /// Whose other accounts only the user sends its work to (`Project::left_to_user`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left_to_user: Option<Provider>,
    },
    /// A worker the goal heard rests or cannot work can again.
    MemberBack {
        worker: String,
        members: Vec<String>,
        /// Its tasks here that wait or work.
        tasks: Vec<String>,
        /// The model family whose limit it was.
        #[serde(default)]
        family: Option<String>,
    },
    Lineup {
        applied: bool,
        cards: Vec<String>,
    },
    Paused {
        paused: bool,
        /// The plugin that paused or resumed it, as 駕駛員 reads it; none: the person.
        #[serde(default)]
        plugin: Option<String>,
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
    /// A watch of the lead's was met, its time ran out, or the person or a plugin cancelled it.
    Watch {
        watch: String,
        what: String,
        met: bool,
        #[serde(default)]
        is_cancelled: bool,
        detail: Option<String>,
        note: Option<String>,
        /// The plugin that cancelled it, as 駕駛員 reads it; none: the person.
        #[serde(default)]
        plugin: Option<String>,
        /// Of one that goes on: how many times it held so far.
        #[serde(default)]
        times: Option<u32>,
        /// What became of the words it sends as it holds.
        #[serde(default)]
        sent: Option<Sent>,
    },
    /// The project's queue merged or rejected a task that was handed in.
    HandIn {
        task: String,
        title: String,
        merged: bool,
        reason: Option<String>,
        commit: Option<String>,
    },
    /// A rejected hand-in went back to its member by itself, the `round`th time.
    HandInReturned {
        task: String,
        title: String,
        member: String,
        round: u32,
        reason: String,
    },
    /// A rejected hand-in that did not go back to its member: the lead's to see to.
    HandInKept {
        task: String,
        title: String,
        member: String,
        reason: String,
        why: KeptWhy,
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
        /// Whose other accounts only the user sends its work to (`Project::left_to_user`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left_to_user: Option<Provider>,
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
        /// The goal's cards that could take more now, none of another account's where that is the
        /// user's to say (`Project::left_to_user`).
        room: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left_to_user: Option<Provider>,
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
    /// A merge of the lead's it did not hear all of: it went on in the background after it
    /// answered, or its answer did not reach the lead.
    Merges {
        /// Those the lead did not hear of, in the order it asked.
        tasks: Vec<MergedTask>,
        /// It answered with the others first.
        #[serde(default)]
        is_rest: bool,
        /// What to do next, as the results have it.
        next: String,
    },
    /// The person confirmed, declined or revoked a rule 駕駛員 proposed.
    RuleDecided {
        rule: String,
        /// As 駕駛員 wrote it: `prefix:cargo test`.
        written: String,
        /// Where it is now: `active`, `declined` or `revoked`.
        state: CrewRuleState,
    },
    /// A task that had not started went on by itself from a member whose account is used up to
    /// one of another account, as the person turned on for the project.
    NextAccount {
        task: String,
        title: String,
        from: String,
        from_member: String,
        to: String,
        to_member: String,
        why: UsedUp,
    },
}

/// How far the usage of an account is gone that nothing new starts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::crew) enum UsedUp {
    AtLimit,
    Nearly,
}

impl UsedUp {
    /// What is said of the account.
    pub(in crate::crew) fn words(self) -> &'static str {
        match self {
            Self::AtLimit => "is at its usage limit",
            Self::Nearly => "is close to its usage limit",
        }
    }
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

/// How one task of a merge went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::crew) struct MergedTask {
    pub(in crate::crew) task: String,
    /// None when the task could not be read.
    #[serde(default)]
    pub(in crate::crew) title: Option<String>,
    pub(in crate::crew) result: CrewMergeResult,
    /// In conflict.
    #[serde(default)]
    pub(in crate::crew) files: Vec<String>,
    /// Why it was not merged, or what stayed behind.
    #[serde(default)]
    pub(in crate::crew) reason: Option<String>,
    #[serde(default)]
    pub(in crate::crew) commit: Option<String>,
    /// Board warnings to it that it never read, one a line; their words are data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::crew) unread: Vec<String>,
}

impl MergedTask {
    /// Its work is in the goal's branch, or it had none.
    pub(in crate::crew) fn is_in(&self) -> bool {
        matches!(
            self.result,
            CrewMergeResult::Merged | CrewMergeResult::Nothing
        )
    }
}

/// What became of the words a watch of the lead's sends a task as it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(in crate::crew) enum Sent {
    To { task: String, title: String },
    Not { task: String, why: String },
}

/// Why a rejected hand-in did not go back to its member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::crew) enum KeptWhy {
    /// It went back as often as it may.
    Rounds,
    /// Its member card is not in the project any more.
    Gone,
    /// Its member's account cannot work now.
    Unavailable,
    /// The message could not reach it.
    Failed,
}

impl News {
    fn kind(&self) -> &'static str {
        match self {
            Self::Question { .. } => "question",
            Self::Done { .. } => "done",
            Self::Stopped { .. } => "stopped",
            Self::Stuck { .. } => "stuck",
            Self::MemberUnavailable { .. } => "member_unavailable",
            Self::MemberBack { .. } => "member_back",
            Self::Lineup { .. } => "lineup",
            Self::Paused { .. } => "paused",
            Self::JobEnded { .. } => "job_ended",
            Self::Watch { .. } => "watch",
            Self::HandIn { .. } => "hand_in",
            Self::HandInReturned { .. } => "hand_in_returned",
            Self::HandInKept { .. } => "hand_in_kept",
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
            Self::Merges { .. } => "merges",
            Self::RuleDecided { .. } => "rule_decided",
            Self::NextAccount { .. } => "next_account",
        }
    }

    fn task(&self) -> Option<&str> {
        match self {
            Self::Question { task, .. }
            | Self::Done { task, .. }
            | Self::Stopped { task, .. }
            | Self::Stuck { task, .. }
            | Self::HandIn { task, .. }
            | Self::HandInReturned { task, .. }
            | Self::HandInKept { task, .. }
            | Self::HandInNote { task, .. }
            | Self::Silent { task, .. }
            | Self::Review { task, .. }
            | Self::OutsideScope { task, .. }
            | Self::Verify { task, .. }
            | Self::NoProgress { task, .. }
            | Self::NextAccount { task, .. } => Some(task),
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

    /// How soon the lead hears of it. Every kind is placed here, a new one too: what cannot
    /// wait, even in the middle of a long turn, is `Now`; what asks the lead to decide, `Asks`;
    /// everything else, `Reports`.
    pub(super) fn tier(&self) -> Tier {
        match self {
            Self::UserAnswered { .. }
            | Self::Lineup { .. }
            | Self::Paused { .. }
            | Self::Stopped { .. }
            | Self::Stuck { .. }
            | Self::Merges { .. }
            | Self::HandInKept { .. }
            | Self::Question { held: Some(_), .. } => Tier::Now,
            Self::Question { .. }
            | Self::Board {
                board: BoardNews::PassedUp { .. } | BoardNews::Answered { .. },
            } => Tier::Asks,
            Self::Done { .. }
            | Self::Watch { .. }
            | Self::JobEnded { .. }
            | Self::HandIn { .. }
            | Self::HandInNote { .. }
            | Self::Review { .. }
            | Self::Variants { .. }
            | Self::OutsideScope { .. }
            | Self::Silent { .. }
            | Self::MemberUnavailable { .. }
            | Self::Quota { .. }
            | Self::QuotaRunsOut { .. }
            | Self::ChatsBusy { .. }
            | Self::MovedIn { .. }
            | Self::Converted { .. }
            | Self::DisksLow { .. }
            | Self::HandInReturned { .. }
            | Self::MemberBack { .. }
            | Self::RuleDecided { .. }
            | Self::Board { .. }
            | Self::Verify { .. }
            | Self::NoProgress { .. }
            | Self::NextAccount { .. } => Tier::Reports,
        }
    }

    /// Whether it reaches the lead during its turn when the project tells news as it comes (its
    /// pace at 0, as before there were tiers): the rest waits for the turn to end.
    pub(super) fn is_urgent_untiered(&self) -> bool {
        self.tier() != Tier::Reports
            || matches!(
                self,
                Self::JobEnded { .. } | Self::Watch { times: None, .. }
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
