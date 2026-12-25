//! The contract a phone and its computer follow inside a [`Channel`](crate::Channel): the methods
//! a phone calls to remote-control the chat conversations and 協作 on the computer, the events it
//! follows, and what both carry. Nothing here reaches past them: no method carries a path to
//! read, a command to run or any setting of the computer. A conversation's terminal is the one
//! place a phone sees and types raw bytes, only when the computer gave it the terminal
//! (`chatTerminal`, third version), and only as keys by name and text pasted whole.
//!
//! Bodies are UTF-8 JSON in camelCase, as in `cm-chat-proto`, whose types they carry wherever the
//! chat contract has one. A request or a response is at most [`limits::MAX_BODY_BYTES`]; whatever
//! can be longer comes in pages.
//!
//! # Versions
//!
//! The channel agrees on [`API_VERSION`]; the chat contract keeps its own, which `computer.get`
//! exchanges. Within a version:
//!
//! - What the computer sends (responses, events, errors) reads on an older phone: unknown fields
//!   are ignored, every enum that may grow falls back to `Unknown`, and an error this version
//!   cannot read keeps its category ([`ApiError::Unrecognized`]).
//! - What a phone sends is read strictly on the computer: an unknown field, kind or value is
//!   refused. The one exception is `computer.get`, which is how two versions first meet.
//! - A phone calls only the methods [`ComputerInfo::methods`] lists; it never tries one to see.
//!
//! # Events
//!
//! Subscription 0 ([`SESSION_STREAM`]) carries [`SessionEvent`]s from the session's start;
//! `computer.watch`, `accounts.watch`, `crew.watch`, `list.watch`, `chat.watchPanel`,
//! `crew.followTask`, `chat.open` and `chatTerminal.open` each answer with a subscription and the
//! sequence number of its next event. Sequence numbers count up by one from 1. When
//! [`Subscriptions`](crate::Subscriptions) reports a gap, the phone sends the request that
//! opened the stream again, which answers with the same subscription, a fresh starting point and
//! the sequence to follow from: `computer.watch` (then `computer.get` and `chat.list` again), or
//! `chat.open` with the epoch and the last `seq` it applied as `after`. A gap in the session
//! stream needs nothing: its events stand on their own. [`PhoneClient`] does all of this.

mod accounts;
mod avatar;
mod capability;
mod chat;
mod client;
mod codec;
mod codex;
mod command;
mod computer;
mod conversation;
mod crew;
mod dispatch;
mod error;
mod event;
mod followed;
mod granted;
mod lenient;
pub mod limits;
mod list;
mod method;
mod needs;
mod notification;
mod options;
mod quota;
mod rate;
mod seen;
mod streams;
mod terminal;
mod upload;
mod uploads;
mod validate;

use crate::version::ProtocolVersions;

