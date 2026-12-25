//! Each word of 協作 as a phone reads it. Every variant is named, so that one added to the local
//! protocol is decided here.

use cm_proto as local;
use cm_remote::api as phone;

/// After `;`, words a phone has none of yet: each as the one it reads closest.
macro_rules! same {
    ($($name:ident: $from:ident => $to:ident {
        $($variant:ident)* $(; $($newer:ident as $read:ident)*)?
    })*) => {$(
        pub(crate) fn $name(word: local::$from) -> phone::$to {
            match word {
                $(local::$from::$variant => phone::$to::$variant,)*
                $($(local::$from::$newer => phone::$to::$read,)*)?
            }
        }
    )*};
}

same! {
    worker_kind: TeamWorkerKind => CrewWorkerKind {
        Account Codex ClaudeCode Gemini Antigravity Custom Cli
    }
    worker_state: CrewWorkerState => CrewWorkerState { Ready Working Resting Unavailable }
    problem: CrewProblem => CrewProblem {
        SignedOut ProgramMissing VersionNotAllowed NeedsAuthorization CannotStart;
        OrgSettings as CannotStart
    }
    problem_as_is: CrewProblem => CrewProblem {
        SignedOut ProgramMissing VersionNotAllowed NeedsAuthorization CannotStart OrgSettings
    }
    quota_window: TeamQuotaWindow => CrewQuotaWindow { FiveHour Weekly }
    quota_source: TeamQuotaSource => CrewQuotaSource { ClaudeCode CodexRecords AgentCommand Vendor }
    icon: TeamRoleIcon => CrewIcon {
        Lead Research Product Architecture Design Code Review Test Debug Acceptance Operations
        Docs Security Performance Data Translate Writing Marketing
    }
    color: TeamColor => CrewColor {
        Slate Red Orange Amber Green Teal Blue Indigo Violet Pink
    }
    // A plugin is neither the person nor 駕駛員: phones have no word for it yet.
    actor: TeamActor => CrewActor { User Lead; Plugin as Unknown }
    goal_state: CrewGoalState => CrewGoalState { Starting Running Idle Waiting }
    goal_wait: CrewGoalWaitReason => CrewGoalWaitReason {
        NoLead SeatsFull Resting SignedOut NeedsAuthorization Held FolderNotShared ClaudeNotReady
        Unavailable Paused Memory Chats
    }
    goal_wait_why: CrewGoalWaitWhy => CrewGoalWaitWhy {
        TrustPrompt CodeMode TimedOut Gone WiderFolder NotTheProjects NotShared;
        RecordsNotMounted as Unknown
        RecordsAccountStopped as Unknown
        RecordNotFound as Unknown
    }
    goal_delay: CrewGoalDelayReason => CrewGoalDelayReason { Linux Claude Handover Compacting }
    handover: TeamHandoverCause => CrewHandoverCause {
        WeeklyLimit FiveHourLimit Failures SignInEnded MemberHeld MemberRemoved Unavailable
        Rerouted Escalated;
        RecordTooLarge as Unavailable
        StartedAnew as Unknown
        NearlyFull as Unknown
        RecordMissing as Unknown
        UsageLimit as Unavailable
    }
    handover_as_is: TeamHandoverCause => CrewHandoverCause {
        WeeklyLimit FiveHourLimit Failures SignInEnded MemberHeld MemberRemoved Unavailable
        Rerouted Escalated RecordTooLarge StartedAnew NearlyFull;
        RecordMissing as Unknown
        UsageLimit as Unavailable
    }
    landing_state: CrewLandingState => CrewLandingState { Open Landing Landed Blocked }
    landing_problem: CrewLandingProblem => CrewLandingProblem {
        Dirty BranchChanged Conflict AskFirst Git
    }
    task_state: CrewTaskState => CrewTaskState { Waiting Working Asking Stopped Done Closed }
    next: CrewNext => CrewNext { Itself Member Lead You Nobody }
    activity: CrewActivityKind => CrewActivityKind { Starting Thinking Command Tool Retrying }
    wait: CrewWaitReason => CrewWaitReason {
        Dependency Seat Resting Memory Capacity Paused Folder;
        Quota as Resting
        Chats as Seat
        Condition as Unknown
        HandIn as Dependency
    }
    wait_as_is: CrewWaitReason => CrewWaitReason {
        Dependency Seat Resting Memory Capacity Paused Folder Quota Chats Condition HandIn
    }
    shortage: CrewShortage => CrewShortage { Computer Linux Connections Files }
    question_to: CrewQuestionTo => CrewQuestionTo { Lead You }
    stop: CrewStopReason => CrewStopReason {
        Quiet Exited Error Refused CannotStart ByLead ByYou Update;
        ByPlugin as Unknown
    }
    outcome: CrewOutcome => CrewOutcome { Succeeded Failed }
    closed: CrewClosedHow => CrewClosedHow { Merged Accepted Kept Discarded }
    workspace: CrewWorkspace => CrewWorkspace { Own Goal }
    speaker: CrewSpeaker => CrewSpeaker { You Lead Member; Plugin as Unknown }
    history: CrewEventKind => CrewHistoryKind {
        Created Started Resumed Asked Answered Messaged Note Rested Retried Nudged Stopped
        Reported Moved Merged MergeConflict Closed Kept Forked HandedIn Returned Waits Approved
        Denied Woke SentBack
    }
    delivery: CrewDelivery => CrewDelivery { NextStep Interrupts TurnEnd Resumes WithStart }
    delivery_state: TeamDeliveryState => CrewDeliveryState { Queued Sent Delivered Failed }
    merge_result: CrewMergeResult => CrewMergeResult { Merged Nothing Conflict Refused HandedIn }
    lineup_state: TeamLineupState => CrewLineupState { Pending Applied Dismissed Superseded }
    transcript_speaker: TeamSpeaker => CrewTranscriptSpeaker {
        Leader User Helper Check Reviewer;
        Plugin as Unknown
    }
    output_stream: TeamOutputStream => CrewOutputStream { Stdout Stderr }
    todo: TeamTodoStatus => CrewTodoStatus { Pending InProgress Completed }
    question_kind: CrewQuestionKind => CrewQuestionKind {
        Permission Plan Terminal Command;
        Question as Permission
    }
    standing: CrewStanding => CrewReportStanding {
        Done Unverified WaitingExternal NeedsDecision Failed
    }
    verdict: CrewVerdict => CrewVerdict { Ready FixThenMerge }
    hand_in_state: CrewHandInState => CrewHandInState {
        Sending Queued Verifying Merged Rejected Withdrawn
    }
    watch_state: CrewWatchState => CrewWatchState { Pending Met Expired Cancelled }
    ask_kind: CrewAskKind => CrewAskKind { Question Report NewGoal }
    inbox_kind: CrewInboxKind => CrewInboxKind {
        Question Approval Ask Report Merge HandIn Lineup Folder SignIn Authorize OrgSettings
        LeadMenu ChatCard NewGoal Thread;
        Rule as Lineup
    }
    job_state: CrewJobState => CrewJobState { Running Exited Lost }
    diff_status: CrewDiffStatus => CrewDiffStatus {
        Added Modified Deleted Renamed Copied TypeChanged
    }
    worktree_state: CrewWorktreeState => CrewWorktreeState {
        Active Done HandIn Kept Merged Spare Unknown
    }
    day: CrewDay => CrewDay { Today Yesterday }
    urgency: CrewUrgency => CrewUrgency { High Normal Low }
    due_stage: CrewDueStage => CrewDueStage { Soon Overdue }
    task_result: CrewTaskResult => CrewTaskResult { Landed Unlanded Unmerged }
    flow_step: CrewFlowStep => CrewFlowStep { Start Lead You Queue Land }
    branch_state: CrewBranchState => CrewBranchState { Green Red }
    dashboard_status: CrewDashboardStatus => CrewDashboardStatus { Green Red }
    metric_better: CrewMetricBetter => CrewMetricBetter { Up Down }
    dashboard_problem: CrewDashboardProblemKind => CrewDashboardProblemKind {
        NotRun TimedOut Exited NotJson Metric TooMany Status
    }
    metric_fault: CrewMetricFault => CrewMetricFault { NotObject Key Repeated Value Better }
    post_kind: CrewPostKind => CrewPostKind { Question Answer Warning Claim Decision System }
    thread_state: CrewThreadState => CrewThreadState { Open Answered WithLead Decided Closed }
    pass_up: CrewPassUp => CrewPassUp {
        Named CannotAnswer Unanswered TooLong Withdrawn LeadOnly ByYou
    }
    poster_kind: CrewPosterKind => CrewPosterKind { Task Lead You System }
    post_stage: CrewPostStage => CrewPostStage { Pending Delivered Read Later Withdrawn }
    board_fact: CrewBoardFact => CrewBoardFact { Merged GoalMerged Landed Overlap Handoff Review }
    board_mode: CrewBoardMode => CrewBoardMode { On LeadOnly Off }
    verify_state: CrewVerifyState => CrewVerifyState {
        Pending Waiting Verifying Passed SentBack WithLead Skipped
    }
    verify_choice: CrewVerifyChoice => CrewVerifyChoice { Named Default }
    verify_skip: CrewVerifySkip => CrewVerifySkip { Declined Review NoBranch NoVerifier }
}

