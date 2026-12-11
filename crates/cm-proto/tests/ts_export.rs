//! Generates TypeScript bindings for every wire type.
//!
//! Run with an output directory to write the files:
//! `TS_RS_EXPORT_DIR=/path/to/bindings cargo test -p cm-proto --features ts --test ts_export`
//! Without `TS_RS_EXPORT_DIR` the bindings are generated in memory only.
#![cfg(feature = "ts")]

use cm_proto::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveProgress, AccountArchiveSummary,
    ArchiveOperation, ArchiveOperationTarget, ArchiveStage, BrowserLeftOut, CreateAccountArchive,
    OpenAccountArchive,
};
use cm_proto::{
    AddFolder, ApiError, AttachParams, Attached, AuthStatus, BackupCreated, BackupSummary, Check,
    CheckFolder, ClientHello, ComponentInfo, ComponentTarget, CreateBackup, DeleteInstance,
    DraftProxy, Event, FolderCheck, FolderTarget, InstallComponent, InstallShortcuts,
    InstanceStatus, InstanceTarget, InstanceView, LoginTarget, NewInstance, NewProxy, OpenBackup,
    PreferencesPatch, ProxyCheck, ProxyLink, ProxyLinkPreview, ProxyTarget, RegisterAccount,
    Request, Response, RestoreReport, SendAuthCode, ServerHello, SetAvatar, SetFolderAccess,
    ShortcutStatus, ShutdownParams, SignIn, SignInOptions, Snapshot, StartInstance, StopAll,
    StopInstance, StreamCommand, StreamEvent, SubscribeParams, SystemStatus, TailLogs, Tailing,
    UpdateInstance, UpdateProfile, UpdateProxy,
};
use cm_proto::{
    AddTeamImage, TeamDeliveryState, TeamImage, TeamImageAdded, TeamInput, TeamJobEvent,
    TeamJobEvents, TeamJobItem, TeamOutputStream, TeamSpeaker, TeamTodo, TeamTodoStatus,
    TeamTranscript, TeamTranscriptQuery,
};
use cm_proto::{
    AgentCli, AgentModel, AgentOptions, AgentOptionsQuery, DetectedHostAgent, HostAgent,
    HostAgentKind, HostAgentTarget, NewHostAgent, TeamChangedFile, UpdateHostAgent,
};
use cm_proto::{ArrangeProjects, ConversationIndex, ConversationIndexChanged, LinkConversation};
use cm_proto::{AuthorizeEngine, EngineAuthorizationTarget, SignOutEngine, SubmitEngineCode};
use cm_proto::{
    BrowserLink, IdentityProvider, LinkedIdentity, Passkey, PasskeyTarget, SignInMethods,
    StartWebSignIn, WebSignIn, WebSignInMethod, WebSignInProblem, WebSignInState,
};
use cm_proto::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
use cm_proto::{BrowserState, BrowserStatus, BrowserUnavailableReason, OpenBrowser};
use cm_proto::{ClaudeInstructions, SetClaudeInstructions};
use cm_proto::{ConnectSsh, SshAccess, SshAccessTest, SshConnected};
use cm_proto::{
    ConversationDeleted, ConversationLabels, ConversationOrigin, ConversationOriginsQuery,
    ConversationSyncStatus, ConversationTarget, DeleteConversation, OpenConversation,
    PinConversation, RenameConversation,
};
use cm_proto::{DesktopAppOpened, DesktopInstallProgress, OpenDesktopApp};
use cm_proto::{DiskUsage, ResetParams, SetFolderReadOnly, SetupProgress};
use cm_proto::{
    DraftSshServer, ImportSshHost, ImportSshServers, InstallSshKey, NewSshServer, OpenSshTerminal,
    SetSshServerAccess, SshAuth, SshAuthInput, SshConfigHost, SshConfigKeyState, SshForward,
    SshForwardTarget, SshHostKey, SshHostKeyStatus, SshImportResult, SshKeyInfo, SshKeyOrigin,
    SshPresentedHostKey, SshRoute, SshServer, SshServerActivity, SshServerTarget,
    SshTerminalOpened, SshTestResult, TestSshServer, UpdateSshServer,
};
use cm_proto::{EndTeamRest, TeamWorkerKind};
use cm_proto::{GuardItem, GuardTarget};
use cm_proto::{HostControlStatus, McpServerTarget, McpServers, NewMcpServer, SetMcpEnabled};
use cm_proto::{HostUsage, InstanceUsage, LinuxUsage, UsageQuery};
use cm_proto::{NewPortForward, PortForward, PortForwardTarget, PortInterface, UpdatePortForward};
use cm_proto::{TeamTaskTools, TeamTaskToolsOpened};
use cm_proto::{UpdateFile, UpdateStatus};
use ts_rs::{Config, TS};

