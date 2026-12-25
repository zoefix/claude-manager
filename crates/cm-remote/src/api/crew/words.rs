//! The words of 協作 that a phone reads: each with the same spelling as the computer's own
//! protocol (`cm-proto`), and `Unknown` for one a newer computer added.

macro_rules! words {
    ($($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident,)* })*) => {$(
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$doc])* $variant,)*
            /// One a newer computer added.
            #[default]
            #[serde(other)]
            Unknown,
        }

        impl $name {
            /// Every one this version names.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
        }
    )*};
}

pub(super) use words;

// A word marked `crew2` goes only to a phone that asked for [`PhoneFeature::Crew2`]
// (`crate::api::PhoneFeature`); any other reads it as the nearest one it knows
// (`super::older`). One marked `crew3` likewise goes only to a phone given `Crew3`
// (`super::crew3`), and one marked `codex` to a phone given `Codex`.
words! {
    CrewWorkerKind {
        /// A Claude Manager account (Claude Code in its Linux).
        Account,
        /// The computer's own Codex.
        Codex,
        ClaudeCode,
        Gemini,
        Antigravity,
        Custom,
        /// Any other agent CLI on the computer.
        Cli,
        /// `codex`: a Claude Manager account's Codex, in its Linux; any other phone reads it as
        /// `account`.
        AccountCodex,
    }

    CrewWorkerState {
        Ready,
        Working,
        /// At a usage limit.
        Resting,
        /// Signed out, gone, or it cannot start ([`CrewProblem`]).
        Unavailable,
    }

    CrewProblem {
        SignedOut,
        /// Its program is gone or does not run.
        ProgramMissing,
        /// Its organization does not allow this Claude Code version.
        VersionNotAllowed,
        /// Claude Desktop's account, for which Claude Code is not authorized yet: only at the
        /// computer.
        NeedsAuthorization,
        CannotStart,
        /// `crew2`: its organization's remote managed settings could not be loaded.
        OrgSettings,
    }

    CrewQuotaWindow {
        FiveHour,
        /// A week or longer (all models, or one model's).
        Weekly,
    }

    CrewQuotaSource {
        ClaudeCode,
        CodexRecords,
        AgentCommand,
        Vendor,
        /// `codex`: an account's Codex, asked what OpenAI says of its usage; any other phone reads
        /// it as `agentCommand`.
        AccountCodex,
    }

    CrewIcon {
        Lead,
        Research,
        Product,
        Architecture,
        Design,
        Code,
        Review,
        Test,
        Debug,
        Acceptance,
        Operations,
        Docs,
        Security,
        Performance,
        Data,
        Translate,
        Writing,
        Marketing,
    }

    CrewColor { Slate, Red, Orange, Amber, Green, Teal, Blue, Indigo, Violet, Pink, }

    /// Who did something either may do.
    CrewActor {
        /// The person, at the computer or on a phone.
        User,
        /// The goal's 駕駛員, with its tools.
        Lead,
    }

    CrewGoalState {
        Starting,
        Running,
        Idle,
        /// No lead can run it now.
        Waiting,
    }

    /// What a goal's wait comes to, where its reason alone does not say.
    CrewGoalWaitWhy {
        /// Claude Code asks whether to trust the folder, which could not be answered.
        TrustPrompt,
        /// Claude Code asks whether to turn on Code Mode.
        CodeMode,
        /// Claude Code took too long to get ready.
        TimedOut,
        /// The account is gone.
        Gone,
        /// What the lead would need is wider than the project.
        WiderFolder,
        /// The folder is none of the project's any more.
        NotTheProjects,
        /// The folder is in no shared folder any more.
        NotShared,
    }

    CrewGoalWaitReason {
        /// The project has no lead card.
        NoLead,
        /// Every lead runs as many goals as its seats.
        SeatsFull,
        Resting,
        SignedOut,
        /// Its lead's engine needs the person to authorize Claude Code once, at the computer.
        NeedsAuthorization,
        Held,
        FolderNotShared,
        ClaudeNotReady,
        Unavailable,
        Paused,
        /// No room to start it (`short` says of what).
        Memory,
        /// `crew2`: Claude Manager keeps as many conversations for crews as it may.
        Chats,
    }

    CrewGoalDelayReason {
        /// The account's Linux starts.
        Linux,
        /// Claude Code starts, or is installed first.
        Claude,
        /// Another lead takes the goal over.
        Handover,
        /// Claude Code compacts the conversation.
        Compacting,
    }

    /// Why a goal went from one lead to another.
    CrewHandoverCause {
        WeeklyLimit,
        FiveHourLimit,
        Failures,
        SignInEnded,
        MemberHeld,
        MemberRemoved,
        Unavailable,
        /// Only in goals of before the crew.
        Rerouted,
        /// Only in goals of before the crew.
        Escalated,
        /// `crew2`: the record of its conversation grew too large to take up again.
        RecordTooLarge,
        /// `crew2`: the person had it go on in a new conversation (`crew.openGoalAnew`).
        StartedAnew,
        /// `crew3`: its account was nearly at its limit and another lead card could take over,
        /// so it wrote its handover note and handed over between two turns.
        NearlyFull,
    }

    CrewLandingState {
        /// Nothing to land yet, or more to come.
        Open,
        Landing,
        Landed,
        /// Only the person can unblock it.
        Blocked,
    }

    CrewLandingProblem {
        /// The work folder has changes of the person's own in the same files.
        Dirty,
        /// The work folder is on another branch now.
        BranchChanged,
        Conflict,
        /// The project asks before landing.
        AskFirst,
        Git,
    }

    /// What a goal itself (not one of its tasks) waits for the person to do.
    CrewGoalNeed {
        /// Agree to land it on the work branch.
        AskFirst,
        /// A menu of Claude Code's own has held its terminal for a while: only at the computer.
        Menu,
        /// Authorize Claude Code once, at the computer.
        Authorize,
        /// Give a lead's account a folder (`waiting.wider`).
        Folder,
        /// No lead can take it, and none will by itself.
        NoLead,
        /// Landing stopped at something only the person can clear.
        Landing,
    }

    CrewTaskState {
        Waiting,
        Working,
        /// It asked; the answer goes on in its conversation.
        Asking,
        Stopped,
        /// It reported; 駕駛員 merges it, closes it or sends it more.
        Done,
        Closed,
    }

    /// Whose move it is.
    CrewNext {
        /// It starts or goes on by itself.
        Itself,
        Member,
        Lead,
        /// The person answers, signs a worker in, or unblocks it.
        You,
        Nobody,
    }

    CrewActivityKind {
        /// Its program, Linux or worktree is getting ready.
        Starting,
        Thinking,
        Command,
        Tool,
        /// Between turns, about to go on.
        Retrying,
    }

    CrewWaitReason {
        Dependency,
        /// Its member runs as many as its seats, or the person holds it.
        Seat,
        /// Its worker is at a usage limit or unavailable.
        Resting,
        /// No room for one more run (`short` says of what).
        Memory,
        Capacity,
        Paused,
        /// Its worker's account may not use the project's folder (`wider`).
        Folder,
        /// `crew2`: its worker's sign-in is nearly full; new starts wait for the reset or the
        /// person (`crew.endRest`).
        Quota,
        /// `crew2`: Claude Manager keeps as many conversations for crews as it may.
        Chats,
        /// `crew2`: an outside condition (`condition`).
        Condition,
        /// `crew2`: a task it depends on is handed in and not confirmed merged (`tasks`).
        HandIn,
    }

    /// What a wait for memory is short of.
    CrewShortage { Computer, Linux, Connections, Files, }

    CrewQuestionTo {
        Lead,
        /// Only the person can answer it.
        You,
    }

    CrewStopReason {
        /// Its turn ended without a report or a question, and again after one nudge.
        Quiet,
        Exited,
        Error,
        /// The provider refuses the request.
        Refused,
        CannotStart,
        ByLead,
        ByYou,
        Update,
    }

    CrewOutcome { Succeeded, Failed, }

    CrewClosedHow {
        Merged,
        /// Nothing to merge, or merged some other way.
        Accepted,
        /// Not merged; its branch stays.
        Kept,
        Discarded,
    }

    CrewWorkspace {
        /// A worktree and branch of its own.
        Own,
        /// The goal's own worktree, for work that changes nothing.
        Goal,
    }

    CrewSpeaker { You, Lead, Member, }

    /// What happened to a task.
    CrewHistoryKind {
        Created,
        Started,
        Resumed,
        Asked,
        Answered,
        Messaged,
        Note,
        Rested,
        Retried,
        Nudged,
        Stopped,
        Reported,
        Moved,
        Merged,
        MergeConflict,
        Closed,
        /// Closed, yet its worktree stays; the text says why.
        Kept,
        /// `crew2`: a task was forked from it, or it from one.
        Forked,
        /// `crew2`: handed to the project's merge queue.
        HandedIn,
        /// `crew2`: its hand-in was rejected or withdrawn.
        Returned,
        /// `crew2`: a command it asked for was approved, or denied.
        Approved,
        Denied,
        /// `crew2`: it waits for a condition, or the condition was met or its deadline passed.
        Waits,
        Woke,
        /// `crew2`: a review's comments went back to it.
        SentBack,
    }

    /// When a member reads a message.
    CrewDelivery {
        NextStep,
        /// Its turn was interrupted for it.
        Interrupts,
        /// This member cannot read while it works.
        TurnEnd,
        /// It goes on with it now.
        Resumes,
        /// It goes on with it once it has a seat.
        WithStart,
    }

    /// How far a message got.
    CrewDeliveryState { Queued, Sent, Delivered, Failed, }

    CrewMergeResult {
        Merged,
        /// It changed nothing: accepted.
        Nothing,
        Conflict,
        Refused,
        /// `crew2`: handed to the project's merge queue; the task closes once it is confirmed
        /// merged.
        HandedIn,
    }

    CrewLineupState { Pending, Applied, Dismissed, Superseded, }

    /// Who a message of a transcript is from.
    CrewTranscriptSpeaker { Leader, User, Helper, Check, Reviewer, }

    CrewOutputStream { Stdout, Stderr, }

    CrewTodoStatus { Pending, InProgress, Completed, }

    /// A text of a task that `crew.taskText` pages through.
    CrewTextOf { Spec, Report, Question, }
}

/// Reads a word the phone sent; an unknown one is refused.
pub(crate) fn known<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default + PartialEq,
{
    let word = T::deserialize(deserializer)?;
    if word == T::default() {
        return Err(serde::de::Error::custom("not a word this version knows"));
    }
    Ok(word)
}

/// [`known`] for a word that may be left out.
pub(crate) fn known_if_given<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default + PartialEq,
{
    known(deserializer).map(Some)
}