pub use accounts::{
    AccountDetail, AccountFault, AccountIdentity, AccountProxy, AccountResources, AccountRun,
    AccountSeat, AccountSignIn, AccountStop, AccountSummary, AccountWork, AccountsEvent,
    AccountsOverview, ComputerSummary, ComputerTask, GetAccountDetail, GetOverview, ProxyState,
    SeatRenewal, StartStep, StopAccount, StopSeen, UnwatchAccounts, WatchAccounts, mask_email,
};
pub use avatar::{AccountAvatar, AccountAvatarQuery, AvatarPicture};
pub use capability::{PhoneCapabilities, PhoneCapability};
pub use client::{CallError, ClientError, Delivery, PhoneClient, Reply};
pub use codec::{DecodeError, EncodeError};
pub use codex::{AccountCodex, CodexStanding};
pub use command::PhoneCommand;
pub use computer::{
    Account, AccountState, ChatStartBlock, ComputerInfo, ComputerPlatform, GetComputer,
    PhoneFeature, StartAccount, WatchComputer,
};
pub use conversation::{
    ChatResumed, ChatWatch, Done, Folder, FolderList, Forget, ListFolders, ResumeConversation,
    StartConversation, Visible,
};
pub use crew::{
    AddCrewMember, AnswerCrewAsk, AnswerCrewTask, ApplyCrewLineup, ApproveCrewCommand,
    BeginCrewImage, CREW_STANDARD_TIER, CancelCrewWatch, CleanCrewOldWorktrees, CloseCrewTask,
    CreateCrewProject, CrewActivity, CrewActivityKind, CrewActor, CrewAgent, CrewAgents,
    CrewAgentsQuery, CrewAsk, CrewAskKind, CrewAvatar, CrewBatch, CrewBatchAction,
    CrewBatchOutcome, CrewBatchResult, CrewBuildSlots, CrewCapacity, CrewChange, CrewChangedFile,
    CrewChanges, CrewChoices, CrewChoicesQuery, CrewClosed, CrewClosedHow, CrewColor,
    CrewCommandText, CrewCondition, CrewCounts, CrewCrop, CrewDay, CrewDelivery, CrewDeliveryState,
    CrewDiffFile, CrewDiffHunk, CrewDiffStatus, CrewDigest, CrewDigestEntry, CrewDigestQuery,
    CrewDigestQuota, CrewEngineChoice, CrewFolder, CrewFolders, CrewFollowing, CrewGoal,
    CrewGoalDelay, CrewGoalDelayReason, CrewGoalNeed, CrewGoalPage, CrewGoalState,
    CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewGoalsQuery, CrewHandIn,
    CrewHandInState, CrewHandInStep, CrewHandbook, CrewHandoverCause, CrewHistoryEntry,
    CrewHistoryKind, CrewHostUsage, CrewIcon, CrewImageAdded, CrewImageFor, CrewInbox,
    CrewInboxItem, CrewInboxKind, CrewJob, CrewJobState, CrewJobs, CrewJobsQuery, CrewLanding,
    CrewLandingProblem, CrewLandingState, CrewLeadChange, CrewLineup, CrewLineupCard,
    CrewLineupState, CrewLineups, CrewLineupsQuery, CrewMachine, CrewMachineEntry, CrewMachines,
    CrewMachinesQuery, CrewMember, CrewMemberDraft, CrewMemberImageQuery, CrewMerge,
    CrewMergeResult, CrewMerges, CrewModelChoice, CrewNext, CrewOldWorktree, CrewOldWorktrees,
    CrewOldWorktreesQuery, CrewOutcome, CrewOutputStream, CrewOverview, CrewPause, CrewProblem,
    CrewProject, CrewQuestion, CrewQuestionKind, CrewQuestionTo, CrewQuota, CrewQuotaSource,
    CrewQuotaWindow, CrewRecordSize, CrewRefusal, CrewReportCard, CrewReportStanding, CrewReview,
    CrewReviewComment, CrewReviewComments, CrewReviewCommentsQuery, CrewRunsWith, CrewSent,
    CrewShortage, CrewSlotUse, CrewSpeaker, CrewStanding, CrewStop, CrewStopCause, CrewStopReason,
    CrewTask, CrewTaskDetail, CrewTaskDiff, CrewTaskDiffQuery, CrewTaskEvents, CrewTaskNotes,
    CrewTaskPage, CrewTaskState, CrewTaskTextQuery, CrewTasksQuery, CrewText, CrewTextOf,
    CrewTierChoice, CrewTodo, CrewTodoStatus, CrewTranscript, CrewTranscriptEvent,
    CrewTranscriptItem, CrewTranscriptQuery, CrewTranscriptSpeaker, CrewVariant, CrewVerdict,
    CrewWait, CrewWaitReason, CrewWaitingMessage, CrewWatch, CrewWatchState, CrewWatches,
    CrewWatchesQuery, CrewWiderFolder, CrewWorker, CrewWorkerKind, CrewWorkerName, CrewWorkerRef,
    CrewWorkerState, CrewWorkflow, CrewWorkspace, CrewWorktree, CrewWorktreeState, CrewWorktrees,
    CrewWorktreesQuery, DeleteCrewProject, DismissCrewAsk, DismissCrewLineup, EndCrewRest,
    FinishCrewImage, FollowCrewTask, ForOlderPhone, ForkCrewTask, GetCrewGoal, GetCrewHandbook,
    GetCrewHostUsage, GetCrewInbox, GetCrewOverview, GetCrewTask, GiveCrewFolder, HandInCrewTask,
    HoldCrewMember, LandCrewGoal, ListCrewFolders, MergeCrewTasks, MoveCrewMember, MoveCrewTask,
    NewCrewCapacity, NewCrewMember, OpenCrewGoal, OpenCrewGoalAnew, PauseCrew, RemoveCrewMember,
    RemoveCrewWorktree, ResumeCrew, SendBackCrewReview, SendCrewGoal, SendCrewTask,
    SetCrewAgentChoice, SetCrewHandbook, SetCrewMemberImage, StartCrewGoal, StopCrewGoal,
    StopCrewJob, StopCrewTask, UnfollowCrewTask, UnwatchCrew, UpdateCrewGoal, UpdateCrewMember,
    UpdateCrewProject, WatchCrew, mark_hidden,
};
// What the computer's third phone version added to 協作 (`crew3`).
pub use crew::{
    CrewAdvice, CrewBranchHealth, CrewBranchState, CrewChatSeats, CrewDashboard,
    CrewDashboardProblem, CrewDashboardProblemKind, CrewDashboardQuery, CrewDashboardStatus,
    CrewDecision, CrewDecisions, CrewDecisionsQuery, CrewDisk, CrewDueReminder, CrewDueStage,
    CrewFamilyRest, CrewFlow, CrewFlowStage, CrewFlowStep, CrewHandover, CrewHandoverAnswer,
    CrewHandoverMerge, CrewHandoverNote, CrewHandoverPlan, CrewMetric, CrewMetricBetter,
    CrewMetricDay, CrewMetricFault, CrewPassedOn, CrewTaskResult, CrewUrgency, ForCrew2Phone,
    GetCrewFlow, GetCrewHandover,
};
// The board (`crew4`).
pub use crew::{
    CrewBoard, CrewBoardBudget, CrewBoardChange, CrewBoardFact, CrewBoardFilter, CrewBoardMode,
    CrewBoardQuery, CrewPassUp, CrewPost, CrewPostFact, CrewPostKind, CrewPostStage, CrewPostTo,
    CrewPoster, CrewPosterKind, CrewSettleTo, CrewTaskBoard, CrewThread, CrewThreadState,
    CrewVerification, CrewVerifyChoice, CrewVerifySkip, CrewVerifyState, GetCrewThread,
    PostCrewBoard, SettleCrewThread, WakeCrewThread,
};
pub use dispatch::{CapabilitiesApplied, Computer, Dispatcher};
pub use error::{ApiError, BusyReason, Missing, OpenPlace};
pub use event::{
    ApiEvent, ComputerEvent, PartingReason, SESSION_STREAM, SessionEvent, StreamKind, Watching,
};
pub use list::rules as list_rules;
pub use list::{
    AccountList, ChatDeleted, DeleteChat, GetList, ListChange, ListChanges, ListChat, ListOrigin,
    ListPath, ListPathQuery, ListProject, ListRows, ListRowsQuery, ListSource, ListSummary,
    ListTask, ListTaskKind, ListTitleFrom, MoveProject, PinChat, ProjectMove, RenameChat,
    ResetProjectOrder, StartInProject, UnwatchList, WatchList,
};
pub use method::{ApiRequest, ApiResponse, Call, Method};
pub use needs::{
    action_capabilities, answer_capabilities, capabilities_in_mode, check_in_mode,
    check_start_mode, mode_needs_answer, mode_needs_full_access, resume_mode,
};
pub use notification::{NotificationKind, NotificationPrefs};
pub use options::{AccountOptions, AccountOptionsQuery, ModeChoice};
pub use quota::{
    AccountQuota, CODEX_FIVE_HOUR, CODEX_OTHER, CODEX_WEEKLY, CODEX_WORKSPACE, MAX_QUOTA_KIND_LEN,
    MAX_QUOTA_WINDOWS, NEARLY_FULL_FIVE_HOUR_PERCENT, NEARLY_FULL_WEEKLY_PERCENT, QuotaSpan,
    QuotaState, QuotaWindow, is_quota_kind, quota_model,
};
pub use rate::{RateClass, RateLimits};
pub use seen::SeenDigest;
pub use streams::{EndedTerminal, Streams};
pub use terminal::{
    CHAT_TERMINAL, CHAT_TERMINAL_FIT, CloseChatTerminal, NOT_HOSTED, OpenChatTerminal,
    PressTerminalKeys, ReleaseChatTerminal, ResyncChatTerminal, SendToTerminal, SizeChatTerminal,
    TerminalEndReason, TerminalEvent, TerminalKey, TerminalOpened, TerminalOpening, TerminalOwner,
    TerminalSize,
};
pub use upload::{
    BeginImage, CancelImage, FinishImage, ImagePart, ImageParts, ImageUpload, OutgoingCrewImage,
    OutgoingImage, PartReceived, UploadedCrewImage, UploadedImage, running_hash,
};
pub use uploads::Uploads;