fn export<T: TS + 'static>(config: &Config, write: bool) {
    if write {
        T::export_all(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    } else {
        T::export_to_string(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    }
}

#[test]
fn exports_typescript_bindings() {
    let config = Config::from_env();
    let write = std::env::var_os("TS_RS_EXPORT_DIR").is_some();
    export::<ClientHello>(&config, write);
    export::<ServerHello>(&config, write);
    export::<Request>(&config, write);
    export::<Response>(&config, write);
    export::<ApiError>(&config, write);
    export::<Event>(&config, write);
    export::<Snapshot>(&config, write);
    export::<BrowserState>(&config, write);
    export::<BrowserStatus>(&config, write);
    export::<BrowserUnavailableReason>(&config, write);
    export::<OpenBrowser>(&config, write);
    export::<cm_proto::ClaudeLaunchOption>(&config, write);
    export::<cm_proto::ClaudeExtensionStatus>(&config, write);
    export::<BrowserLocalService>(&config, write);
    export::<BrowserLocalServicesQuery>(&config, write);
    export::<SetBrowserLocalService>(&config, write);
    export::<ClaudeInstructions>(&config, write);
    export::<SetClaudeInstructions>(&config, write);
    export::<AuthorizeEngine>(&config, write);
    export::<EngineAuthorizationTarget>(&config, write);
    export::<SignOutEngine>(&config, write);
    export::<SubmitEngineCode>(&config, write);
    export::<RemoveBrowserLocalService>(&config, write);
    export::<SystemStatus>(&config, write);
    export::<InstanceView>(&config, write);
    export::<cm_proto::DeliveryUpdate>(&config, write);
    export::<cm_proto::DeliveryState>(&config, write);
    export::<cm_proto::PrepareFeedback>(&config, write);
    export::<cm_proto::FeedbackDraft>(&config, write);
    export::<cm_proto::AddFeedbackImage>(&config, write);
    export::<cm_proto::FeedbackImage>(&config, write);
    export::<cm_proto::FeedbackImageTarget>(&config, write);
    export::<cm_proto::FeedbackTarget>(&config, write);
    export::<cm_proto::SubmitFeedback>(&config, write);
    export::<cm_proto::FeedbackReceipt>(&config, write);
    export::<cm_proto::FeedbackProgress>(&config, write);
    export::<cm_proto::ClaudeFeedbackSummary>(&config, write);
    export::<cm_proto::SharePage>(&config, write);
    export::<cm_proto::SharePageStatus>(&config, write);
    export::<cm_proto::SharePages>(&config, write);
    export::<cm_proto::SharePageUsage>(&config, write);
    export::<cm_proto::SharePageTarget>(&config, write);
    export::<cm_proto::SetSharePageEnabled>(&config, write);
    export::<cm_proto::SetSharePageExpiry>(&config, write);
    export::<cm_proto::ClaudeFeedback>(&config, write);
    export::<cm_proto::ClaudeFeedbackImage>(&config, write);
    export::<cm_proto::ClaudeFeedbackTarget>(&config, write);
    export::<cm_proto::SetInstanceAvatar>(&config, write);
    export::<cm_proto::AvatarCrop>(&config, write);
    export::<cm_proto::InstanceAvatar>(&config, write);
    export::<cm_model::PresetSummary>(&config, write);
    export::<cm_model::HardwareProfile>(&config, write);
    export::<cm_model::HardwareEdit>(&config, write);
    export::<InstanceStatus>(&config, write);
    export::<FolderCheck>(&config, write);
    export::<SubscribeParams>(&config, write);
    export::<ShutdownParams>(&config, write);
    export::<InstanceTarget>(&config, write);
    export::<NewInstance>(&config, write);
    export::<UpdateInstance>(&config, write);
    export::<DeleteInstance>(&config, write);
    export::<StartInstance>(&config, write);
    export::<StopInstance>(&config, write);
    export::<StopAll>(&config, write);
    export::<NewProxy>(&config, write);
    export::<UpdateProxy>(&config, write);
    export::<ProxyTarget>(&config, write);
    export::<AddFolder>(&config, write);
    export::<SetFolderAccess>(&config, write);
    export::<FolderTarget>(&config, write);
    export::<CheckFolder>(&config, write);
    export::<PreferencesPatch>(&config, write);
    export::<cm_proto::SetWallpaper>(&config, write);
    export::<cm_proto::BeginWallpaperUpload>(&config, write);
    export::<cm_proto::WallpaperUpload>(&config, write);
    export::<cm_proto::WallpaperChunk>(&config, write);
    export::<cm_proto::WallpaperQuery>(&config, write);
    export::<cm_proto::Wallpaper>(&config, write);
    export::<AttachParams>(&config, write);
    export::<Attached>(&config, write);
    export::<TailLogs>(&config, write);
    export::<Tailing>(&config, write);
    export::<StreamEvent>(&config, write);
    export::<StreamCommand>(&config, write);
    export::<Check>(&config, write);
    export::<InstallShortcuts>(&config, write);
    export::<ShortcutStatus>(&config, write);
    export::<CreateBackup>(&config, write);
    export::<OpenBackup>(&config, write);
    export::<BackupCreated>(&config, write);
    export::<BackupSummary>(&config, write);
    export::<RestoreReport>(&config, write);
    export::<CreateAccountArchive>(&config, write);
    export::<OpenAccountArchive>(&config, write);
    export::<AccountArchiveSummary>(&config, write);
    export::<AccountArchiveCreated>(&config, write);
    export::<BrowserLeftOut>(&config, write);
    export::<AccountArchiveImported>(&config, write);
    export::<ArchiveOperation>(&config, write);
    export::<ArchiveOperationTarget>(&config, write);
    export::<ArchiveStage>(&config, write);
    export::<AccountArchiveProgress>(&config, write);
    export::<ComponentInfo>(&config, write);
    export::<ComponentTarget>(&config, write);
    export::<DraftProxy>(&config, write);
    export::<ProxyCheck>(&config, write);
    export::<ProxyLink>(&config, write);
    export::<ProxyLinkPreview>(&config, write);
    export::<LoginTarget>(&config, write);
    export::<InstallComponent>(&config, write);
    export::<AuthStatus>(&config, write);
    export::<UpdateStatus>(&config, write);
    export::<UpdateFile>(&config, write);
    export::<SendAuthCode>(&config, write);
    export::<SignInOptions>(&config, write);
    export::<SignInMethods>(&config, write);
    export::<WebSignInMethod>(&config, write);
    export::<StartWebSignIn>(&config, write);
    export::<BrowserLink>(&config, write);
    export::<WebSignIn>(&config, write);
    export::<WebSignInState>(&config, write);
    export::<WebSignInProblem>(&config, write);
    export::<Passkey>(&config, write);
    export::<PasskeyTarget>(&config, write);
    export::<LinkedIdentity>(&config, write);
    export::<IdentityProvider>(&config, write);
    export::<RegisterAccount>(&config, write);
    export::<SignIn>(&config, write);
    export::<UpdateProfile>(&config, write);
    export::<SetAvatar>(&config, write);
    export::<SetFolderReadOnly>(&config, write);
    export::<ResetParams>(&config, write);
    export::<DiskUsage>(&config, write);
    export::<UsageQuery>(&config, write);
    export::<InstanceUsage>(&config, write);
    export::<HostUsage>(&config, write);
    export::<LinuxUsage>(&config, write);
    export::<SetupProgress>(&config, write);
    export::<GuardItem>(&config, write);
    export::<GuardTarget>(&config, write);
    export::<PortInterface>(&config, write);
    export::<PortForward>(&config, write);
    export::<NewPortForward>(&config, write);
    export::<UpdatePortForward>(&config, write);
    export::<PortForwardTarget>(&config, write);
    export::<McpServers>(&config, write);
    export::<SetMcpEnabled>(&config, write);
    export::<ConversationTarget>(&config, write);
    export::<OpenConversation>(&config, write);
    export::<ConversationOriginsQuery>(&config, write);
    export::<ConversationOrigin>(&config, write);
    export::<ConversationSyncStatus>(&config, write);
    export::<ConversationLabels>(&config, write);
    export::<ConversationIndex>(&config, write);
    export::<ConversationIndexChanged>(&config, write);
    export::<ArrangeProjects>(&config, write);
    export::<LinkConversation>(&config, write);
    export::<RenameConversation>(&config, write);
    export::<PinConversation>(&config, write);
    export::<DeleteConversation>(&config, write);
    export::<ConversationDeleted>(&config, write);
    export::<TeamChangedFile>(&config, write);
    export::<TeamTranscriptQuery>(&config, write);
    export::<TeamTranscript>(&config, write);
    export::<TeamInput>(&config, write);
    export::<TeamJobEvents>(&config, write);
    export::<TeamJobEvent>(&config, write);
    export::<TeamJobItem>(&config, write);
    export::<TeamSpeaker>(&config, write);
    export::<TeamDeliveryState>(&config, write);
    export::<TeamOutputStream>(&config, write);
    export::<TeamTodo>(&config, write);
    export::<TeamTodoStatus>(&config, write);
    export::<TeamImage>(&config, write);
    export::<AddTeamImage>(&config, write);
    export::<TeamImageAdded>(&config, write);
    export::<TeamTaskTools>(&config, write);
    export::<TeamTaskToolsOpened>(&config, write);
    export::<TeamWorkerKind>(&config, write);
    export::<cm_proto::TeamQuotaWindow>(&config, write);
    export::<cm_proto::TeamQuotaReading>(&config, write);
    export::<cm_proto::TeamQuotaSource>(&config, write);
    export::<cm_proto::TeamHandoverCause>(&config, write);
    export::<EndTeamRest>(&config, write);
    export::<HostAgent>(&config, write);
    export::<HostAgentKind>(&config, write);
    export::<NewHostAgent>(&config, write);
    export::<UpdateHostAgent>(&config, write);
    export::<HostAgentTarget>(&config, write);
    export::<DetectedHostAgent>(&config, write);
    export::<AgentCli>(&config, write);
    export::<AgentModel>(&config, write);
    export::<cm_proto::AgentTier>(&config, write);
    export::<AgentOptions>(&config, write);
    export::<AgentOptionsQuery>(&config, write);
    export::<cm_proto::TeamRoleIcon>(&config, write);
    export::<cm_proto::TeamColor>(&config, write);
    export::<cm_proto::TeamRoleAvatar>(&config, write);
    export::<cm_proto::TeamMemberRef>(&config, write);
    export::<cm_proto::TeamMemberName>(&config, write);
    export::<cm_proto::TeamRoleImage>(&config, write);
    export::<cm_proto::TeamLeadChange>(&config, write);
    export::<cm_proto::TeamActor>(&config, write);
    export::<cm_proto::TeamLineupState>(&config, write);
    export::<cm_proto::TeamsPauseState>(&config, write);
    export::<cm_proto::CrewProject>(&config, write);
    export::<cm_proto::CrewMember>(&config, write);
    export::<cm_proto::CrewCapacity>(&config, write);
    export::<cm_proto::CrewWorker>(&config, write);
    export::<cm_proto::CrewWorkerState>(&config, write);
    export::<cm_proto::CrewProblem>(&config, write);
    export::<cm_proto::CrewGoal>(&config, write);
    export::<cm_proto::CrewGoalState>(&config, write);
    export::<cm_proto::CrewGoalWaiting>(&config, write);
    export::<cm_proto::CrewGoalWaitReason>(&config, write);
    export::<cm_proto::CrewLanding>(&config, write);
    export::<cm_proto::CrewLandingState>(&config, write);
    export::<cm_proto::CrewLandingProblem>(&config, write);
    export::<cm_proto::CrewCounts>(&config, write);
    export::<cm_proto::NewCrewProject>(&config, write);
    export::<cm_proto::CrewProjectTarget>(&config, write);
    export::<cm_proto::UpdateCrewProject>(&config, write);
    export::<cm_proto::NewCrewMember>(&config, write);
    export::<cm_proto::AddCrewMember>(&config, write);
    export::<cm_proto::UpdateCrewMember>(&config, write);
    export::<cm_proto::CrewMemberTarget>(&config, write);
    export::<cm_proto::MoveCrewMember>(&config, write);
    export::<cm_proto::HoldCrewMember>(&config, write);
    export::<cm_proto::SetCrewMemberImage>(&config, write);
    export::<cm_proto::CrewHandbook>(&config, write);
    export::<cm_proto::SetCrewHandbook>(&config, write);
    export::<cm_proto::GiveCrewFolder>(&config, write);
    export::<cm_proto::StartCrewGoal>(&config, write);
    export::<cm_proto::SendCrewGoal>(&config, write);
    export::<cm_proto::CrewGoalTarget>(&config, write);
    export::<cm_proto::OpenCrewGoal>(&config, write);
    export::<cm_proto::UpdateCrewGoal>(&config, write);
    export::<cm_proto::CrewTask>(&config, write);
    export::<cm_proto::CrewTaskState>(&config, write);
    export::<cm_proto::CrewNext>(&config, write);
    export::<cm_proto::CrewActivity>(&config, write);
    export::<cm_proto::CrewActivityKind>(&config, write);
    export::<cm_proto::CrewWait>(&config, write);
    export::<cm_proto::CrewWiderFolder>(&config, write);
    export::<cm_proto::CrewWaitReason>(&config, write);
    export::<cm_proto::CrewShortage>(&config, write);
    export::<cm_proto::CrewOldWorktrees>(&config, write);
    export::<cm_proto::CrewOldWorktree>(&config, write);
    export::<cm_proto::CrewQuestion>(&config, write);
    export::<cm_proto::CrewQuestionTo>(&config, write);
    export::<cm_proto::CrewStop>(&config, write);
    export::<cm_proto::CrewStopReason>(&config, write);
    export::<cm_proto::CrewOutcome>(&config, write);
    export::<cm_proto::CrewClosed>(&config, write);
    export::<cm_proto::CrewClosedHow>(&config, write);
    export::<cm_proto::CrewTaskResult>(&config, write);
    export::<cm_proto::CrewWorkspace>(&config, write);
    export::<cm_proto::CrewChanges>(&config, write);
    export::<cm_proto::CrewTasksQuery>(&config, write);
    export::<cm_proto::CrewTaskPage>(&config, write);
    export::<cm_proto::CrewTaskTarget>(&config, write);
    export::<cm_proto::CrewTaskDetail>(&config, write);
    export::<cm_proto::CrewEvent>(&config, write);
    export::<cm_proto::CrewSpeaker>(&config, write);
    export::<cm_proto::CrewEventKind>(&config, write);
    export::<cm_proto::SendCrewTask>(&config, write);
    export::<cm_proto::CrewSent>(&config, write);
    export::<cm_proto::CrewDelivery>(&config, write);
    export::<cm_proto::AnswerCrewTask>(&config, write);
    export::<cm_proto::MoveCrewTask>(&config, write);
    export::<cm_proto::MergeCrewTasks>(&config, write);
    export::<cm_proto::CrewMerge>(&config, write);
    export::<cm_proto::CrewMergeResult>(&config, write);
    export::<cm_proto::CloseCrewTask>(&config, write);
    export::<cm_proto::CrewQuestionKind>(&config, write);
    export::<cm_proto::CrewStopCause>(&config, write);
    export::<cm_proto::CrewCondition>(&config, write);
    export::<cm_proto::CrewWatchState>(&config, write);
    export::<cm_proto::CrewWatch>(&config, write);
    export::<cm_proto::CrewWatchTarget>(&config, write);
    export::<cm_proto::CrewJobState>(&config, write);
    export::<cm_proto::CrewJob>(&config, write);
    export::<cm_proto::CrewJobTarget>(&config, write);
    export::<cm_proto::CrewSlotUse>(&config, write);
    export::<cm_proto::CrewBuildSlots>(&config, write);
    export::<cm_proto::CrewMachineEntry>(&config, write);
    export::<cm_proto::CrewMachine>(&config, write);
    export::<cm_proto::CrewMachines>(&config, write);
    export::<cm_proto::CrewChatSeats>(&config, write);
    export::<cm_proto::CrewDisk>(&config, write);
    export::<cm_proto::CrewDashboardStatus>(&config, write);
    export::<cm_proto::CrewMetricBetter>(&config, write);
    export::<cm_proto::CrewMetricDay>(&config, write);
    export::<cm_proto::CrewMetric>(&config, write);
    export::<cm_proto::CrewDashboardProblemKind>(&config, write);
    export::<cm_proto::CrewMetricFault>(&config, write);
    export::<cm_proto::CrewDashboardProblem>(&config, write);
    export::<cm_proto::CrewDashboard>(&config, write);
    export::<cm_proto::CrewDashboardQuery>(&config, write);
    export::<cm_proto::CrewHandover>(&config, write);
    export::<cm_proto::CrewHandoverAnswer>(&config, write);
    export::<cm_proto::CrewHandoverMerge>(&config, write);
    export::<cm_proto::CrewHandoverNote>(&config, write);
    export::<cm_proto::CrewHandoverPlan>(&config, write);
    export::<cm_proto::CrewHandInCommands>(&config, write);
    export::<cm_proto::CrewHandInState>(&config, write);
    export::<cm_proto::CrewHandIn>(&config, write);
    export::<cm_proto::CrewHandInStep>(&config, write);
    export::<cm_proto::ChangeCrewHandIn>(&config, write);
    export::<cm_proto::CrewWorktreeState>(&config, write);
    export::<cm_proto::CrewWorktreeEntry>(&config, write);
    export::<cm_proto::CrewWorktrees>(&config, write);
    export::<cm_proto::RemoveCrewWorktree>(&config, write);
    export::<cm_proto::CrewDiffStatus>(&config, write);
    export::<cm_proto::CrewDiffFile>(&config, write);
    export::<cm_proto::CrewDiffHunk>(&config, write);
    export::<cm_proto::CrewTaskDiffQuery>(&config, write);
    export::<cm_proto::CrewTaskDiff>(&config, write);
    export::<cm_proto::CrewStanding>(&config, write);
    export::<cm_proto::CrewVerdict>(&config, write);
    export::<cm_proto::CrewReviewComment>(&config, write);
    export::<cm_proto::CrewReportCard>(&config, write);
    export::<cm_proto::CrewReview>(&config, write);
    export::<cm_proto::SendBackCrewReview>(&config, write);
    export::<cm_proto::CrewAskKind>(&config, write);
    export::<cm_proto::CrewUrgency>(&config, write);
    export::<cm_proto::CrewDueStage>(&config, write);
    export::<cm_proto::CrewDueReminder>(&config, write);
    export::<cm_proto::CrewAsk>(&config, write);
    export::<cm_proto::AnswerCrewAsk>(&config, write);
    export::<cm_proto::CrewAskTarget>(&config, write);
    export::<cm_proto::ApproveCrewCommand>(&config, write);
    export::<cm_proto::CrewDecisionsQuery>(&config, write);
    export::<cm_proto::CrewDecision>(&config, write);
    export::<cm_proto::CrewDecisionPage>(&config, write);
    export::<cm_proto::CrewVariant>(&config, write);
    export::<cm_proto::CrewToolCall>(&config, write);
    export::<cm_proto::CrewInboxKind>(&config, write);
    export::<cm_proto::CrewInboxItem>(&config, write);
    export::<cm_proto::CrewInbox>(&config, write);
    export::<cm_proto::CrewDay>(&config, write);
    export::<cm_proto::CrewDigestQuery>(&config, write);
    export::<cm_proto::CrewDigestEntry>(&config, write);
    export::<cm_proto::CrewDigestQuota>(&config, write);
    export::<cm_proto::CrewDigest>(&config, write);
    export::<cm_proto::CrewFlowStep>(&config, write);
    export::<cm_proto::CrewFlowStage>(&config, write);
    export::<cm_proto::CrewBranchState>(&config, write);
    export::<cm_proto::CrewBranchHealth>(&config, write);
    export::<cm_proto::CrewFlow>(&config, write);
    export::<cm_proto::CrewBatchAction>(&config, write);
    export::<cm_proto::CrewBatch>(&config, write);
    export::<cm_proto::CrewBatchOutcome>(&config, write);
    export::<cm_proto::ForkCrewTask>(&config, write);
    export::<cm_proto::CrewLineup>(&config, write);
    export::<cm_proto::CrewLineupCard>(&config, write);
    export::<cm_proto::CrewLineupQuery>(&config, write);
    export::<cm_proto::CrewLineupTarget>(&config, write);
    export::<cm_proto::ApplyCrewLineup>(&config, write);
    export::<HostControlStatus>(&config, write);
    export::<NewMcpServer>(&config, write);
    export::<McpServerTarget>(&config, write);
    export::<SshAccess>(&config, write);
    export::<SshAccessTest>(&config, write);
    export::<ConnectSsh>(&config, write);
    export::<SshServer>(&config, write);
    export::<SshAuth>(&config, write);
    export::<SshKeyInfo>(&config, write);
    export::<SshKeyOrigin>(&config, write);
    export::<SshRoute>(&config, write);
    export::<SshHostKey>(&config, write);
    export::<SshAuthInput>(&config, write);
    export::<NewSshServer>(&config, write);
    export::<UpdateSshServer>(&config, write);
    export::<SshServerTarget>(&config, write);
    export::<SetSshServerAccess>(&config, write);
    export::<DraftSshServer>(&config, write);
    export::<TestSshServer>(&config, write);
    export::<SshHostKeyStatus>(&config, write);
    export::<SshPresentedHostKey>(&config, write);
    export::<SshTestResult>(&config, write);
    export::<InstallSshKey>(&config, write);
    export::<SshConfigKeyState>(&config, write);
    export::<SshConfigHost>(&config, write);
    export::<ImportSshHost>(&config, write);
    export::<ImportSshServers>(&config, write);
    export::<SshImportResult>(&config, write);
    export::<SshForward>(&config, write);
    export::<SshServerActivity>(&config, write);
    export::<SshForwardTarget>(&config, write);
    export::<OpenSshTerminal>(&config, write);
    export::<SshTerminalOpened>(&config, write);
    export::<SshConnected>(&config, write);
    export::<OpenDesktopApp>(&config, write);
    export::<DesktopAppOpened>(&config, write);
    export::<DesktopInstallProgress>(&config, write);
    export::<cm_proto::ChatHost>(&config, write);
    export::<cm_proto::ChatHostPhone>(&config, write);
    export::<cm_proto::ChatHostFit>(&config, write);
    export::<cm_proto::ChatHostQuery>(&config, write);
    export::<cm_proto::NewChatHost>(&config, write);
    export::<cm_proto::UpdateChatHost>(&config, write);
    export::<cm_proto::ChatHostTarget>(&config, write);
    export::<cm_proto::PutChatHostImage>(&config, write);
    export::<cm_proto::ChatHostImageAdded>(&config, write);
    export::<cm_proto::ChatHostImageTarget>(&config, write);
    export::<cm_proto::ChatHostImage>(&config, write);
    export::<cm_proto::AttachTerminal>(&config, write);
    export::<cm_proto::AttachChatHost>(&config, write);
    export::<cm_proto::ChatHostAttached>(&config, write);
    export::<cm_proto::RemoteStatus>(&config, write);
    export::<cm_proto::RemoteLink>(&config, write);
    export::<cm_proto::RemoteLinkState>(&config, write);
    export::<cm_proto::RemoteLinkReason>(&config, write);
    export::<cm_proto::PhoneNotice>(&config, write);
    export::<cm_proto::PhoneNoticeKind>(&config, write);
    export::<cm_proto::PhoneNoticeTarget>(&config, write);
    export::<cm_proto::PhoneTerminalTarget>(&config, write);
    export::<cm_proto::PairedPhone>(&config, write);
    export::<cm_proto::PhoneName>(&config, write);
    export::<cm_proto::PhonePlatform>(&config, write);
    export::<cm_proto::PairingView>(&config, write);
    export::<cm_proto::PairingQr>(&config, write);
    export::<cm_proto::PairingQrText>(&config, write);
    export::<cm_proto::SetRemoteEnabled>(&config, write);
    export::<cm_proto::AnswerPairing>(&config, write);
    export::<cm_proto::UpdatePairedPhone>(&config, write);
    export::<cm_proto::RemovePairedPhone>(&config, write);
    export::<cm_proto::PairedPhoneRemoved>(&config, write);
    export::<cm_proto::RemoteActivityQuery>(&config, write);
    export::<cm_proto::RemoteActivity>(&config, write);
    export::<cm_proto::RemoteAction>(&config, write);
    export::<cm_proto::RemoteOutcome>(&config, write);
    export::<cm_proto::chat::ChatHello>(&config, write);
    export::<cm_proto::chat::ChatHelloReply>(&config, write);
    export::<cm_proto::chat::ChatListQuery>(&config, write);
    export::<cm_proto::chat::ChatListPage>(&config, write);
    export::<cm_proto::chat::ChatListChanged>(&config, write);
    export::<cm_proto::chat::ChatItemsQuery>(&config, write);
    export::<cm_proto::chat::ChatItemsPage>(&config, write);
    export::<cm_proto::chat::ItemTextQuery>(&config, write);
    export::<cm_proto::chat::ItemTextPage>(&config, write);
    export::<cm_proto::chat::ChatImageQuery>(&config, write);
    export::<cm_proto::chat::ChatImageChunk>(&config, write);
    export::<cm_proto::chat::AddChatImage>(&config, write);
    export::<cm_proto::chat::ChatImageAdded>(&config, write);
    export::<cm_proto::chat::StartChat>(&config, write);
    export::<cm_proto::chat::ChatStarted>(&config, write);
    export::<cm_proto::chat::ChatCommand>(&config, write);
    export::<cm_proto::chat::ChatCommandResult>(&config, write);
    export::<cm_proto::chat::MarkChatSeen>(&config, write);
    export::<cm_proto::chat::OpenChat>(&config, write);
    export::<cm_proto::chat::CloseChat>(&config, write);
    export::<cm_proto::WatchChat>(&config, write);
    export::<cm_proto::ChatWatching>(&config, write);
    export::<cm_proto::ChatWatchEvent>(&config, write);
    export::<cm_proto::chat::ChatDesktop>(&config, write);
    export::<cm_proto::ChatDesktopQuery>(&config, write);
    export::<cm_proto::chat_desktop::ChatDesktopCommand>(&config, write);
    export::<cm_proto::AskChat>(&config, write);
    export::<cm_proto::ChatAskAnswer>(&config, write);
    export::<cm_proto::AddChatFile>(&config, write);
    export::<cm_proto::ChatFileAdded>(&config, write);
    export::<cm_proto::RunningTasksQuery>(&config, write);
    export::<cm_proto::ChatRunningTasks>(&config, write);
    export::<cm_proto::chat_tasks::DesktopRunningTask>(&config, write);
}
