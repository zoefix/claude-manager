//! IPC framing, methods, events, and error codes shared by the daemon and its clients.
//!
//! A connection starts with a handshake ([`ClientHello`] / [`ServerHello`]). After that it is
//! either a request connection ([`Request`], [`Response`], and [`Event`]s once subscribed) or,
//! when its first request is a [`method::Streaming`] method, a stream ([`StreamEvent`],
//! [`StreamCommand`], and raw DATA frames).

mod account_archive;
mod auth;
mod avatar;
mod backup;
mod browser;
mod browser_local_service;
pub mod catalog;
pub mod chat;
pub mod chat_desktop;
mod chat_host;
pub mod chat_tasks;
mod claude_choices;
mod claude_launch;
mod components;
mod conversation_index;
mod conversations;
mod crew;
mod crew_agents;
mod crew_asks;
mod crew_board;
mod crew_dashboard;
mod crew_diff;
mod crew_disks;
mod crew_flow;
mod crew_handin;
mod crew_handover;
mod crew_jobs;
mod crew_lineup;
mod crew_overview;
mod crew_report;
mod crew_tasks;
mod crew_waits;
mod delivery;
mod desktop_app;
mod disk;
mod doctor;
mod engine;
mod error;
mod event;
mod feedback;
mod frame;
mod guard;
mod handshake;
mod instructions;
mod login;
mod mcp;
mod message;
pub mod method;
mod params;
mod port_forward;
mod proxy;
mod remote;
mod share_page;
mod shortcuts;
mod ssh_access;
mod ssh_server;
mod status;
mod stream;
mod team;
mod team_live;
mod team_notify;
mod team_orders;
mod team_questions;
mod team_quota;
mod teams;
mod teams_goals;
mod teams_integration;
mod teams_lineup;
mod teams_pause;
mod traffic;
mod update;
mod usage;
mod view;
mod wallpaper;
mod web_sign_in;