/// What a phone writes; its reading refused what this version does not know.
macro_rules! back {
    ($($name:ident: $from:ident => $to:ident { $($variant:ident)* })*) => {$(
        pub(crate) fn $name(word: phone::$from) -> Option<local::$to> {
            match word {
                $(phone::$from::$variant => Some(local::$to::$variant),)*
                phone::$from::Unknown => None,
            }
        }
    )*};
}

back! {
    icon_from: CrewIcon => TeamRoleIcon {
        Lead Research Product Architecture Design Code Review Test Debug Acceptance Operations
        Docs Security Performance Data Translate Writing Marketing
    }
    color_from: CrewColor => TeamColor {
        Slate Red Orange Amber Green Teal Blue Indigo Violet Pink
    }
    closed_from: CrewClosedHow => CrewClosedHow { Merged Accepted Kept Discarded }
    task_result_from: CrewTaskResult => CrewTaskResult { Landed Unlanded Unmerged }
    batch_from: CrewBatchAction => CrewBatchAction { Send Close Move Stop First Continue }
    day_from: CrewDay => CrewDay { Today Yesterday }
    post_kind_from: CrewPostKind => CrewPostKind { Question Answer Warning Claim Decision System }
    settle_from: CrewSettleTo => CrewSettleTo { Decided Closed Open Lead }
}