pub use chat::{
    BranchChat, BranchDraft, BranchKind, ChangeChatSetting, ChatBranched, ChatFiles,
    ChatFilesQuery, ChatPanel, ChatSettingAction, EndChat, GetChatPanel, ListWorktrees,
    NewWorktree, PanelAnnouncements, PanelCardInput, PanelChanges, PanelCommand, PanelContext,
    PanelContextCategory, PanelEngine, PanelMcpServer, PanelMcpSource, PanelMcpStatus, PanelModes,
    PanelOutcome, PanelOutcomeResult, PanelPart, PanelPlanItem, PanelPlanStatus, PanelRateLimit,
    PanelRefreshPart, PanelTask, PanelTaskKind, PanelTaskState, PanelTier, PanelUltracode,
    PanelUsage, RefreshChatPanel, RemoveWorktree, SlashRoute, StopChatTask, TOOL_IMAGE_PREFIX,
    TaskOutputPage, TaskOutputQuery, ToolDetailPage, ToolDetailQuery, UnwatchChatPanel,
    WatchChatPanel, WorktreeBase, WorktreeEntry, WorktreeList, WorktreeMerge, WorktreeRemoval,
    WorktreeStatus, WorktreeStatusQuery, parse_tool_image_id, tool_image_id,
};
pub use dispatch::NOT_YET;
pub use granted::Granted;

/// The version of this contract, which the channel's version agreement settles.
pub const API_VERSION: u16 = 1;

/// The versions to open a [`Channel`](crate::Channel) with.
pub fn protocol_versions() -> ProtocolVersions {
    ProtocolVersions::new(&[API_VERSION]).expect("a single version other than 0 is a valid list")
}