pub use account_archive::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveProgress, AccountArchiveSummary,
    ArchiveOperation, ArchiveOperationTarget, ArchiveStage, BrowserLeftOut, CreateAccountArchive,
    OpenAccountArchive,
};
pub use auth::{
    Announcement, AnnouncementLevel, AuthPurpose, AuthState, AuthStatus, AuthUser, RegisterAccount,
    SendAuthCode, ServerInfo, SetAvatar, SignIn, SignInEndReason, SignInEnded, SignInOptions,
    UpdateProfile,
};
pub use avatar::{
    AVATAR_SIZE, AvatarCrop, InstanceAvatar, MAX_AVATAR_INPUT_BYTES, SetInstanceAvatar,
};
pub use backup::{
    BackupAccount, BackupCreated, BackupSummary, CreateBackup, OpenBackup, RestoreReport,
    RestoredAccount, RestoredFolder, RestoredFolderState, RestoredProxy,
};
pub use browser::{BrowserState, BrowserStatus, BrowserUnavailableReason, OpenBrowser};
pub use browser_local_service::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
pub use chat::ClaudeEngine;
pub use chat::{
    ChatWatchEvent, ChatWatching, DesktopViewer, MAX_WINDOW_CHARS, ViewerPlace, WatchChat,
};
pub use chat_desktop::{
    ASK_TIMEOUT, AddChatFile, AskChat, ChatAskAnswer, ChatDesktopQuery, ChatFileAdded,
    ChatQuestion, CopySessionMode, MAX_ASK_ANSWER_BYTES, MAX_ASKS_PER_CHAT, MAX_CHAT_FILE_BYTES,
    WORKTREE_REMOVE_TIMEOUT,
};
pub use chat_host::{
    AttachChatHost, AttachTerminal, ChatHost, ChatHostAttached, ChatHostDetachReason,
    ChatHostEndedBy, ChatHostImage, ChatHostImageAdded, ChatHostImageTarget, ChatHostPhone,
    ChatHostQuery, ChatHostRecovery, ChatHostReplay, ChatHostRole, ChatHostRoleState,
    ChatHostRoleStatus, ChatHostSlot, ChatHostState, ChatHostTarget, ChatRecord, ChatRecoveryCause,
    ChatRecoveryState, MAX_CHAT_HOST_IMAGE_BYTES, MAX_CHAT_HOST_IMAGES, MAX_CHAT_HOSTS,
    MAX_CHAT_IMAGE_BYTES, MAX_CHAT_IMAGES_BYTES, MAX_CHAT_RECORD_BYTES, MAX_CHAT_RECORD_DEPTH,
    NewChatHost, PutChatHostImage, UpdateChatHost,
};
pub use chat_tasks::{ChatRunningTasks, RUNNING_TASKS_EVERY, RunningTasksQuery};
pub use claude_choices::{CLAUDE_EFFORTS, CLAUDE_MODELS, is_claude_effort, is_claude_model};
pub use claude_launch::{ClaudeExtensionStatus, ClaudeLaunchOption, ClaudeLaunchVariable};
pub use cm_model::DesktopApp;
pub use components::{
    ComponentId, ComponentInfo, ComponentState, ComponentTarget, InstallComponent,
};
pub use conversation_index::{
    ArrangeProjects, ConversationIndex, ConversationIndexChanged, ConversationIndexSource,
    ConversationStart, IndexedConversation, IndexedProject, LinkConversation,
    MAX_ARRANGED_PROJECTS, MAX_INDEXED_CONVERSATIONS, MAX_PROJECT_PATH,
};
pub use conversations::{
    ConversationDeleted, ConversationLabel, ConversationLabels, ConversationOrigin,
    ConversationOriginsQuery, ConversationSyncProblem, ConversationSyncState,
    ConversationSyncStatus, ConversationTarget, DeleteConversation, MAX_CONVERSATION_TITLE,
    MAX_ORIGIN_QUERY, OpenConversation, PinConversation, RenameConversation,
};
pub use crew::CrewFamilyRest;
pub use crew::{
    AddCrewMember, CrewCapacity, CrewCounts, CrewGoal, CrewGoalDelay, CrewGoalDelayReason,
    CrewGoalState, CrewGoalTarget, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting,
    CrewHandbook, CrewLanding, CrewLandingProblem, CrewLandingState, CrewMember, CrewMemberTarget,
    CrewProblem, CrewProject, CrewProjectTarget, CrewRecordSize, CrewWaitingMessage, CrewWorker,
    CrewWorkerSignIn, CrewWorkerState, DEFAULT_CREW_OPEN_GOALS, GiveCrewFolder, HoldCrewMember,
    MAX_CREW_CAPACITIES, MAX_CREW_FOLDERS, MAX_CREW_HANDBOOK_BYTES, MAX_CREW_MEMBERS,
    MAX_CREW_NAME_CHARS, MAX_CREW_NOTE_CHARS, MAX_CREW_OPEN_GOALS, MAX_CREW_PROJECTS,
    MAX_CREW_SEATS, MAX_CREW_WAITING_CHARS, MoveCrewMember, NewCrewMember, NewCrewProject,
    OpenCrewGoal, SendCrewGoal, SetCrewHandbook, SetCrewMemberImage, StartCrewGoal, UpdateCrewGoal,
    UpdateCrewMember, UpdateCrewProject, is_crew_member_id, is_crew_project_id,
};
pub use crew_agents::{
    CrewAgent, CrewAgentState, CrewAgents, MAX_CREW_AGENT_ITEMS, MAX_CREW_AGENT_TITLE_CHARS,
};
pub use crew_asks::{
    AnswerCrewAsk, ApproveCrewCommand, CrewAsk, CrewAskKind, CrewAskTarget, CrewDecision,
    CrewDecisionPage, CrewDecisionsQuery, CrewDueReminder, CrewDueStage, CrewUrgency,
    MAX_CREW_ASK_CHARS, MAX_CREW_ASK_DUE_MINUTES, MAX_CREW_ASK_OPTIONS, MAX_CREW_ASKS,
    MAX_CREW_COMMAND_SUMMARY_CHARS, MAX_CREW_DECISION_PAGE, MAX_CREW_FOLDER_CHARS,
    MAX_CREW_MEMBER_COMMANDS, MAX_CREW_OPTION_CHARS, MAX_CREW_READ_FOLDERS,
    MIN_CREW_ASK_DUE_MINUTES, MIN_CREW_ASK_OPTIONS,
};
pub use crew_board::{
    CREW_BOARD_TURNS_PER_HOUR, CrewBoard, CrewBoardBudget, CrewBoardChange, CrewBoardFact,
    CrewBoardFilter, CrewBoardMode, CrewBoardQuery, CrewPassUp, CrewPost, CrewPostFact,
    CrewPostKind, CrewPostStage, CrewPostTo, CrewPoster, CrewPosterKind, CrewSettleTo,
    CrewTaskBoard, CrewThread, CrewThreadState, CrewThreadTarget, CrewVerification,
    CrewVerifyChoice, CrewVerifySkip, CrewVerifyState, DEFAULT_CREW_BOARD_IGNORED,
    MAX_CREW_BOARD_IGNORED, MAX_CREW_BOARD_PAGE, MAX_CREW_BOARD_POSTS, MAX_CREW_OPEN_QUESTIONS,
    MAX_CREW_POST_CHARS, MAX_CREW_POST_NAMED, MAX_CREW_POST_PATHS, MAX_CREW_POST_RECIPIENTS,
    MAX_CREW_POSTS_PER_HOUR, MAX_CREW_THREAD_MEMBER_POSTS, PostCrewBoard, SettleCrewThread,
};
pub use crew_dashboard::{
    CREW_METRIC_DAYS, CrewDashboard, CrewDashboardProblem, CrewDashboardProblemKind,
    CrewDashboardQuery, CrewDashboardStatus, CrewMetric, CrewMetricBetter, CrewMetricDay,
    CrewMetricFault, MAX_CREW_DASHBOARD_PROBLEMS, MAX_CREW_METRIC_KEY_CHARS,
    MAX_CREW_METRIC_LABEL_CHARS, MAX_CREW_METRIC_UNIT_CHARS, MAX_CREW_METRICS,
};
pub use crew_diff::{
    CrewDiffFile, CrewDiffHunk, CrewDiffStatus, CrewTaskDiff, CrewTaskDiffQuery,
    MAX_CREW_DIFF_FILES, MAX_CREW_DIFF_LINE_CHARS, MAX_CREW_DIFF_LINES,
};
pub use crew_disks::{CrewDisk, MAX_CREW_DISKS};
pub use crew_flow::{CrewBranchHealth, CrewBranchState, CrewFlow, CrewFlowStage, CrewFlowStep};
pub use crew_handin::{
    ChangeCrewHandIn, CrewHandIn, CrewHandInCommands, CrewHandInState, CrewHandInStep,
    CrewWorktreeEntry, CrewWorktreeState, CrewWorktrees, MAX_CREW_COMMAND_CHARS,
    MAX_CREW_HAND_IN_REASON_CHARS, MAX_CREW_SPARE_WORKTREES, MAX_CREW_WORKTREES,
    RemoveCrewWorktree,
};
pub use crew_handover::{
    CrewHandover, CrewHandoverAnswer, CrewHandoverMerge, CrewHandoverNote, CrewHandoverPlan,
    MAX_CREW_HANDOVER_NOTE_BYTES, MAX_CREW_HANDOVER_NOTES,
};
pub use crew_jobs::{
    CrewBuildSlots, CrewChatSeats, CrewJob, CrewJobState, CrewJobTarget, CrewMachine,
    CrewMachineEntry, CrewMachines, CrewSlotUse, MAX_CREW_JOB_COMMAND_CHARS,
    MAX_CREW_JOB_TAIL_BYTES, MAX_CREW_JOBS, MAX_CREW_MACHINES,
};
pub use crew_lineup::{
    ApplyCrewLineup, CrewLineup, CrewLineupCard, CrewLineupQuery, CrewLineupTarget,
    MAX_CREW_LINEUP, MAX_CREW_LINEUP_CHARS,
};
pub use crew_overview::{
    CrewBatch, CrewBatchAction, CrewBatchOutcome, CrewDay, CrewDigest, CrewDigestEntry,
    CrewDigestQuery, CrewDigestQuota, CrewInbox, CrewInboxItem, CrewInboxKind, CrewToolCall,
    CrewVariant, ForkCrewTask, MAX_CREW_BATCH, MAX_CREW_DIGEST_ENTRIES, MAX_CREW_HANDBOOK_SECTIONS,
    MAX_CREW_INBOX, MAX_CREW_SCOPE, MAX_CREW_SCOPE_CHARS, MAX_CREW_SECTION_BYTES,
    MAX_CREW_TEMPLATE_CHARS, MAX_CREW_TEMPLATE_PARTS, MAX_CREW_VARIANTS, MAX_CREW_WARNINGS,
    MIN_CREW_VARIANTS,
};
pub use crew_report::{
    CrewReportCard, CrewReview, CrewReviewComment, CrewStanding, CrewVerdict,
    MAX_CREW_COMMENT_CHARS, MAX_CREW_CONCLUSION_CHARS, MAX_CREW_EVIDENCE, MAX_CREW_EVIDENCE_CHARS,
    MAX_CREW_REPORT_LINE_CHARS, MAX_CREW_REVIEW_COMMENTS, MAX_CREW_REVIEW_ROUNDS,
    SendBackCrewReview,
};
pub use crew_tasks::CrewTaskResult;
pub use crew_tasks::{
    AnswerCrewTask, CloseCrewTask, CrewActivity, CrewActivityKind, CrewAdvice, CrewChanges,
    CrewClosed, CrewClosedHow, CrewDelivery, CrewEvent, CrewEventKind, CrewMerge, CrewMergeResult,
    CrewNext, CrewOldWorktree, CrewOldWorktrees, CrewOutcome, CrewPassedOn, CrewQuestion,
    CrewQuestionKind, CrewQuestionTo, CrewSent, CrewShortage, CrewSpeaker, CrewStop, CrewStopCause,
    CrewStopReason, CrewTask, CrewTaskDetail, CrewTaskPage, CrewTaskState, CrewTaskTarget,
    CrewTasksQuery, CrewWait, CrewWaitReason, CrewWiderFolder, CrewWorkspace,
    MAX_CREW_MESSAGE_BYTES, MAX_CREW_REPORT_CHARS, MAX_CREW_SPEC_BYTES, MAX_CREW_START,
    MAX_CREW_TASK_PAGE, MAX_CREW_TITLE_CHARS, MergeCrewTasks, MoveCrewTask, SendCrewTask,
    is_crew_task_id,
};
pub use crew_waits::{
    CrewCondition, CrewWatch, CrewWatchState, CrewWatchTarget, DEFAULT_CREW_WATCH_HOURS,
    MAX_CREW_WATCH_FILES, MAX_CREW_WATCH_HOURS, MAX_CREW_WATCH_NOTE_CHARS,
    MAX_CREW_WATCH_TEXT_CHARS, MAX_CREW_WATCHES,
};
pub use delivery::{DeliveryState, DeliveryUpdate};
pub use desktop_app::{
    DesktopAppOpened, DesktopInstallProgress, DesktopWanted, GuestBrowserState, OpenDesktopApp,
};
pub use disk::{AccountDiskUsage, DiskUsage};
pub use doctor::{Check, CheckId, CheckOutcome, CheckStatus};
pub use engine::{
    AuthorizeEngine, ClaudeEngineStanding, ClaudeEngineState, ClaudeEngines, EngineAuthorization,
    EngineAuthorizationState, EngineAuthorizationTarget, MAX_ENGINE_CODE_CHARS, SignOutEngine,
    SubmitEngineCode, is_authorization_id,
};
pub use error::{ApiError, ErrorCode};
pub use event::{Event, Notice, NoticeCode, Progress, Removed, SessionClosed, StatusChanged};
pub use feedback::{
    AddFeedbackImage, ClaudeFeedback, ClaudeFeedbackImage, ClaudeFeedbackSummary,
    ClaudeFeedbackTarget, FeedbackDraft, FeedbackImage, FeedbackImageTarget, FeedbackItem,
    FeedbackItemKind, FeedbackKind, FeedbackLimits, FeedbackPhase, FeedbackProgress,
    FeedbackReceipt, FeedbackTarget, MAX_FEEDBACK_DESCRIPTION, MAX_FEEDBACK_SUMMARY,
    MAX_FEEDBACK_TITLE, PrepareFeedback, SubmitFeedback,
};
pub use frame::{Frame, FrameCodec, FrameError, MAX_FRAME_LEN};
pub use guard::{GuardItem, GuardItemKind, GuardItemState, GuardTarget};
pub use handshake::{
    ClientHello, ClientKind, HANDSHAKE_TIMEOUT, Hello, Mismatch, PROTOCOL_VERSION, ServerHello,
    Welcome,
};
pub use instructions::{ClaudeInstructions, SetClaudeInstructions};
pub use login::{LoginFinished, LoginOutcome, LoginRequest, LoginTarget};
pub use mcp::{
    HostCheckProblem, HostControlStatus, McpRoute, McpServer, McpServerTarget, McpServers,
    McpSource, McpTransport, McpVmScope, NewMcpServer, NewMcpTransport, SetMcpEnabled,
};
pub use message::{Request, Response, ResponseBody, ServerMessage};
pub use params::{
    AddFolder, CheckFolder, ClaudeVersionChange, CredentialsChange, DeleteInstance, FolderTarget,
    InstancePatch, InstanceTarget, NewInstance, NewProxy, PreferencesPatch, ProxyLocationChange,
    ProxyPatch, ProxyTarget, ResourcesPatch, SetFolderAccess, ShutdownParams, StartInstance,
    StopAll, StopInstance, SubscribeParams, TaskLimitChange, TerminalPatch, UpdateInstance,
    UpdateProxy,
};
pub use params::{RESET_CONFIRMATION, ResetParams, SetFolderReadOnly};
pub use port_forward::{
    NewPortForward, PortForward, PortForwardState, PortForwardTarget, PortInterface,
    UpdatePortForward,
};
pub use proxy::{
    DraftProxy, ProxyCheck, ProxyHealth, ProxyHealthChanged, ProxyLink, ProxyLinkPreview,
    ProxyLocation,
};
pub use remote::{
    AnswerPairing, MAX_PAIRED_PHONES, MAX_PHONE_APP_VERSION_BYTES, MAX_PHONE_NAME_BYTES,
    MAX_PHONE_NOTICES, MAX_REMOTE_ACTIVITY, PAIRING_OFFER_LIFETIME, PAIRING_REQUEST_TIMEOUT,
    PRESENCE_TIMEOUT, PairedPhone, PairedPhoneRemoved, PairingQr, PairingQrText, PairingView,
    PhoneName, PhoneNotice, PhoneNoticeKind, PhoneNoticeTarget, PhonePlatform, PhoneTerminalTarget,
    RemoteAction, RemoteActivity, RemoteActivityQuery, RemoteLink, RemoteLinkReason,
    RemoteLinkState, RemoteOutcome, RemoteStatus, RemovePairedPhone, SetRemoteEnabled,
    UpdatePairedPhone,
};
pub use share_page::{
    SetSharePageEnabled, SetSharePageExpiry, SharePage, SharePageStatus, SharePageTarget,
    SharePageUsage, SharePages,
};
pub use shortcuts::{
    CommandStatus, InstallShortcuts, LinkState, Resolution, ShellProblem, ShortcutStatus,
};
pub use ssh_access::{ConnectSsh, SshAccess, SshAccessState, SshAccessTest, SshConnected};
pub use ssh_server::{
    DraftSshServer, ImportSshHost, ImportSshServers, InstallSshKey, MAX_SSH_IMPORT, MAX_SSH_NOTE,
    NewSshServer, OpenSshTerminal, SetSshServerAccess, SshAuth, SshAuthInput, SshConfigHost,
    SshConfigKeyState, SshForward, SshForwardTarget, SshHostKey, SshHostKeyStatus, SshImportResult,
    SshKeyInfo, SshKeyOrigin, SshPresentedHostKey, SshRoute, SshSecret, SshServer,
    SshServerActivity, SshServerTarget, SshTerminalOpened, SshTestResult, TestSshServer,
    UpdateSshServer,
};
pub use status::SetupProgress;
pub use status::{
    BootPhase, ClaudeCodeStatus, InstanceState, InstanceStatus, MailboxRenewal,
    ReceiverPluginState, ReceiverPluginStatus, SessionInfo, SessionKind, SetupState, SetupStep,
};
pub use stream::{
    AttachParams, Attached, ExitStatus, MAX_ARGS, MAX_ARGS_BYTES, MAX_PASTE_IMAGE_BYTES,
    MAX_PASTE_IMAGE_DIMENSION, MAX_PASTE_IMAGE_PIXELS, MAX_TAIL_LINES, Program, Signal,
    StreamCommand, StreamEvent, TailLogs, Tailing, TerminalEnv, TtyRequest, TtySize,
};
pub use team::{
    AgentCli, AgentModel, AgentOptions, AgentOptionsQuery, AgentTier, DetectedHostAgent, HostAgent,
    HostAgentKind, HostAgentTarget, NewHostAgent, STANDARD_TIER, TeamChangedFile, UpdateHostAgent,
};
pub use team_live::{
    AddTeamImage, MAX_STEER_IMAGE_BYTES, MAX_STEER_IMAGES, MAX_TRANSCRIPT_PAGE, TeamDeliveryState,
    TeamImage, TeamImageAdded, TeamInput, TeamJobEvent, TeamJobEvents, TeamJobItem,
    TeamOutputStream, TeamSpeaker, TeamTodo, TeamTodoStatus, TeamTranscript, TeamTranscriptQuery,
};
pub use team_notify::{TeamTaskTools, TeamTaskToolsOpened};
pub use team_orders::{EndTeamRest, TeamRestReason, TeamWorkerKind};
pub use team_questions::MAX_ANSWER_BYTES;
pub use team_quota::{
    NEARLY_FULL_FIVE_HOUR_PERCENT, NEARLY_FULL_WEEKLY_PERCENT, TeamHandoverCause, TeamQuotaReading,
    TeamQuotaSource, TeamQuotaState, TeamQuotaWindow,
};
pub use teams::{
    MAX_ROLE_MONOGRAM_CHARS, MAX_TEAM_FOLDERS, TeamActor, TeamColor, TeamMemberName, TeamMemberRef,
    TeamRoleAvatar, TeamRoleIcon, TeamRoleImage, TeamRolePreset, is_goal_id, is_role_id,
    is_team_id,
};
pub use teams_goals::{MAX_GOAL_TEXT_BYTES, MAX_LEAD_CHANGES, TeamLeadChange};
pub use teams_integration::{MAX_CONFLICT_FILE_CHARS, MAX_CONFLICT_FILES, TeamLanding};
pub use teams_lineup::{TeamLineupState, is_lineup_id};
pub use teams_pause::TeamsPauseState;
pub use traffic::TrafficSample;
pub use update::{UpdateFile, UpdateRelease, UpdateState, UpdateStatus};
pub use usage::{HostUsage, InstanceUsage, LINUX_USAGE_PERIOD_SECS, LinuxUsage, UsageQuery};
pub use view::{
    FolderCause, FolderCheck, FolderIssue, FolderState, FolderTaskChange, FolderTaskShare,
    FolderView, InstanceView, OsError, RuntimeKind, Snapshot, SystemStatus,
};
pub use wallpaper::{
    BeginWallpaperUpload, MAX_WALLPAPER_INPUT_BYTES, SetWallpaper, WALLPAPER_CHUNK_BYTES,
    WALLPAPER_MAX_EDGE, Wallpaper, WallpaperChunk, WallpaperPatch, WallpaperQuery, WallpaperUpload,
};
pub use web_sign_in::{
    BrowserLink, IdentityProvider, LinkedIdentity, Passkey, PasskeyTarget, SignInMethods,
    StartWebSignIn, WebSignIn, WebSignInMethod, WebSignInProblem, WebSignInState,
};

/// Version of this crate, reported in handshakes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