/// `None` for what a phone has no word for and knows by the stop's own words, which it is sent
/// as ever.
pub(crate) fn stop_cause(cause: local::CrewStopCause) -> Option<phone::CrewStopCause> {
    Some(match cause {
        local::CrewStopCause::OpenElsewhere => phone::CrewStopCause::OpenElsewhere,
        local::CrewStopCause::OrgSettings => phone::CrewStopCause::OrgSettings,
        local::CrewStopCause::ChatsFull => phone::CrewStopCause::ChatsFull,
        local::CrewStopCause::ContextFull => phone::CrewStopCause::ContextFull,
        local::CrewStopCause::DiskFull => phone::CrewStopCause::DiskFull,
        local::CrewStopCause::Network => phone::CrewStopCause::Network,
        local::CrewStopCause::SignedOut => phone::CrewStopCause::SignedOut,
        local::CrewStopCause::OpenFiles => phone::CrewStopCause::OpenFiles,
        local::CrewStopCause::RecordsNotMounted => phone::CrewStopCause::Unknown,
        local::CrewStopCause::DiskMoving | local::CrewStopCause::DiskMissing => return None,
    })
}

/// What the person does about a hand-in; 「不用等」 is the computer's `dont_wait`.
pub(crate) fn hand_in_step_from(step: phone::CrewHandInStep) -> Option<local::CrewHandInStep> {
    Some(match step {
        phone::CrewHandInStep::Withdraw => local::CrewHandInStep::Withdraw,
        phone::CrewHandInStep::Release => local::CrewHandInStep::DontWait,
        phone::CrewHandInStep::MarkMerged => local::CrewHandInStep::MarkMerged,
        phone::CrewHandInStep::MarkRejected => local::CrewHandInStep::MarkRejected,
        phone::CrewHandInStep::Unknown => return None,
    })
}

pub(crate) fn engine(engine: local::ClaudeEngine) -> cm_chat_proto::EngineId {
    engine.into()
}

pub(crate) fn engine_from(engine: cm_chat_proto::EngineId) -> Option<local::ClaudeEngine> {
    match engine {
        cm_chat_proto::EngineId::Cli => Some(local::ClaudeEngine::Cli),
        cm_chat_proto::EngineId::Desktop => Some(local::ClaudeEngine::Desktop),
        cm_chat_proto::EngineId::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::*;

    /// The wire words are the same on both sides.
    fn spells<L: Serialize, P: Serialize>(local: L, phone: P) {
        assert_eq!(
            serde_json::to_value(local).unwrap(),
            serde_json::to_value(phone).unwrap()
        );
    }

    #[test]
    fn a_word_is_spelled_as_the_computer_spells_it() {
        for word in phone::CrewIcon::ALL {
            spells(icon_from(*word).unwrap(), icon(icon_from(*word).unwrap()));
            spells(icon_from(*word).unwrap(), *word);
        }
        for word in phone::CrewColor::ALL {
            spells(color_from(*word).unwrap(), *word);
        }
        for word in phone::CrewClosedHow::ALL {
            spells(closed_from(*word).unwrap(), *word);
        }
        spells(
            local::CrewGoalWaitReason::FolderNotShared,
            goal_wait(local::CrewGoalWaitReason::FolderNotShared),
        );
        spells(
            local::CrewGoalWaitWhy::NotTheProjects,
            goal_wait_why(local::CrewGoalWaitWhy::NotTheProjects),
        );
        spells(
            local::CrewProblem::VersionNotAllowed,
            problem(local::CrewProblem::VersionNotAllowed),
        );
        spells(
            local::CrewEventKind::MergeConflict,
            history(local::CrewEventKind::MergeConflict),
        );
        spells(
            local::CrewDelivery::TurnEnd,
            delivery(local::CrewDelivery::TurnEnd),
        );
        spells(
            local::TeamHandoverCause::FiveHourLimit,
            handover(local::TeamHandoverCause::FiveHourLimit),
        );
        spells(
            local::TeamTodoStatus::InProgress,
            todo(local::TeamTodoStatus::InProgress),
        );
        spells(
            local::ClaudeEngine::Desktop,
            engine(local::ClaudeEngine::Desktop),
        );
    }

    /// Phones have a word for a limit of each window, and none for one of neither.
    #[test]
    fn a_lead_at_a_limit_of_no_window_reads_as_one_that_cannot_be_used() {
        for read in [handover, handover_as_is] {
            assert_eq!(
                read(local::TeamHandoverCause::UsageLimit),
                phone::CrewHandoverCause::Unavailable
            );
        }
    }
}
