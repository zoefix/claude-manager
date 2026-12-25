//! The method registry. Each method has a marker type tying its wire name to its parameter
//! and result types, so the daemon and its clients are typed end to end.

use cm_model::{Preferences, PresetSummary, Proxy};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;

use crate::account_archive::{
    AccountArchiveCreated, AccountArchiveImported, AccountArchiveSummary, ArchiveOperationTarget,
    CreateAccountArchive, OpenAccountArchive,
};
use crate::app_store::{
    AddStoreComment, LikeStoreComment, PluginImage, ReportToStore, SetStoreRating, StoreCatalog,
    StoreCatalogQuery, StoreComment, StoreCommentLikes, StoreCommentPage, StoreCommentTarget,
    StoreCommentsQuery, StoreImageQuery, StorePluginPage, StorePluginQuery, StoreRatingState,
    StoreRatingsQuery, StoreReleaseNotes, StoreReleaseNotesQuery, StoreReviewPage, StoreSlug,
    StoreStatus,
};
use crate::auth::{
    AuthStatus, RegisterAccount, SendAuthCode, SetAvatar, SignIn, SignInOptions, UpdateProfile,
};
use crate::avatar::{InstanceAvatar, SetInstanceAvatar};
use crate::backup::{BackupCreated, BackupSummary, CreateBackup, OpenBackup, RestoreReport};
use crate::browser::{BrowserStatus, OpenBrowser, OpenBrowserFile};
use crate::browser_local_service::{
    BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
use crate::chat::{self, ChatWatching, WatchChat};
use crate::chat_desktop::{
    AddChatFile, AskChat, ChatAskAnswer, ChatDesktopQuery, ChatFileAdded, ChatSendQuery,
    ChatSendState, SubSessionModels, SubSessionSwitches,
};
use crate::chat_host::{
    AttachChatHost, AttachTerminal, ChatHost, ChatHostAttached, ChatHostImage, ChatHostImageAdded,
    ChatHostImageTarget, ChatHostQuery, ChatHostTarget, NewChatHost, PutChatHostImage,
    UpdateChatHost,
};
use crate::chat_tasks::{ChatRunningTasks, RunningTasksQuery};
use crate::claude_launch::{ClaudeExtensionStatus, ClaudeLaunchOption};
use crate::claude_models::{ClaudeModels, ClaudeModelsQuery};
use crate::codex::{AddProvider, CodexModels, CodexStatus, RemoveProvider, SignInToCodex};
use crate::components::{ComponentInfo, ComponentTarget, InstallComponent};
use crate::conversation_index::{ArrangeProjects, ConversationIndex, LinkConversation};
use crate::conversations::{
    ContinueInDesktop, ContinuedInDesktop, ConversationDeleted, ConversationLabels,
    ConversationOrigin, ConversationOriginsQuery, ConversationSyncStatus, ConversationTarget,
    DeleteConversation, OpenConversation, PinConversation, RenameConversation,
};
use crate::crew::{
    AddCrewMember, CrewGoal, CrewGoalTarget, CrewHandbook, CrewMemberTarget, CrewProject,
    CrewProjectTarget, CrewWorker, GiveCrewFolder, HoldCrewMember, MoveCrewMember, NewCrewProject,
    OpenCrewGoal, SendCrewGoal, SetCrewHandbook, SetCrewMemberImage, StartCrewGoal, UpdateCrewGoal,
    UpdateCrewMember, UpdateCrewProject,
};
use crate::crew_asks::{
    AnswerCrewAsk, ApproveCrewCommand, CrewAskTarget, CrewDecisionPage, CrewDecisionsQuery,
};
use crate::crew_board::{
    CrewBoard, CrewBoardQuery, CrewThread, CrewThreadTarget, PostCrewBoard, SettleCrewThread,
};
use crate::crew_branches::{CrewBranches, CrewBranchesQuery};
use crate::crew_dashboard::{CrewDashboard, CrewDashboardQuery};
use crate::crew_diff::{CrewTaskDiff, CrewTaskDiffQuery};
use crate::crew_flow::CrewFlow;
use crate::crew_handin::{
    ChangeCrewHandIn, CrewClearedWorktrees, CrewWorktrees, RemoveCrewWorktree,
};
use crate::crew_handover::CrewHandover;
use crate::crew_jobs::{CrewJob, CrewJobTarget, CrewMachines};
use crate::crew_lineup::{ApplyCrewLineup, CrewLineup, CrewLineupQuery, CrewLineupTarget};
use crate::crew_overview::{
    CrewBatch, CrewBatchOutcome, CrewDigest, CrewDigestQuery, CrewInbox, ForkCrewTask,
};
use crate::crew_report::SendBackCrewReview;
use crate::crew_rules::{
    ApproveCrewCommands, CrewCommandScript, CrewCommandScriptQuery, CrewRuleHit, CrewRuleHitsQuery,
    DecideCrewRule,
};
use crate::crew_tasks::{
    AnswerCrewTask, CloseCrewTask, CrewMerge, CrewOldWorktrees, CrewSent, CrewTask, CrewTaskDetail,
    CrewTaskPage, CrewTaskTarget, CrewTasksQuery, MergeCrewTasks, MoveCrewTask, SendCrewTask,
};
use crate::crew_waits::{CrewWatch, CrewWatchTarget};
use crate::cross_account::SetCrossAccountConsent;
use crate::desk_notices::{DeskNotices, DismissDeskNotices, SetDeskQuiet, SetDeskSight};
use crate::desktop_app::{DesktopAppOpened, OpenDesktopApp};
use crate::developer::{
    ApplyAsDeveloper, CreatedDeveloperKey, DevToolAnswer, DevToolCall, DeveloperApplicationState,
    DeveloperKey, DeveloperKeyTarget, DeveloperProfile, DeveloperProfileState, NewDeveloperKey,
    SetDeveloperAvatar, UpdateDeveloperProfile,
};
use crate::disk::DiskUsage;
use crate::disk_location::{
    CheckDiskFolder, DiskFolderCheck, DiskLocations, RelocateDisks, SetDefaultDiskLocation,
};
use crate::disk_move::MoveDisk;
use crate::doctor::Check;
use crate::engine::{
    AuthorizeEngine, ClaudeEngines, DeclineEngineOffer, EngineAuthorization,
    EngineAuthorizationTarget, SignOutEngine, SubmitEngineCode,
};
use crate::feedback::{
    AddFeedbackImage, ClaudeFeedback, ClaudeFeedbackSummary, ClaudeFeedbackTarget, FeedbackDraft,
    FeedbackImage, FeedbackImageTarget, FeedbackReceipt, FeedbackTarget, PrepareFeedback,
    SubmitFeedback,
};
use crate::guard::{GuardItem, GuardTarget};
use crate::instructions::{ClaudeInstructions, SetClaudeInstructions};
use crate::login::LoginTarget;
use crate::mcp::{
    HostControlStatus, McpServer, McpServerTarget, McpServers, NewMcpServer, SetMcpEnabled,
};
use crate::params::{
    AddFolder, CheckFolder, DeleteInstance, FolderTarget, InstanceTarget, NewInstance, NewProxy,
    PreferencesPatch, ProxyTarget, SetFolderAccess, ShutdownParams, StartInstance, StopAll,
    StopInstance, SubscribeParams, UpdateInstance, UpdateProxy,
};
use crate::params::{ResetParams, SetFolderReadOnly};
use crate::plugin::{
    InstallPlugin, InstalledPlugins, PluginLogLine, PluginLogsQuery, PluginPreview, PluginSlug,
    PluginTarget, PluginUiCall, PluginUiFile, PluginUiFileQuery, PreviewPlugin, SetPluginAccounts,
    SetPluginAutoUpdate, SetPluginEnabled, SetPluginFolders,
};
use crate::plugin_api::{Access, Exposed, Exposure, Scope};
use crate::plugin_dev::{
    DevBuildRequest, DevBuildResult, DevInstall, DevLogs, DevLogsQuery, DevStatus, PluginUsage,
    RemoveDevPlugin, SetDevAutoReload, SetDevMode,
};
use crate::plugin_grant::{
    AnswerPluginGrant, PluginGrantLogQuery, PluginGrantRecord, PluginGrantTarget, PluginGrants,
};
use crate::plugin_windows::{
    ClosedFloatingWindow, LinkedWindow, LinkedWindowTarget, PluginWindows,
};
use crate::port_forward::{
    NewPortForward, PortForward, PortForwardTarget, PortInterface, UpdatePortForward,
};
use crate::prompt_history::{PromptHistoryPage, PromptHistoryQuery};
use crate::proxy::{DraftProxy, ProxyCheck, ProxyLink, ProxyLinkPreview, RecheckProxy};
use crate::remote::{
    AnswerPairing, PairedPhone, PairedPhoneRemoved, PairingQr, PairingView, PhoneNoticeTarget,
    PhoneTerminalTarget, RemoteActivity, RemoteActivityQuery, RemoteStatus, RemovePairedPhone,
    SetRemoteEnabled, UpdatePairedPhone,
};
use crate::share_page::{
    SetSharePageEnabled, SetSharePageExpiry, SharePage, SharePageTarget, SharePages,
};
use crate::shortcuts::{InstallShortcuts, ShortcutStatus};
use crate::ssh_access::{ConnectSsh, SshAccess, SshAccessTest, SshConnected};
use crate::ssh_server::{
    ImportSshServers, InstallSshKey, NewSshServer, OpenSshTerminal, SetSshServerAccess,
    SshConfigHost, SshForwardTarget, SshImportResult, SshServer, SshServerActivity,
    SshServerTarget, SshTerminalOpened, SshTestResult, TestSshServer, UpdateSshServer,
};
use crate::status::{InstanceStatus, SessionInfo};
use crate::stream::{Attached, TailLogs, Tailing};
use crate::team::{
    AgentCli, AgentOptions, AgentOptionsQuery, DetectedHostAgent, HostAgent, HostAgentTarget,
    NewHostAgent, UpdateHostAgent,
};
use crate::team_live::{AddTeamImage, TeamImageAdded, TeamTranscript, TeamTranscriptQuery};
use crate::team_notify::{TeamTaskTools, TeamTaskToolsOpened};
use crate::team_orders::EndTeamRest;
use crate::teams::TeamRoleImage;
use crate::teams_pause::TeamsPauseState;
use crate::update::{UpdateFile, UpdateStatus};
use crate::usage::{HostUsage, InstanceQuota, InstanceUsage, UsageQuery};
use crate::view::{self, FolderView, InstanceView, Snapshot};
use crate::voice::{
    FinishVoice, ListVoiceModels, PolishVoice, SetVoiceKey, StartVoice, TestVoice, VoiceAudio,
    VoiceModels, VoiceResult, VoiceStatus, VoiceTarget, VoiceTest,
};
use crate::wallpaper::{
    BeginWallpaperUpload, SetWallpaper, Wallpaper, WallpaperChunk, WallpaperQuery, WallpaperUpload,
};
use crate::web_sign_in::{BrowserLink, LinkedIdentity, Passkey, PasskeyTarget, StartWebSignIn};

pub trait Method {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned + Send + 'static;
    type Output: Serialize + DeserializeOwned + Send + 'static;
}

/// A method answered with a single response on a request connection.
pub trait Unary: Method {}

/// A method that turns its own connection into a stream once it succeeds.
pub trait Streaming: Method {}

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("unknown method {0:?}")]
    UnknownMethod(String),
    #[error("invalid parameters for {method}")]
    Params {
        method: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

/// What an entry of the table grants plugins (`plugin_api`).
macro_rules! exposure {
    (plugin($scope:ident, $access:ident, $api:literal)) => {
        Exposure::Plugin {
            scope: Scope::$scope,
            access: Access::$access,
            api: $api,
        }
    };
    (never) => {
        Exposure::Never
    };
}

macro_rules! is_streaming {
    (Unary) => {
        false
    };
    (Streaming) => {
        true
    };
}

/// Every entry ends with what it grants plugins: `plugin(<Scope>, <Access>, "<public name>")`
/// or `never`.
macro_rules! methods {
    (
        $(#[$call_meta:meta])*
        $call:ident: $kind:ident, $names:ident, $exposures:ident;
        $(
            $(#[doc = $doc:literal])*
            $name:literal => $marker:ident($params:ty) -> $output:ty,
                $exposure:ident $(($($argument:tt)*))?;
        )+
    ) => {
        $(
            $(#[doc = $doc])*
            #[derive(Debug)]
            pub enum $marker {}

            impl Method for $marker {
                const NAME: &'static str = $name;
                type Params = $params;
                type Output = $output;
            }

            impl $kind for $marker {}
        )+

        /// A decoded request, one variant per method.
        $(#[$call_meta])*
        #[derive(Debug)]
        pub enum $call {
            $($marker($params),)+
        }

        impl $call {
            pub fn decode(method: &str, params: Value) -> Result<Self, DecodeError> {
                match method {
                    $($name => serde_json::from_value(params)
                        .map(Self::$marker)
                        .map_err(|source| DecodeError::Params { method: $name, source }),)+
                    other => Err(DecodeError::UnknownMethod(other.to_owned())),
                }
            }

            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$marker(_) => $name,)+
                }
            }
        }

        pub const $names: &[&str] = &[$($name),+];

        pub(crate) const $exposures: &[Exposed] = &[$(Exposed {
            method: $name,
            stream: is_streaming!($kind),
            params: stringify!($params),
            output: stringify!($output),
            exposure: exposure!($exposure $(($($argument)*))?),
            docs: concat!($($doc, "\n"),*),
        }),+];
    };
}

methods! {
    Call: Unary, METHODS, METHOD_EXPOSURES;
    /// The daemon's version and folders, how many accounts it has and runs, and how many sessions
    /// are open; `recoveredFromCrash` when the daemon before it did not shut down cleanly.
    "system.status" => SystemStatus(()) -> view::SystemStatus,
        plugin(Settings, Read, "system.status");
    /// Whether someone is signed in and who, and since when the server could not be reached; also
    /// the server's announcements and a browser sign-in under way.
    "auth.status" => AuthStatusGet(()) -> AuthStatus, never;
    /// Whether sending a code needs Turnstile; never fails over the server, whose silence
    /// means it does.
    "auth.signInOptions" => AuthSignInOptions(()) -> SignInOptions, never;
    /// Sends an email code after the server checked the Turnstile token.
    "auth.sendCode" => AuthSendCode(SendAuthCode) -> (), never;
    /// Signs up with an email and the code sent to it, then signs in as `auth.login` does.
    "auth.register" => AuthRegister(RegisterAccount) -> AuthStatus, never;
    /// Signs in with an email and the code sent to it, ending a browser sign-in under way; this
    /// computer's accounts are then registered with the server.
    "auth.login" => AuthLogin(SignIn) -> AuthStatus, never;
    /// Signs out on this computer even if the server does not answer; running accounts then stop.
    "auth.logout" => AuthLogout(()) -> AuthStatus, never;
    /// Starts signing in in the system browser and answers where the browser should go;
    /// `auth.changed` follows with `webSignIn` waiting. Ends the one before, if any.
    "auth.startWebSignIn" => AuthStartWebSignIn(StartWebSignIn) -> BrowserLink, never;
    /// Stops waiting for the browser and forgets a failed sign-in in it.
    "auth.cancelWebSignIn" => AuthCancelWebSignIn(()) -> AuthStatus, never;
    /// The signed-in person's passkeys, oldest first.
    "auth.passkeys" => AuthPasskeys(()) -> Vec<Passkey>, never;
    /// Removes one of the signed-in person's passkeys from the server.
    "auth.removePasskey" => AuthRemovePasskey(PasskeyTarget) -> (), never;
    /// A one-time page for the system browser that adds a passkey.
    "auth.addPasskey" => AuthAddPasskey(()) -> BrowserLink, never;
    /// The GitHub and Google accounts the signed-in person signed in with.
    "auth.identities" => AuthIdentities(()) -> Vec<LinkedIdentity>, never;
    /// Changes the person's user name on the server: 1 to 32 characters, no control characters.
    "profile.update" => ProfileUpdate(UpdateProfile) -> AuthStatus, never;
    /// Sends the person's picture to the server as it is; `avatar_invalid` unless it is a PNG, JPEG
    /// or WebP file of at most 5 MB whose bytes match `mime`.
    "profile.setAvatar" => ProfileSetAvatar(SetAvatar) -> AuthStatus, never;
    /// Removes the person's picture from the server and from this computer.
    "profile.removeAvatar" => ProfileRemoveAvatar(()) -> AuthStatus, never;
    /// The update state as last known, without asking the server; `update.check` asks it.
    "update.status" => UpdateStatusGet(()) -> UpdateStatus, never;
    /// Asks the server now; answers once it answered (or failed).
    "update.check" => UpdateCheck(()) -> UpdateStatus, never;
    /// Starts downloading `latest` and answers at once; progress follows as `update.changed`.
    "update.download" => UpdateDownload(()) -> UpdateStatus, never;
    /// The downloaded, verified update, for the app shell that installs it; `not_found` when
    /// none is ready.
    "update.file" => UpdateFileGet(()) -> UpdateFile, never;
    /// The app shell could not apply the downloaded patch: it is dropped and the whole release
    /// downloads instead, as `update.download` does; `not_found` when no patch is ready.
    "update.withoutPatch" => UpdateWithoutPatch(()) -> UpdateStatus, never;
    /// Everything a client needs to show, for every account, in one answer.
    "system.snapshot" => SystemSnapshot(()) -> Snapshot, never;
    /// Answers before the daemon starts shutting down.
    "system.shutdown" => SystemShutdown(ShutdownParams) -> (), never;
    /// Checks what accounts need, from disk space to the terminal commands.
    "system.doctor" => SystemDoctor(()) -> Vec<Check>, plugin(Settings, Read, "system.doctor");
    /// What the app's data takes on disk, by category and account.
    "system.diskUsage" => SystemDiskUsage(()) -> DiskUsage,
        plugin(Settings, Read, "system.diskUsage");
    /// Gathers this computer's logs and reports for a bug report, cleaned of secrets, into a
    /// draft that stays on this computer; lists what could be attached.
    "feedback.prepare" => FeedbackPrepare(PrepareFeedback) -> FeedbackDraft, never;
    /// Adds a screenshot to a draft, re-encoded as PNG without its metadata.
    "feedback.addImage" => FeedbackAddImage(AddFeedbackImage) -> FeedbackImage, never;
    /// Removes a screenshot from a draft, deleting its file; nothing changes when it is not there.
    "feedback.removeImage" => FeedbackRemoveImage(FeedbackImageTarget) -> (), never;
    /// Sends the report with the chosen attachments; `feedback.progress` events follow until
    /// it answers. Refused with `auth_required` when nobody is signed in.
    "feedback.submit" => FeedbackSubmit(SubmitFeedback) -> FeedbackReceipt, never;
    /// Stops a sending report and forgets the draft and everything it gathered.
    "feedback.discard" => FeedbackDiscard(FeedbackTarget) -> (), never;
    /// Reports the accounts' Claude sent by itself with the built-in `cm-feedback` tool,
    /// newest first.
    "feedback.claudeList" => FeedbackClaudeList(()) -> Vec<ClaudeFeedbackSummary>, never;
    /// Exactly what one of them sent: its text, the files and the screenshots.
    "feedback.claudeGet" => FeedbackClaudeGet(ClaudeFeedbackTarget) -> ClaudeFeedback, never;
    /// The signed-in person's pages on the share server and how much of their allowance
    /// they take; `auth_required` when nobody is signed in.
    "sharePage.list" => SharePageList(()) -> SharePages,
        plugin(SharePages, Read, "sharePages.list");
    /// Turns a page's link off (kept, showing that it was turned off) or back on.
    "sharePage.setEnabled" => SharePageSetEnabled(SetSharePageEnabled) -> SharePage,
        plugin(SharePages, Write, "sharePages.setEnabled");
    /// When a page's link stops working by itself, or never.
    "sharePage.setExpiry" => SharePageSetExpiry(SetSharePageExpiry) -> SharePage,
        plugin(SharePages, Write, "sharePages.setExpiry");
    /// Deletes a page and its files from the server; the link stops working.
    "sharePage.delete" => SharePageDelete(SharePageTarget) -> (),
        plugin(SharePages, Write, "sharePages.delete");
    /// Whether the plugin store is shown, and whether this build can install from it;
    /// `store.changed` tells it when it is first known and each time it changes.
    "store.status" => StoreStatusGet(()) -> StoreStatus, never;
    /// A page of the store's catalog, most installed first unless another order is asked for.
    /// `store_closed` while the store is not open to the signed-in person, `auth_required` when
    /// nobody is signed in.
    "store.catalog" => StoreCatalogGet(StoreCatalogQuery) -> StoreCatalog, never;
    /// A plugin's page in the store; `plugin_unavailable` once it was taken off the store.
    "store.plugin" => StorePluginGet(StorePluginQuery) -> StorePluginPage, never;
    /// An icon, screenshot or publisher's avatar a catalog or page named, kept on this computer
    /// once fetched.
    "store.image" => StoreImageGet(StoreImageQuery) -> PluginImage, never;
    /// What changed in a version of a plugin, as its publisher wrote it, for the update panel;
    /// `not_found` (`what: version`) once the version is gone.
    "store.releaseNotes" => StoreReleaseNotesGet(StoreReleaseNotesQuery) -> StoreReleaseNotes,
        never;
    /// The signed-in person's rating of a plugin, and everyone's.
    "store.rating" => StoreRatingGet(StoreSlug) -> StoreRatingState, never;
    /// Rates a plugin, replacing the person's rating whole; `plugin_not_installed` unless they
    /// installed it on some computer once.
    "store.setRating" => StoreSetRating(SetStoreRating) -> StoreRatingState, never;
    /// Takes the person's rating back; nothing changes without one.
    "store.removeRating" => StoreRemoveRating(StoreSlug) -> StoreRatingState, never;
    /// The ratings with text, newest first.
    "store.ratings" => StoreRatingsGet(StoreRatingsQuery) -> StoreReviewPage, never;
    /// A plugin's comments, or the replies under one of them.
    "store.comments" => StoreCommentsGet(StoreCommentsQuery) -> StoreCommentPage, never;
    /// Comments on a plugin or replies to a comment or reply, answering it as lists show it.
    "store.addComment" => StoreAddComment(AddStoreComment) -> StoreComment, never;
    /// Deletes one of the person's own comments or replies; replies under it stay. Nothing
    /// changes when it is already gone.
    "store.removeComment" => StoreRemoveComment(StoreCommentTarget) -> (), never;
    /// Likes a comment or reply, or takes the like back.
    "store.likeComment" => StoreLikeComment(LikeStoreComment) -> StoreCommentLikes, never;
    /// Reports a plugin, comment, rating or member to Claude Manager; sending the same report
    /// again while it is open changes nothing.
    "store.report" => StoreReport(ReportToStore) -> (), never;
    /// The plugins on this computer, those removed in the last 7 days, and the auto-update
    /// switch; `plugin.changed` tells every change.
    "plugin.list" => PluginList(()) -> InstalledPlugins, never;
    /// What the install panel shows: the plugin's signed package is fetched and checked first,
    /// and what it may do comes from that document, never from the store's answer.
    "plugin.preview" => PluginPreviewGet(PreviewPlugin) -> PluginPreview, never;
    /// Installs the package `plugin.preview` showed, answering once it runs; `plugin.progress`
    /// events follow meanwhile.
    "plugin.install" => PluginInstall(InstallPlugin) -> (), never;
    /// Stops an install or update under way: it answers `cancelled`, and nothing changes.
    "plugin.cancel" => PluginCancel(PluginSlug) -> (), never;
    /// Stops and removes a plugin; its data stays 7 days for `plugin.restore`.
    "plugin.uninstall" => PluginUninstall(PluginTarget) -> (), never;
    /// Installs a plugin removed in the last 7 days again, with its data.
    "plugin.restore" => PluginRestore(PluginTarget) -> (), never;
    /// Turns a plugin off or on again; `plugin_blocked` to turn on one the blocklist stops.
    "plugin.setEnabled" => PluginSetEnabled(SetPluginEnabled) -> (), never;
    /// Asks the store for newer versions now.
    "plugin.checkUpdates" => PluginCheckUpdates(()) -> InstalledPlugins, never;
    /// Installs a plugin's newer version, answering once it runs; the version before comes
    /// back when the new one fails to start.
    "plugin.update" => PluginUpdate(PluginTarget) -> (), never;
    /// Whether plugins update by themselves while the app is idle.
    "plugin.setAutoUpdate" => PluginSetAutoUpdate(SetPluginAutoUpdate) -> (), never;
    /// The accounts an account-level plugin is attached to, whole.
    "plugin.setAccounts" => PluginSetAccounts(SetPluginAccounts) -> (), never;
    /// The shared folders a plugin's conversations may read, whole; its running conversations
    /// in a folder no longer picked stop.
    "plugin.setFolders" => PluginSetFolders(SetPluginFolders) -> (), never;
    /// The newest lines of a plugin's log, oldest first.
    "plugin.logs" => PluginLogs(PluginLogsQuery) -> Vec<PluginLogLine>, never;
    /// An installed plugin's icon, from its package.
    "plugin.icon" => PluginIcon(PluginTarget) -> PluginImage, never;
    /// The windows plugins want open (`docs/plugins.md`), for the app's shell to open and close;
    /// `plugin.windowsChanged` tells every change.
    "plugin.windows" => PluginWindowsGet(()) -> PluginWindows, never;
    /// A plugin's floating window is gone: the person closed it, or the app could not open it.
    /// Only the app's own program on this computer.
    "plugin.windowClosed" => PluginWindowClosed(ClosedFloatingWindow) -> (), never;
    /// A file of the pages of the version of a plugin that runs, for the app's shell to serve:
    /// only under `ui/` and listed in its signed document, else `not_found`.
    "plugin.uiFile" => PluginUiFileGet(PluginUiFileQuery) -> PluginUiFile, never;
    /// JSON text one of a plugin's pages sends the plugin; its answers come as
    /// `plugin.uiMessage` events.
    "plugin.uiCall" => PluginUiCallSend(PluginUiCall) -> (), never;
    /// The sessions official plugins asked for and that have not ended (`docs/plugins.md`
    /// 〈授權會話〉): someone else using Claude Manager on this computer.
    /// `plugin.grantsChanged` tells every change.
    "plugin.grants" => PluginGrantsGet(()) -> PluginGrants, never;
    /// The person's decision about a session. Only the app's own windows on this computer;
    /// `not_found` when it has ended. Refusing one that was allowed ends it.
    "plugin.grantAnswer" => PluginGrantAnswer(AnswerPluginGrant) -> (), never;
    /// Ends a session at once, its connections with it; nothing changes when it has ended.
    "plugin.grantEnd" => PluginGrantEndNow(PluginGrantTarget) -> (), never;
    /// This computer's records of the sessions of the last 90 days, newest first.
    "plugin.grantLog" => PluginGrantLogGet(PluginGrantLogQuery) -> Vec<PluginGrantRecord>, never;
    /// Developer mode on this computer: whether the person may use it, whether it is on, the
    /// build under way and the plugins loaded from folders; `plugin.devChanged` tells every
    /// change.
    "plugin.devStatus" => PluginDevStatus(()) -> DevStatus, never;
    /// Turns developer mode on once the system verified the person (`presence_unavailable`
    /// when this computer has nothing to verify with), or off, which stops the plugins loaded
    /// from folders and keeps their data. Only for developers at the store (`not_developer`).
    "plugin.devSetEnabled" => PluginDevSetEnabled(SetDevMode) -> DevStatus, never;
    /// Checks, builds and packs the plugin in a folder with the bundled cm-plugin, answering
    /// once it is done with what installing it does, or what went wrong; `busy` while another
    /// build runs.
    "plugin.devBuild" => PluginDevBuild(DevBuildRequest) -> DevBuildResult, never;
    /// Stops the build under way; nothing changes.
    "plugin.devCancel" => PluginDevCancel(()) -> (), never;
    /// Installs a build that `plugin.devBuild` or a waiting reload showed, the way store plugins
    /// are installed, and answers once it runs.
    "plugin.devInstall" => PluginDevInstall(DevInstall) -> (), never;
    /// Builds a plugin's folder again and switches to the new version, unless it may do more,
    /// which waits for `plugin.devInstall`; a failed build leaves the version that runs.
    "plugin.devReload" => PluginDevReload(PluginTarget) -> DevBuildResult, never;
    /// Whether a change in a plugin's folder builds and reloads it by itself.
    "plugin.devSetAutoReload" => PluginDevSetAutoReload(SetDevAutoReload) -> (), never;
    /// Removes a plugin loaded from a folder, with its data or keeping it for the next load.
    "plugin.devRemove" => PluginDevRemove(RemoveDevPlugin) -> (), never;
    /// A plugin's log after a line already shown, for following it live; any plugin, in
    /// developer mode.
    "plugin.devLogs" => PluginDevLogs(DevLogsQuery) -> DevLogs, never;
    /// What a plugin called, what was refused, what it costs and which events it got; any
    /// plugin, in developer mode.
    "plugin.devUsage" => PluginDevUsage(PluginTarget) -> PluginUsage, never;
    /// One of the local developer tools (`dev_plugin_*`, `docs/plugins.md`) that
    /// `cm plugins mcp` relays, answered as MCP's `tools/call` carries it: a refusal is a
    /// sentence for Claude to pass on, never an error.
    "plugin.devTool" => PluginDevTool(DevToolCall) -> DevToolAnswer, never;
    /// The person's newest application to be a developer at the store, and the developer they
    /// are once one was approved.
    "developer.application" => DeveloperApplicationGet(()) -> DeveloperApplicationState, never;
    /// Applies to be a developer at the store (`application_pending`, `already_developer`,
    /// `store_suspended`).
    "developer.apply" => DeveloperApply(ApplyAsDeveloper) -> DeveloperApplicationState, never;
    /// The developer's keys for Claude Code outside the app, the newest first, revoked and
    /// expired ones too; never a key itself.
    "developer.keys" => DeveloperKeysGet(()) -> Vec<DeveloperKey>, never;
    /// Makes a developer key: the only answer that ever holds the key (`too_many_keys`).
    "developer.createKey" => DeveloperCreateKey(NewDeveloperKey) -> CreatedDeveloperKey, never;
    /// Revokes a developer key; it stops working at once.
    "developer.revokeKey" => DeveloperRevokeKey(DeveloperKeyTarget) -> DeveloperKey, never;
    /// The developer, and the links and picture the store's plugin pages show by their name.
    "developer.profile" => DeveloperProfileGet(()) -> DeveloperProfileState, never;
    /// Changes the developer's links: `https://` on a domain name only, checked before anything
    /// is sent (`invalid_request` with `field`).
    "developer.updateProfile" => DeveloperUpdateProfile(UpdateDeveloperProfile) -> DeveloperProfile,
        never;
    /// Reads a picture on this computer and sends it as the developer's avatar; `avatar_invalid`
    /// unless it is a PNG, JPEG or WebP of at most 5 MB and 8192 × 8192 pixels, sending nothing.
    "developer.setAvatar" => DeveloperSetAvatar(SetDeveloperAvatar) -> DeveloperProfile, never;
    /// Takes the developer's avatar off; nothing changes without one.
    "developer.removeAvatar" => DeveloperRemoveAvatar(()) -> DeveloperProfile, never;
    /// Stops everything and deletes every account, proxy, shared folder, and preference.
    /// Downloaded components stay.
    "system.reset" => SystemReset(ResetParams) -> (), never;
    /// Events follow on the same connection, starting with a snapshot.
    "events.subscribe" => EventsSubscribe(SubscribeParams) -> (), never;
    /// Every account, in the person's order.
    "instance.list" => InstanceList(()) -> Vec<InstanceView>,
        plugin(AccountsRead, Read, "accounts.list");
    /// One account, named by its id, slot number, command (such as `claude2`) or name.
    "instance.get" => InstanceGet(InstanceTarget) -> InstanceView,
        plugin(AccountsRead, Read, "accounts.get");
    /// Adds an account, stopped; `auth_required` when nobody is signed in, creating nothing. Made
    /// even while the server can't be reached; the next sync registers it there.
    "instance.create" => InstanceCreate(NewInstance) -> InstanceView,
        plugin(AccountsControl, Write, "accounts.create");
    /// Changes the fields given; resources and hardware wait for the next start (`pendingRestart`).
    /// A new proxy, time zone or locale applies at once.
    "instance.update" => InstanceUpdate(UpdateInstance) -> InstanceView,
        plugin(AccountsControl, Write, "accounts.update");
    /// Stops the account and deletes it with its files; `confirm` must be its command, else
    /// `confirmation_mismatch`. With `deleteProxy`, its proxy goes too if no other account uses it.
    "instance.delete" => InstanceDelete(DeleteInstance) -> (), never;
    /// Keeps a square of the picture as the account's avatar, re-encoded as a 512-pixel PNG
    /// without metadata; `avatar_invalid` for what it can't read, changing nothing.
    "instance.setAvatar" => InstanceSetAvatar(SetInstanceAvatar) -> InstanceView,
        plugin(AccountsControl, Write, "accounts.setAvatar");
    /// Goes back to the account's initial on its color.
    "instance.clearAvatar" => InstanceClearAvatar(InstanceTarget) -> InstanceView,
        plugin(AccountsControl, Write, "accounts.clearAvatar");
    /// The account's picture, `null` when it has none.
    "instance.avatar" => InstanceAvatarGet(InstanceTarget) -> Option<InstanceAvatar>,
        plugin(AccountsRead, Read, "accounts.avatar");
    /// Starts the account; with `wait`, answers once it runs or failed to start.
    "instance.start" => InstanceStart(StartInstance) -> InstanceStatus,
        plugin(AccountsControl, Write, "accounts.start");
    /// Stops the account and answers once it has stopped; a start under way is called off.
    /// `force` skips the graceful shutdown.
    "instance.stop" => InstanceStop(StopInstance) -> InstanceStatus,
        plugin(AccountsControl, Write, "accounts.stop");
    /// Stops the account gracefully and starts it again; with `wait`, answers once it runs or
    /// failed to start.
    "instance.restart" => InstanceRestart(StartInstance) -> InstanceStatus,
        plugin(AccountsControl, Write, "accounts.restart");
    /// Stops every account at once, answering once all stopped; `force` skips the graceful
    /// shutdown.
    "instance.stopAll" => InstanceStopAll(StopAll) -> (),
        plugin(AccountsControl, Write, "accounts.stopAll");
    /// The terminal sessions attached to the account, with each one's kind, folder and origin.
    "instance.sessions" => InstanceSessions(InstanceTarget) -> Vec<SessionInfo>,
        plugin(AccountsRead, Read, "accounts.sessions");
    /// What the account's Linux costs this computer now: CPU, memory, disk; the app asks every
    /// few seconds while the account is on screen. Never starts Linux.
    "instance.usage" => InstanceUsageGet(UsageQuery) -> InstanceUsage,
        plugin(AccountsRead, Read, "accounts.usage");
    /// The account's 5-hour and weekly usage as Claude Code last reported it while the account
    /// worked; each window not read since it reset is `null`. Never starts the account.
    "instance.quota" => InstanceQuotaGet(InstanceTarget) -> InstanceQuota,
        plugin(AccountsRead, Read, "accounts.quota");
    /// Moves a stopped account's Linux disk to another place and answers once that is checked and
    /// the move waits its turn; `busy` while the account is up or has sessions. Its state is
    /// `moving` until `instance.moveDisk.ended`.
    "instance.moveDisk" => InstanceMoveDisk(MoveDisk) -> (), never;
    /// Calls the account's move off while nothing has changed yet (`DiskMoveStage`); it then ends
    /// with `cancelled`. Nothing happens later, or when no move is under way.
    "instance.moveDisk.cancel" => InstanceMoveDiskCancel(InstanceTarget) -> (), never;
    /// Goes back to where the disk was before its last move while that loses nothing
    /// (`InstanceStatus.oldDisk`, `canGoBack`), and deletes the copy.
    "instance.moveDisk.back" => InstanceMoveDiskBack(InstanceTarget) -> (), never;
    /// Deletes the files the last move left where the disk was (`InstanceStatus.oldDisk`) now;
    /// the account can't go back then.
    "instance.moveDisk.removeOld" => InstanceMoveDiskRemoveOld(InstanceTarget) -> (), never;
    /// Leaves the files of the last move that another computer used since
    /// (`InstanceStatus.oldDisk`, `isUsedElsewhere`) where they are for good and shows them no
    /// more, once the account can't go back to them.
    "instance.moveDisk.keepOld" => InstanceMoveDiskKeepOld(InstanceTarget) -> (), never;
    /// `~/.claude/CLAUDE.md` inside the account's Linux; `instance_not_running` unless it
    /// runs. Never starts it.
    "instructions.get" => InstructionsGet(InstanceTarget) -> ClaudeInstructions,
        plugin(AccountsRead, Read, "instructions.get");
    /// Saves `~/.claude/CLAUDE.md` if it still holds the given revision; never starts Linux.
    "instructions.set" => InstructionsSet(SetClaudeInstructions) -> ClaudeInstructions, never;
    /// The real machines an account's hardware profile can be built from, for this host.
    "hardware.presets" => HardwarePresets(()) -> Vec<PresetSummary>,
        plugin(AccountsRead, Read, "hardware.presets");
    /// The launch options an account can turn on for its `claude` sessions.
    "claude.launchOptions" => ClaudeLaunchOptions(()) -> Vec<ClaudeLaunchOption>,
        plugin(AccountsRead, Read, "claude.launchOptions");
    /// The models and efforts the account's Claude Code offers, as last read; an old list is
    /// read again behind the answer (`claude.modelsChanged`). Never starts Linux.
    "claude.models" => ClaudeModelsGet(ClaudeModelsQuery) -> ClaudeModels, never;
    /// Signs Claude Code in to an engine's account in the account's browser (`docs/engines.md`);
    /// `engine.authorization` tells how it goes. Only the app's windows may (`gui`).
    "engine.authorize" => EngineAuthorize(AuthorizeEngine) -> EngineAuthorization, never;
    /// The code the page shows.
    "engine.submitCode" => EngineSubmitCode(SubmitEngineCode) -> EngineAuthorization, never;
    /// Opens its page in the account's browser again.
    "engine.openPage" => EngineOpenPage(EngineAuthorizationTarget) -> BrowserStatus, never;
    /// Gives it up; one that ended is left as it is.
    "engine.cancel" => EngineCancel(EngineAuthorizationTarget) -> (), never;
    /// Reads the account's sign-ins now; `instance_not_running` unless it runs.
    "engine.refresh" => EngineRefresh(InstanceTarget) -> ClaudeEngines, never;
    /// Signs Claude Code out of the account of `engine`, as `claude auth logout` does; a
    /// conversation that runs with it is the person's to end. Claude Desktop is not touched.
    "engine.signOut" => EngineSignOut(SignOutEngine) -> ClaudeEngines, never;
    /// Puts off what `engine.offer` asks. Only the app's windows may (`gui`).
    "engine.declineOffer" => EngineDeclineOffer(DeclineEngineOffer) -> (), never;
    /// Gives the account Claude or Codex as well; one it already has changes nothing, but that a
    /// failed installation is tried again. A running Linux installs it behind the answer
    /// (`InstanceStatus.setup`, `InstanceStatus.codex`), a stopped one at its next start; never
    /// starts Linux.
    "instance.addProvider" => InstanceAddProvider(AddProvider) -> InstanceView, never;
    /// Takes Claude or Codex from the account and out of its Linux, which starts for it. Refused
    /// (`reason`) for the only one it has (`only_provider`), while a conversation with it is at
    /// work (`conversations_running`), while a 協作 card of its still has unfinished tasks
    /// (`crew_member`), and while it is at a goal it leads (`crew_lead`, the goal's title in
    /// `goalTitle`). After `claude_not_removed` or `codex_not_removed` the account has it still,
    /// and asking again goes on from there.
    "instance.removeProvider" => InstanceRemoveProvider(RemoveProvider) -> InstanceView, never;
    /// Signs the account's Codex in; starts Linux. How it goes is in
    /// `InstanceStatus.codex.signingIn`. Only the app's windows may (`gui`).
    "codex.signIn" => CodexSignInStart(SignInToCodex) -> CodexStatus, never;
    /// Opens the page of the sign-in under way in the account's browser again.
    "codex.openSignInPage" => CodexOpenSignInPage(InstanceTarget) -> BrowserStatus, never;
    /// Gives the sign-in up; nothing happens when none is under way.
    "codex.cancelSignIn" => CodexCancelSignIn(InstanceTarget) -> (), never;
    /// Signs the account's Codex out, as `codex logout` does. Claude's sign-ins are not touched.
    "codex.signOut" => CodexSignOut(InstanceTarget) -> CodexStatus, never;
    /// Reads who is signed in to Codex, its models and its quota now; `instance_not_running`
    /// unless the account runs.
    "codex.refresh" => CodexRefresh(InstanceTarget) -> CodexStatus, never;
    /// The models and efforts the account's Codex offers, as last read. Never starts Linux.
    "codex.models" => CodexModelsGet(InstanceTarget) -> CodexModels, never;
    /// `~/.codex/AGENTS.md` inside the account's Linux, which every conversation with its Codex
    /// follows; as `instructions.get` in all else.
    "codex.instructions" => CodexInstructionsGet(InstanceTarget) -> ClaudeInstructions, never;
    /// Saves it, as `instructions.set` does Claude Code's.
    "codex.saveInstructions" => CodexInstructionsSet(SetClaudeInstructions) -> ClaudeInstructions,
        never;
    /// Opens the Google Chrome of the account's Linux, at `url` if given; while Chrome is not open
    /// yet, the page waits for it. Always answers `stopped`: no browser of the account runs on
    /// this computer.
    "browser.open" => BrowserOpen(OpenBrowser) -> BrowserStatus,
        plugin(Browser, Write, "browser.open");
    /// The same for a file on this computer, for the app's own use: a regular file inside a folder
    /// the account sees, links followed. The daemon makes the `file://` address itself; anything
    /// else is `invalid_request`.
    "browser.openFile" => BrowserOpenFile(OpenBrowserFile) -> BrowserStatus, never;
    /// Changes nothing and answers `stopped`: no browser of the account runs on this computer.
    "browser.close" => BrowserClose(InstanceTarget) -> BrowserStatus,
        plugin(Browser, Write, "browser.close");
    /// Always `stopped`: no browser of the account runs on this computer.
    "browser.status" => BrowserStatusGet(InstanceTarget) -> BrowserStatus,
        plugin(Browser, Read, "browser.status");
    /// Always `isInstalled: false`: no browser of the account runs on this computer.
    "browser.claudeExtension" => BrowserClaudeExtension(InstanceTarget) -> ClaudeExtensionStatus,
        plugin(Browser, Read, "browser.claudeExtension");
    /// Refused with `invalid_request`: the account's browser is Google Chrome in its Linux, which
    /// has no local services.
    "browser.localServices.list" => BrowserLocalServicesList(BrowserLocalServicesQuery) -> Vec<BrowserLocalService>,
        plugin(Browser, Read, "browser.localServices.list");
    /// Refused with `invalid_request`, as `browser.localServices.list` is.
    "browser.localServices.set" => BrowserLocalServiceSet(SetBrowserLocalService) -> BrowserLocalService,
        plugin(Browser, Write, "browser.localServices.set");
    /// Refused with `invalid_request`, as `browser.localServices.list` is.
    "browser.localServices.remove" => BrowserLocalServiceRemove(RemoveBrowserLocalService) -> (),
        plugin(Browser, Write, "browser.localServices.remove");
    /// Every proxy but those the company manages, by name, without secrets.
    "proxy.list" => ProxyList(()) -> Vec<Proxy>, plugin(Proxies, Read, "proxies.list");
    /// Saves a SOCKS5 proxy from its address, or any proxy from `link`, a share link or Xray
    /// outbound JSON; giving both is refused.
    "proxy.create" => ProxyCreate(NewProxy) -> Proxy, never;
    /// Changes the fields given; a new `link` replaces the whole proxy. Accounts using it switch at
    /// once. `proxy_managed` for one the company manages.
    "proxy.update" => ProxyUpdate(UpdateProxy) -> Proxy, never;
    /// Deletes the proxy; refused with `proxy_in_use` while an account or SSH server uses it.
    "proxy.delete" => ProxyDelete(ProxyTarget) -> (), plugin(Proxies, Write, "proxies.delete");
    /// Asks for the exit address through a saved proxy.
    "proxy.test" => ProxyTest(ProxyTarget) -> ProxyCheck, plugin(Proxies, Write, "proxies.test");
    /// The app's own look, every few minutes and for an account that is about to be made: as
    /// `proxy.test`, but Claude's site is asked only when it is time to.
    "proxy.recheck" => ProxyRecheck(RecheckProxy) -> ProxyCheck, never;
    /// Asks for the exit address through proxy settings that are not saved yet.
    "proxy.testDraft" => ProxyTestDraft(DraftProxy) -> ProxyCheck, never;
    /// Reads a share link or Xray outbound JSON without saving it.
    "proxy.parseLink" => ProxyParseLink(ProxyLink) -> ProxyLinkPreview,
        plugin(Proxies, Read, "proxies.parseLink");
    /// Every shared folder, with its state and the accounts that see it.
    "folder.list" => FolderList(()) -> Vec<FolderView>, plugin(Folders, Read, "folders.list");
    /// Shares a folder with more accounts; new ones may change it, others keep what they may do. A
    /// folder that holds shared ones fails with `folder_contains_shared` unless `replace`.
    "folder.add" => FolderAdd(AddFolder) -> FolderView, plugin(Folders, Write, "folders.add");
    /// Sets which accounts see the folder; new ones may change it, others keep what they may do.
    "folder.setAccess" => FolderSetAccess(SetFolderAccess) -> FolderView,
        plugin(Folders, Write, "folders.setAccess");
    /// Lets one account that sees the folder change it, or only read it.
    "folder.setReadOnly" => FolderSetReadOnly(SetFolderReadOnly) -> FolderView,
        plugin(Folders, Write, "folders.setReadOnly");
    /// Stops sharing the folder; nothing on disk is deleted.
    "folder.remove" => FolderRemove(FolderTarget) -> (), plugin(Folders, Write, "folders.remove");
    /// Shares a changed folder again, accepting what is now at its path.
    "folder.refresh" => FolderRefresh(FolderTarget) -> FolderView,
        plugin(Folders, Write, "folders.refresh");
    /// Which folder shared with the account holds the path; if none, `suggestion` is what to share:
    /// its git repository's root or the path itself. Changes nothing.
    "folder.check" => FolderCheck(CheckFolder) -> view::FolderCheck,
        plugin(Folders, Read, "folders.check");
    /// The account's own folder on this computer ("This computer"), made and shared with that
    /// account alone the first time; the same folder every time after.
    "folder.workspace" => FolderWorkspace(InstanceTarget) -> FolderView,
        plugin(Folders, Write, "folders.workspace");
    /// The app's preferences, as `prefs.changed` carries them.
    "prefs.get" => PrefsGet(()) -> Preferences, plugin(Settings, Read, "prefs.get");
    /// Changes only the fields given and answers with all preferences; `prefs.changed` follows.
    "prefs.update" => PrefsUpdate(PreferencesPatch) -> Preferences,
        plugin(Settings, Write, "prefs.update");
    /// Agrees, or stops agreeing, that between accounts of one organization the app copies a
    /// conversation another of them started to the one going on with it, instead of leaving
    /// Claude Code's question to the person (`crossAccountConsents`, `docs/cross-account.md`).
    /// Only the app's windows call it. Answers with all preferences; `prefs.changed` follows.
    "crossAccount.setConsent" => CrossAccountSetConsent(SetCrossAccountConsent) -> Preferences,
        never;
    /// Starts sending a picture for the wallpaper, too large for one frame; `avatar_invalid`
    /// when it is empty or larger than `MAX_WALLPAPER_INPUT_BYTES`.
    "wallpaper.beginUpload" => WallpaperBeginUpload(BeginWallpaperUpload) -> WallpaperUpload,
        plugin(Settings, Write, "wallpaper.beginUpload");
    /// The next bytes of an upload, in order.
    "wallpaper.uploadChunk" => WallpaperUploadChunk(WallpaperChunk) -> (),
        plugin(Settings, Write, "wallpaper.uploadChunk");
    /// Keeps a whole upload as the app's wallpaper, re-encoded as a JPEG of at most
    /// `WALLPAPER_MAX_EDGE` pixels without metadata; `prefs.changed` carries its version once
    /// it is in place. `avatar_invalid` for what it can't read, changing nothing.
    "wallpaper.set" => WallpaperSet(SetWallpaper) -> Preferences,
        plugin(Settings, Write, "wallpaper.set");
    /// Removes the wallpaper; nothing changes when there is none.
    "wallpaper.clear" => WallpaperClear(()) -> Preferences,
        plugin(Settings, Write, "wallpaper.clear");
    /// The wallpaper as a JPEG, scaled down to `maxEdge` when given; `null` when there is none.
    "wallpaper.get" => WallpaperGet(WallpaperQuery) -> Option<Wallpaper>,
        plugin(Settings, Read, "wallpaper.get");
    /// Asks the login shell what each command name runs.
    "shortcuts.status" => ShortcutsStatus(()) -> ShortcutStatus, never;
    /// Never replaces anything that is not a Claude Manager link; reports `shortcut_conflict`.
    "shortcuts.install" => ShortcutsInstall(InstallShortcuts) -> ShortcutStatus, never;
    /// Removes only Claude Manager's own links and `PATH` block.
    "shortcuts.uninstall" => ShortcutsUninstall(()) -> ShortcutStatus,
        plugin(Settings, Write, "shortcuts.uninstall");
    /// Every place accounts' Linux disks are or may go, with its free space and its accounts.
    "diskLocation.list" => DiskLocationList(()) -> DiskLocations, never;
    /// Whether accounts' Linux disks could go in a folder; changes nothing.
    /// `disk_location_unusable` says why not. The first look at a disk may wait for the person to
    /// answer macOS's question about it.
    "diskLocation.check" => DiskLocationCheck(CheckDiskFolder) -> DiskFolderCheck, never;
    /// Looks at every place now rather than within seconds; accounts whose place is back can
    /// start again.
    "diskLocation.recheck" => DiskLocationRecheck(()) -> DiskLocations, never;
    /// Has new accounts' disks go elsewhere, checked as `diskLocation.check` does and made ready;
    /// existing accounts stay where they are.
    "diskLocation.setDefault" => DiskLocationSetDefault(SetDefaultDiskLocation) -> DiskLocations, never;
    /// Finds a place whose disk has another drive letter or name now; every account there can
    /// start again. `disk_location_unusable` (`not_here`) unless the folder holds that place.
    "diskLocation.relocate" => DiskLocationRelocate(RelocateDisks) -> DiskLocations, never;
    /// Writes an encrypted backup of the settings; never replaces a file without `overwrite`.
    "backup.create" => BackupCreate(CreateBackup) -> BackupCreated, never;
    /// Says what a backup holds, changing nothing; `backup_wrong_password` for a wrong password.
    "backup.inspect" => BackupInspect(OpenBackup) -> BackupSummary, never;
    /// Refused with `busy` while any account is up. Restoring the same file again changes
    /// nothing more.
    "backup.restore" => BackupRestore(OpenBackup) -> RestoreReport, never;
    /// Writes an encrypted copy of a stopped account; `busy` while it runs. `withoutBrowser`
    /// changes nothing. Never replaces a file without `overwrite`.
    "account.archive.create" => AccountArchiveCreate(CreateAccountArchive) -> AccountArchiveCreated,
        never;
    /// Decrypts and checks a whole account copy without unpacking it, and says what it holds.
    "account.archive.inspect" => AccountArchiveInspect(OpenAccountArchive) -> AccountArchiveSummary,
        never;
    /// Adds the copied account, stopped, renamed if its name is taken; `account_archive_conflict`
    /// when this computer has it already. Its folders are listed in `externalFolders`, not shared.
    "account.archive.import" => AccountArchiveImport(OpenAccountArchive) -> AccountArchiveImported,
        never;
    /// Stops the named export, inspection or import; it then fails with `cancelled`. An import
    /// that is already adding the account finishes. Nothing happens when it already ended.
    "account.archive.cancel" => AccountArchiveCancel(ArchiveOperationTarget) -> (), never;
    /// Each component, such as the Linux base image, with its state, version and size.
    "components.list" => ComponentsList(()) -> Vec<ComponentInfo>,
        plugin(Settings, Read, "components.list");
    /// Starts installing the newest version and answers at once; `component.changed`
    /// events follow.
    "components.install" => ComponentsInstall(InstallComponent) -> ComponentInfo, never;
    /// Stops the install under way unless only unpacking is left; what was downloaded is kept to
    /// resume. Nothing happens when none runs.
    "components.cancel" => ComponentsCancel(ComponentTarget) -> ComponentInfo, never;
    /// Accounts that already exist keep working; new ones need the component again.
    "components.remove" => ComponentsRemove(ComponentTarget) -> ComponentInfo, never;
    /// Drops a sign-in page Claude Code asked to open; `login.finished` follows with `dismissed`.
    /// Nothing changes when it is already over.
    "login.dismiss" => LoginDismiss(LoginTarget) -> (), never;
    /// What the git guard took out of shared repositories, newest first.
    "guard.list" => GuardList(()) -> Vec<GuardItem>, plugin(Folders, Read, "guard.list");
    /// Puts back what the git guard took out, only if the file is still as it left it.
    "guard.restore" => GuardRestore(GuardTarget) -> GuardItem, never;
    /// This computer's MCP servers offered to the accounts' Claude Code, read afresh.
    "mcp.list" => McpList(()) -> McpServers, never;
    /// Turns a server on or off for one account; sessions started afterwards follow.
    "mcp.setEnabled" => McpSetEnabled(SetMcpEnabled) -> McpServer, never;
    /// Adds a server in Claude Manager; refused with `invalid_request` for a name in use.
    "mcp.add" => McpAdd(NewMcpServer) -> McpServer, never;
    /// Removes a server added in Claude Manager; the ones configured in Claude Code can only
    /// be turned off.
    "mcp.remove" => McpRemove(McpServerTarget) -> (), plugin(Mcp, Write, "mcp.remove");
    /// Permissions the `host` server needs on this computer, and the accounts using it now.
    "host.status" => HostStatus(()) -> HostControlStatus, never;
    /// Ends every account's control of this computer at once, with what it started there.
    "host.stop" => HostStop(()) -> (), never;
    /// This computer's memory and processors, and the agents' runs on it: the lineup's "this
    /// computer" reading, asked every 2 seconds while it is on screen.
    "host.usage" => HostUsageGet(()) -> HostUsage, plugin(CrewRead, Read, "host.usage");
    /// Every forwarding rule, with whether it listens now and, if it failed, why.
    "port.list" => PortList(()) -> Vec<PortForward>, plugin(Ssh, Read, "ports.list");
    /// This computer's private IPv4 addresses that a rule may listen on besides `127.0.0.1`.
    "port.interfaces" => PortInterfaces(()) -> Vec<PortInterface>,
        plugin(Ssh, Read, "ports.interfaces");
    /// Forwards a port of this computer to one in the account's Linux, only while the account runs;
    /// never starts it. Refusals are `invalid_request` with a `reason`, such as `port_in_use`.
    "port.add" => PortAdd(NewPortForward) -> PortForward, plugin(Ssh, Write, "ports.add");
    /// Replaces a rule's address, ports and switch, checked as `port.add` does; the account stays.
    "port.update" => PortUpdate(UpdatePortForward) -> PortForward,
        plugin(Ssh, Write, "ports.update");
    /// Deletes the rule and stops listening on its port.
    "port.remove" => PortRemove(PortForwardTarget) -> (), plugin(Ssh, Write, "ports.remove");
    /// Every account, with whether this computer's `ssh` may reach its Linux.
    "ssh.list" => SshList(()) -> Vec<SshAccess>, plugin(Ssh, Read, "ssh.list");
    /// Adds the account to the user's SSH settings. Refused with `ssh_alias_conflict`,
    /// `ssh_config_not_writable` or `ssh_client_missing`, changing nothing.
    "ssh.enable" => SshEnable(InstanceTarget) -> SshAccess, never;
    /// Takes the account out of the user's SSH settings and ends its connections.
    "ssh.disable" => SshDisable(InstanceTarget) -> SshAccess, plugin(Ssh, Write, "ssh.disable");
    /// Signs in with this computer's `ssh`; never starts the account.
    "ssh.test" => SshTest(InstanceTarget) -> SshAccessTest, plugin(Ssh, Write, "ssh.test");
    /// Every registered SSH server, by name.
    "sshServer.list" => SshServerList(()) -> Vec<SshServer>, plugin(Ssh, Read, "sshServers.list");
    /// Registers a server; refused with `name_taken`, `invalid_host`, `invalid_port`,
    /// `ssh_key_invalid`, `ssh_key_passphrase_required` or, when `generate` installs its key,
    /// any error of signing in, saving nothing.
    "sshServer.add" => SshServerAdd(NewSshServer) -> SshServer,
        plugin(Ssh, Write, "sshServers.add");
    /// Replaces the server's settings; open connections made with the old ones are closed.
    "sshServer.update" => SshServerUpdate(UpdateSshServer) -> SshServer, never;
    /// Forgets the server and its secret, ending what uses it. Refused with
    /// `ssh_server_in_use` while another server jumps through it.
    "sshServer.remove" => SshServerRemove(SshServerTarget) -> (),
        plugin(Ssh, Write, "sshServers.remove");
    /// Which accounts' Claude may use the server; their new calls follow at once.
    "sshServer.setAccess" => SshServerSetAccess(SetSshServerAccess) -> SshServer,
        plugin(Ssh, Write, "sshServers.setAccess");
    /// Connects and signs in without saving anything, unless the user accepted a new host key
    /// for a saved server. Failures come back in the result, not as an error.
    "sshServer.test" => SshServerTest(TestSshServer) -> SshTestResult, never;
    /// Adds the server's key to its `authorized_keys` by signing in once with a password.
    "sshServer.installKey" => SshServerInstallKey(InstallSshKey) -> SshServer, never;
    /// The hosts of the user's `~/.ssh/config` that can be imported.
    "sshServer.scanConfig" => SshServerScanConfig(()) -> Vec<SshConfigHost>, never;
    /// Registers hosts of `~/.ssh/config`, each on its own; one failure does not stop the rest.
    "sshServer.import" => SshServerImport(ImportSshServers) -> Vec<SshImportResult>, never;
    /// What each server is doing now: pooled connections, jobs, transfers, forwarded ports.
    "sshServer.activity" => SshServerActivityList(()) -> Vec<SshServerActivity>,
        plugin(Ssh, Read, "sshServers.activity");
    /// Closes a forwarded port an account's Claude opened.
    "sshServer.closeForward" => SshServerCloseForward(SshForwardTarget) -> (),
        plugin(Ssh, Write, "sshServers.closeForward");
    /// Where a conversation is open right now: this computer's own Claude Code and the
    /// running accounts. Places that cannot be asked in time are left out.
    "conversations.inUse" => ConversationsInUse(ConversationTarget) -> Vec<OpenConversation>,
        plugin(ChatRead, Read, "conversations.inUse");
    /// Which account started each of these conversations, for those an account started.
    /// Refused with `invalid_request` past `MAX_ORIGIN_QUERY` sessions.
    "conversations.origins" => ConversationsOrigins(ConversationOriginsQuery) -> Vec<ConversationOrigin>,
        plugin(ChatRead, Read, "conversations.origins");
    /// Every account's conversation sync: whether it runs, how many projects' conversations the
    /// account sees, and why not when it fails. One account that cannot be asked does not fail
    /// the answer.
    "conversations.status" => ConversationsStatus(()) -> Vec<ConversationSyncStatus>,
        plugin(ChatRead, Read, "conversations.status");
    /// The titles the person gave the account's conversations and which are pinned.
    "conversations.labels" => ConversationsLabels(InstanceTarget) -> ConversationLabels,
        plugin(ChatRead, Read, "conversations.labels");
    /// Gives a conversation the person's own title, or takes it away; Claude Code's files are
    /// not touched. `invalid_request` for a session that is not a Claude Code session id, or a
    /// title longer than `MAX_CONVERSATION_TITLE` characters or with control characters.
    "conversations.rename" => ConversationsRename(RenameConversation) -> ConversationLabels,
        plugin(ChatSend, Write, "conversations.rename");
    /// Pins a conversation to the top of the account's list, after those pinned before it.
    "conversations.pin" => ConversationsPin(PinConversation) -> ConversationLabels,
        plugin(ChatSend, Write, "conversations.pin");
    /// Deletes a conversation for good: its record and the files that belong to it alone, in
    /// this computer's conversation library or the account's own conversations and in Linux,
    /// with its title and pin. `instance_not_running` unless the account's Linux runs;
    /// `conversation_in_use` while it is open on this computer, in another account, or (unless
    /// `stop`) in this account's Linux; `not_found` when nothing of it is left.
    "conversations.delete" => ConversationsDelete(DeleteConversation) -> ConversationDeleted, never;
    /// Goes on with a conversation in the account's Claude Desktop: ends it wherever the
    /// account's Linux runs it, except in Claude Desktop, then hands it over and says what
    /// Claude Desktop made of it. Nothing is ended when it is refused: `instance_not_running`
    /// unless the account's Linux runs, `not_found` (`app`) unless its Claude Desktop is open,
    /// `conversation_in_use` while it is open on this computer or in another account, or
    /// (unless `stop`) at work in this one, and `invalid_request` (`reason`) for a crew's
    /// conversation or one a plugin's `claude` still runs.
    "conversations.continueInDesktop" => ConversationsContinueInDesktop(ContinueInDesktop) -> ContinuedInDesktop,
        never;
    /// Every conversation the account has: on this computer while conversation sync is on (also
    /// while its Linux is stopped), else from its Linux, or the last list Linux gave while it
    /// does not run. Grouped by project folder in the person's order, with sub-session links.
    "conversations.index" => ConversationsIndex(InstanceTarget) -> ConversationIndex,
        plugin(ChatRead, Read, "conversations.index");
    /// Puts the account's project folders in the person's order; `invalid_request` past
    /// `MAX_ARRANGED_PROJECTS`, for a path longer than `MAX_PROJECT_PATH` or named twice.
    "conversations.arrangeProjects" => ConversationsArrangeProjects(ArrangeProjects) -> (),
        plugin(ChatSend, Write, "conversations.arrangeProjects");
    /// Records which conversation a sub-session was started from, or forgets it.
    /// `invalid_request` for ids that are not Claude Code session ids, or a link to itself.
    "conversations.link" => ConversationsLink(LinkConversation) -> (),
        plugin(ChatSend, Write, "conversations.link");
    /// The agents on this computer the user registered, checked afresh.
    "team.agents" => TeamAgents(()) -> Vec<HostAgent>, never;
    /// Agent programs found on this computer's `PATH`, with their versions.
    "team.detectAgents" => TeamDetectAgents(()) -> Vec<DetectedHostAgent>,
        plugin(CrewRead, Read, "team.detectAgents");
    /// The agent CLIs Claude Manager knows how to run unattended (kind `cli`).
    "team.agentCatalog" => TeamAgentCatalog(()) -> Vec<AgentCli>,
        plugin(CrewRead, Read, "team.agentCatalog");
    /// Registers an agent; refused with `invalid_request` for a program that is not an
    /// absolute path to an executable file or a name already in use.
    "team.addAgent" => TeamAddAgent(NewHostAgent) -> HostAgent, never;
    /// Replaces every field but the id and kind, checked as when added; runs `--version` again.
    "team.updateAgent" => TeamUpdateAgent(UpdateHostAgent) -> HostAgent, never;
    /// Refused while one of its tasks runs.
    "team.removeAgent" => TeamRemoveAgent(HostAgentTarget) -> (), never;
    /// Runs the program's `--version` again and returns the agent with the result.
    "team.checkAgent" => TeamCheckAgent(HostAgentTarget) -> HostAgent, never;
    /// Asks the agent program which models and reasoning efforts it offers (cached briefly).
    "team.agentOptions" => TeamAgentOptions(AgentOptionsQuery) -> AgentOptions, never;
    /// Every project, in the order they were made (`docs/crew.md`).
    "crew.projects" => CrewProjects(()) -> Vec<CrewProject>,
        plugin(CrewRead, Read, "crew.projects");
    /// Makes a project of folders inside shared folders, called after the first unless named. With
    /// `lead`, that account is its first lead. At most 64 projects.
    "crew.createProject" => CrewCreateProject(NewCrewProject) -> CrewProject, never;
    /// What is given replaces what the project had; an empty `name` clears it. Its folders must be
    /// inside shared folders.
    "crew.updateProject" => CrewUpdateProject(UpdateCrewProject) -> CrewProject, never;
    /// Refused while a task of it works; worktrees, branches and conversations stay.
    "crew.deleteProject" => CrewDeleteProject(CrewProjectTarget) -> (),
        plugin(CrewWrite, Write, "crew.deleteProject");
    /// Adds a card for an account or agent on this computer; `not_found` when it no longer exists.
    "crew.addMember" => CrewAddMember(AddCrewMember) -> CrewProject, never;
    /// Replaces the card whole; its tasks under way keep what they started with. The project's only
    /// lead card can't stop leading.
    "crew.updateMember" => CrewUpdateMember(UpdateCrewMember) -> CrewProject, never;
    /// Its tasks stay, for 駕駛員 to move; refused while it works on one.
    "crew.removeMember" => CrewRemoveMember(CrewMemberTarget) -> CrewProject,
        plugin(CrewWrite, Write, "crew.removeMember");
    /// Puts a card before `before`, or last; leads stay ahead of the others.
    "crew.moveMember" => CrewMoveMember(MoveCrewMember) -> CrewProject,
        plugin(CrewWrite, Write, "crew.moveMember");
    /// Holds the card so that it starts nothing, or lets it start work again.
    "crew.holdMember" => CrewHoldMember(HoldCrewMember) -> CrewProject,
        plugin(CrewWrite, Write, "crew.holdMember");
    /// Keeps a square of a picture of at most 10 MB as the card's image; `avatar_invalid` for what
    /// it can't read. Without `data`, takes the picture off.
    "crew.setMemberImage" => CrewSetMemberImage(SetCrewMemberImage) -> CrewProject,
        plugin(CrewWrite, Write, "crew.setMemberImage");
    /// The card's picture as a PNG `data:` URL, `null` when it has none.
    "crew.memberImage" => CrewMemberImage(CrewMemberTarget) -> Option<TeamRoleImage>,
        plugin(CrewRead, Read, "crew.memberImage");
    /// What a lead should know each time it takes up a goal of the project. Also who changed it
    /// last, and what it said before leads changed it.
    "crew.handbook" => CrewHandbookGet(CrewProjectTarget) -> CrewHandbook,
        plugin(CrewRead, Read, "crew.handbook");
    /// The person rewrites the project's handbook; `crew.handbook` tells the change.
    "crew.setHandbook" => CrewSetHandbook(SetCrewHandbook) -> CrewHandbook,
        plugin(CrewWrite, Write, "crew.setHandbook");
    /// The person lets a member's account use a shared folder wider than the project's.
    "crew.giveFolder" => CrewGiveFolder(GiveCrewFolder) -> FolderView,
        plugin(Folders, Write, "crew.giveFolder");
    /// Every account and agent as it is now; `crew.workers` keeps it current.
    "crew.workers" => CrewWorkers(()) -> Vec<CrewWorker>, plugin(CrewRead, Read, "crew.workers");
    /// Tries a worker at a usage limit again now.
    "crew.endRest" => CrewEndRest(EndTeamRest) -> Vec<CrewWorker>, never;
    /// Newest first, archived ones too; `crew.goal` keeps them current.
    "crew.goals" => CrewGoals(CrewProjectTarget) -> Vec<CrewGoal>,
        plugin(CrewRead, Read, "crew.goals");
    /// Starts a goal from its first message, in `folder` or else the project's first folder. A lead
    /// takes it up: `lead`, or the first that can. Refused when too many goals are open.
    "crew.startGoal" => CrewStartGoal(StartCrewGoal) -> CrewGoal, never;
    /// Makes sure a lead runs it and answers where to watch it.
    "crew.openGoal" => CrewOpenGoal(OpenCrewGoal) -> CrewGoal,
        plugin(CrewWrite, Write, "crew.openGoal");
    /// A message for the goal's lead; if no lead has the goal, one takes it up now to read it.
    /// Answers at once; the same `key` again does nothing. Refused for an archived goal.
    "crew.sendGoal" => CrewSendGoal(SendCrewGoal) -> CrewGoal, never;
    /// Changes the goal's title or whether it is archived. Archiving ends its conversation after
    /// the turn under way; its tasks go on.
    "crew.updateGoal" => CrewUpdateGoal(UpdateCrewGoal) -> CrewGoal,
        plugin(CrewWrite, Write, "crew.updateGoal");
    /// The local branches of a project folder's repository, for where a goal starts; read from
    /// git's own files, so no account starts for it.
    "crew.branches" => CrewBranchesGet(CrewBranchesQuery) -> CrewBranches, never;
    /// Interrupts 駕駛員's turn and stops every task of the goal that works or waits.
    "crew.stopGoal" => CrewStopGoal(CrewGoalTarget) -> CrewGoal,
        plugin(CrewWrite, Write, "crew.stopGoal");
    /// The person lands it; never pushes, never touches uncommitted work.
    "crew.landGoal" => CrewLandGoal(CrewGoalTarget) -> CrewGoal, never;
    /// The person sets aside what blocks its landing: it is not brought up again until something
    /// else is in the way or the goal's branch has another commit.
    "crew.dismissLanding" => CrewDismissLanding(CrewGoalTarget) -> CrewGoal, never;
    /// `crew.task` keeps them current.
    "crew.tasks" => CrewTasks(CrewTasksQuery) -> CrewTaskPage, plugin(CrewRead, Read, "crew.tasks");
    /// One task whole: its spec, latest report, changed files, waits and history.
    "crew.taskDetail" => CrewTaskDetailGet(CrewTaskTarget) -> CrewTaskDetail,
        plugin(CrewRead, Read, "crew.taskDetail");
    /// What tasks of before the rewrite left of worktrees.
    "crew.oldWorktrees" => CrewOldWorktreesGet(CrewProjectTarget) -> CrewOldWorktrees,
        plugin(CrewRead, Read, "crew.oldWorktrees");
    /// The person agrees to have them cleaned up, and has those that stayed tried again.
    "crew.cleanOldWorktrees" => CrewCleanOldWorktrees(CrewProjectTarget) -> CrewOldWorktrees, never;
    /// An agent's task; `crew.taskEvents` follows it.
    "crew.transcript" => CrewTranscript(TeamTranscriptQuery) -> TeamTranscript, never;
    /// A picture for the next message to the task or the goal `job` names, or for the first
    /// message of a goal of the project it names; held a while.
    "crew.addImage" => CrewAddImage(AddTeamImage) -> TeamImageAdded,
        plugin(CrewWrite, Write, "crew.addImage");
    /// A message to a task in any state, and what happened to it.
    "crew.send" => CrewSend(SendCrewTask) -> CrewSent, plugin(CrewWrite, Write, "crew.send");
    /// Answers a task's open question in the same conversation; of several answers one counts. A
    /// question to run a command is refused: it takes an approval in the app, not words.
    "crew.answer" => CrewAnswer(AnswerCrewTask) -> CrewTask,
        plugin(CrewWrite, Write, "crew.answer");
    /// Its conversation, worktree and branch stay.
    "crew.stopTask" => CrewStopTask(CrewTaskTarget) -> CrewTask,
        plugin(CrewWrite, Write, "crew.stopTask");
    /// Another member goes on with the task, from its branch, in a new conversation; a closed task
    /// opens again. A lead's card can't take it.
    "crew.moveTask" => CrewMoveTask(MoveCrewTask) -> CrewTask,
        plugin(CrewWrite, Write, "crew.moveTask");
    /// Merges tasks into their goals' branches one by one, at most 50; each answers for itself:
    /// merged, nothing to merge, conflict (the goal's branch unchanged), refused or handed in.
    "crew.mergeTasks" => CrewMergeTasks(MergeCrewTasks) -> Vec<CrewMerge>, never;
    /// Ends a task without merging, as `accepted`, `kept` or `discarded`; its worktree goes unless
    /// `keepWorktree`, and its branch too when discarded. Its jobs stop.
    "crew.closeTask" => CrewCloseTask(CloseCrewTask) -> CrewTask,
        plugin(CrewWrite, Write, "crew.closeTask");
    /// Everything of a project that waits for the person; `crew.inbox` keeps it current.
    "crew.inbox" => CrewInboxGet(CrewProjectTarget) -> CrewInbox,
        plugin(CrewRead, Read, "crew.inbox");
    /// One day of a project on one page.
    "crew.digest" => CrewDigestGet(CrewDigestQuery) -> CrewDigest,
        plugin(CrewRead, Read, "crew.digest");
    /// How a goal's work flows into the work branch, at a glance.
    "crew.flow" => CrewFlowGet(CrewGoalTarget) -> CrewFlow, plugin(CrewRead, Read, "crew.flow");
    /// A page of a goal's board (`docs/crew-board.md`); `crew.board` keeps it current.
    "crew.board" => CrewBoardGet(CrewBoardQuery) -> CrewBoard, never;
    "crew.thread" => CrewThreadGet(CrewThreadTarget) -> CrewThread, never;
    /// The person posts on a goal's board.
    "crew.boardPost" => CrewBoardPost(PostCrewBoard) -> CrewThread, never;
    /// The person decides, closes, reopens or passes up a thread.
    "crew.boardSettle" => CrewBoardSettle(SettleCrewThread) -> CrewThread, never;
    /// The task asked in a thread is done or stopped: it goes on to answer.
    "crew.boardWake" => CrewBoardWake(CrewThreadTarget) -> CrewThread, never;
    /// One action on several tasks; each answers for itself.
    "crew.batch" => CrewBatchRun(CrewBatch) -> Vec<CrewBatchOutcome>,
        plugin(CrewWrite, Write, "crew.batch");
    /// A new task from this one's branch and spec, trying another way.
    "crew.forkTask" => CrewForkTask(ForkCrewTask) -> CrewTask,
        plugin(CrewWrite, Write, "crew.forkTask");
    /// The files a task changed, and one file's hunks.
    "crew.taskDiff" => CrewTaskDiffGet(CrewTaskDiffQuery) -> CrewTaskDiff,
        plugin(CrewRead, Read, "crew.taskDiff");
    /// Withdraws a hand-in, marks it merged or rejected, or stops others waiting for it.
    "crew.handIn" => CrewChangeHandIn(ChangeCrewHandIn) -> CrewTask,
        plugin(CrewWrite, Write, "crew.handIn");
    /// Every crew worktree of a project, with its size.
    "crew.worktrees" => CrewWorktreesGet(CrewProjectTarget) -> CrewWorktrees,
        plugin(CrewRead, Read, "crew.worktrees");
    /// Removes a crew worktree; `conflict` while its task is under way or handed in. Unmerged work
    /// needs `unmerged`, and its branch stays. Answers with the project's worktrees.
    "crew.removeWorktree" => CrewRemoveWorktree(RemoveCrewWorktree) -> CrewWorktrees,
        plugin(CrewWrite, Write, "crew.removeWorktree");
    /// Removes the worktrees of the project's closed tasks whose work is all committed and
    /// merged; every one kept on purpose, or in any doubt, stays and says why.
    "crew.clearClosedWorktrees" => CrewClearClosedWorktrees(CrewProjectTarget)
        -> CrewClearedWorktrees, never;
    /// The project's watches and members' waits, pending ones and the latest ended; `crew.watch`
    /// keeps them current.
    "crew.watches" => CrewWatches(CrewProjectTarget) -> Vec<CrewWatch>,
        plugin(CrewRead, Read, "crew.watches");
    /// Cancels a pending watch and tells whoever set it; a member that waited for it goes on.
    /// Refused with `invalid_request` once it has ended.
    "crew.cancelWatch" => CrewCancelWatch(CrewWatchTarget) -> CrewWatch,
        plugin(CrewWrite, Write, "crew.cancelWatch");
    /// Background jobs of its leads and members; `crew.job` keeps them current.
    "crew.jobs" => CrewJobs(CrewProjectTarget) -> Vec<CrewJob>, never;
    /// Stops a background job of the project's leads or members; `crew.job` tells the change.
    /// Refused with `invalid_request` once it has ended.
    "crew.stopJob" => CrewStopJob(CrewJobTarget) -> CrewJob, never;
    /// This computer's build slots and what the project's status command says of other machines.
    "crew.machines" => CrewMachinesGet(CrewProjectTarget) -> CrewMachines, never;
    /// The numbers the project's dashboard command printed last, with their daily trend.
    "crew.dashboard" => CrewDashboardGet(CrewDashboardQuery) -> CrewDashboard,
        plugin(CrewRead, Read, "crew.dashboard");
    /// What a new lead conversation of the goal starts from, with its leads' notes.
    "crew.handover" => CrewHandoverGet(CrewGoalTarget) -> CrewHandover, never;
    /// Answers what waits for the person on the goal; its lead hears the answer. The notice of a
    /// new goal can only be dismissed.
    "crew.answerAsk" => CrewAnswerAsk(AnswerCrewAsk) -> CrewGoal, never;
    /// Dismisses what waits for the person on the goal; a lead whose question it was is told.
    "crew.dismissAsk" => CrewDismissAsk(CrewAskTarget) -> CrewGoal,
        plugin(CrewWrite, Write, "crew.dismissAsk");
    /// The project's answered and dismissed asks, newest first.
    "crew.decisions" => CrewDecisionsGet(CrewDecisionsQuery) -> CrewDecisionPage,
        plugin(CrewRead, Read, "crew.decisions");
    /// The person decides on a member's request to run a command.
    "crew.approve" => CrewApproveCommand(ApproveCrewCommand) -> CrewTask, never;
    /// The person decides several commands the same way at once; each answers for itself.
    "crew.approveMany" => CrewApproveCommands(ApproveCrewCommands) -> Vec<CrewBatchOutcome>, never;
    /// The script an open question's command runs, as it was read when asked, and how it
    /// differs from the version approved last in its goal.
    "crew.commandScript" => CrewCommandScriptGet(CrewCommandScriptQuery) -> CrewCommandScript,
        never;
    /// Confirms or declines a rule 駕駛員 proposed for its goal, or revokes one.
    "crew.decideRule" => CrewDecideRule(DecideCrewRule) -> CrewGoal, never;
    /// The commands a goal's rules approved without asking, newest first.
    "crew.ruleHits" => CrewRuleHitsGet(CrewRuleHitsQuery) -> Vec<CrewRuleHit>, never;
    /// A review's comments go to the author of the task under review, which is returned.
    "crew.sendBack" => CrewSendBack(SendBackCrewReview) -> CrewTask,
        plugin(CrewWrite, Write, "crew.sendBack");
    /// Pending ones and those decided in the last 7 days, newest first.
    "crew.lineups" => CrewLineups(CrewLineupQuery) -> Vec<CrewLineup>,
        plugin(CrewRead, Read, "crew.lineups");
    /// Applies a pending lineup, as `members` edits it or as proposed; a card named like one of the
    /// project's replaces it, others are added, none is removed. The lead hears of it.
    "crew.applyLineup" => CrewApplyLineup(ApplyCrewLineup) -> CrewLineup, never;
    /// Dismisses a pending lineup, changing no card; the lead hears of it.
    "crew.dismissLineup" => CrewDismissLineup(CrewLineupTarget) -> CrewLineup,
        plugin(CrewWrite, Write, "crew.dismissLineup");
    /// Nothing starts or merges, and working tasks stop after their tool, until `crew.resumeAll`.
    "crew.pauseAll" => CrewPauseAll(()) -> TeamsPauseState,
        plugin(CrewWrite, Write, "crew.pauseAll");
    /// Ends `crew.pauseAll`: work starts and merges again; nothing changes when not paused.
    "crew.resumeAll" => CrewResumeAll(()) -> TeamsPauseState,
        plugin(CrewWrite, Write, "crew.resumeAll");
    /// Whether all work is paused, since when, and how many tasks it holds or keeps from starting.
    "crew.pauseState" => CrewPauseStateGet(()) -> TeamsPauseState,
        plugin(CrewRead, Read, "crew.pauseState");
    /// The chat tabs whose programs the daemon holds, with each role's state; the app asks
    /// first after it starts and after every reconnect. Every live one and the newest of
    /// those that ended, as many as an answer holds: one that says `next` left older ones
    /// out.
    "chatHost.list" => ChatHostList(ChatHostQuery) -> Vec<ChatHost>, never;
    /// Opens a host for a new chat tab; its sessions follow as `terminal.attach` with `host`.
    /// Checks the folder is shared with the account and the number of hosts.
    "chatHost.create" => ChatHostCreate(NewChatHost) -> ChatHost, never;
    /// Replaces the tab's `record` while the host is still at `revision`.
    "chatHost.update" => ChatHostUpdate(UpdateChatHost) -> ChatHost, never;
    /// Closes a tab: ends both programs and deletes the host, its `record` and its images.
    "chatHost.end" => ChatHostEnd(ChatHostTarget) -> (), never;
    /// Keeps an image of a draft or a waiting message with the host.
    "chatHost.putImage" => ChatHostPutImage(PutChatHostImage) -> ChatHostImageAdded, never;
    /// An image the host keeps, whole, as base64; `not_found` when it has no such image.
    "chatHost.image" => ChatHostImageGet(ChatHostImageTarget) -> ChatHostImage, never;
    /// Deletes one image the host keeps; `not_found` when it has no such image.
    "chatHost.dropImage" => ChatHostDropImage(ChatHostImageTarget) -> (), never;
    /// Phone remote control: the switch, the relay connection, the paired phones and the
    /// pairing under way. `remote.changed` keeps it current.
    "remote.status" => RemoteStatusGet(()) -> RemoteStatus, never;
    /// Turns the `phoneRemote` preference on or off; pairings stay either way.
    "remote.setEnabled" => RemoteSetEnabled(SetRemoteEnabled) -> RemoteStatus, never;
    /// Connects again at once after `replaced`, `retrying` or `keychainFailed`; otherwise does
    /// nothing.
    "remote.reconnect" => RemoteReconnect(()) -> (), never;
    /// Starts adding a phone with a fresh QR code, replacing any pairing under way.
    "remote.pairBegin" => RemotePairBegin(()) -> PairingQr, never;
    /// Ends the pairing under way, refusing a phone that asked; nothing happens without one.
    "remote.pairCancel" => RemotePairCancel(()) -> (), never;
    /// Allows or refuses the phone that asked to pair; only the app's windows may.
    "remote.pairAnswer" => RemotePairAnswer(AnswerPairing) -> PairingView, never;
    /// Renames a phone here or changes its switches; its next request follows them.
    "remote.phoneSet" => RemotePhoneSet(UpdatePairedPhone) -> PairedPhone, never;
    /// Forgets a phone, and with `signOut` has the server sign it out everywhere.
    "remote.phoneRemove" => RemotePhoneRemove(RemovePairedPhone) -> PairedPhoneRemoved, never;
    /// What a phone did here lately, newest first.
    "remote.activity" => RemoteActivityList(RemoteActivityQuery) -> Vec<RemoteActivity>, never;
    /// The chat contract's versions and what this client may do (`docs/daemon-chat/stage2.md`).
    /// The rest of `chat.*` is checked against it.
    "chat.hello" => ChatGreet(chat::ChatHello) -> chat::ChatHelloReply, never;
    /// Every open conversation, and a page of the recent ones.
    "chat.list" => ChatList(chat::ChatListQuery) -> chat::ChatListPage,
        plugin(ChatRead, Read, "chats.list");
    /// Older items, from memory and then from Claude Code's record.
    "chat.items" => ChatItems(chat::ChatItemsQuery) -> chat::ChatItemsPage,
        plugin(ChatRead, Read, "chats.items");
    /// More of an item's text than the item holds, in pages of at most 256 KiB from `offset`.
    "chat.itemText" => ChatItemText(chat::ItemTextQuery) -> chat::ItemTextPage,
        plugin(ChatRead, Read, "chats.itemText");
    /// An image's original, in base64 pieces of at most 512 KiB from `offset`.
    "chat.image" => ChatImageGet(chat::ChatImageQuery) -> chat::ChatImageChunk,
        plugin(ChatRead, Read, "chats.image");
    /// An image for a later `send` or `chat.start`, whole or (with `imageParts`) in parts.
    "chat.addImage" => ChatAddImage(chat::AddChatImage) -> chat::ChatImageAdded,
        plugin(ChatSend, Write, "chats.addImage");
    /// A file for a message, whole or in parts, written into the account's Linux for the message
    /// to name by its path (`gui` only).
    "chat.addFile" => ChatAddFile(AddChatFile) -> ChatFileAdded, never;
    /// A new conversation, or a saved one taken up; with `host`, in that chat tab.
    "chat.start" => ChatStart(chat::StartChat) -> chat::ChatStarted,
        plugin(ChatSend, Write, "chats.start");
    /// One thing a viewer asks of a conversation, once per `key`.
    "chat.command" => ChatCommandSend(chat::ChatCommand) -> chat::ChatCommandResult,
        plugin(ChatSend, Write, "chats.command");
    /// The person saw how the conversation stands: its `isUnseen` goes, for every viewer.
    "chat.seen" => ChatSeen(chat::MarkChatSeen) -> (), plugin(ChatRead, Write, "chats.seen");
    /// Ends a conversation a plugin opened and still has; plugins only.
    "chat.end" => ChatEnd(chat::EndChat) -> (), plugin(ChatSend, Write, "chats.end");
    /// What only the desktop shows of a conversation (`gui` clients only).
    "chat.desktop" => ChatDesktopGet(ChatDesktopQuery) -> chat::ChatDesktop, never;
    /// One thing only the desktop asks of a conversation, once per `key` (`gui` clients only).
    "chat.desktopCommand" => ChatDesktopCommandSend(chat::desktop::ChatDesktopCommand) -> (), never;
    /// One question for the conversation's bridge, answered in its own lines (`gui` only).
    "chat.ask" => ChatAsk(AskChat) -> ChatAskAnswer, never;
    /// What became of a message whose answer the window never heard, by its `key` (`gui` only).
    "chat.sendState" => ChatSendStateGet(ChatSendQuery) -> ChatSendState, never;
    /// Whether a conversation's open sub-sessions go on with its own model and effort (`gui`
    /// only).
    "chat.subSessionModels" => ChatSubSessionModelsGet(ChatDesktopQuery) -> SubSessionModels, never;
    /// Switches them to it, those that are busy once their turn is over (`gui` only).
    "chat.switchSubSessions" => ChatSubSessionsSwitch(ChatDesktopQuery) -> SubSessionSwitches, never;
    /// The tasks each live conversation of one account runs now, those with any (`gui` only);
    /// `chat.tasks` tells the changes.
    "chat.runningTasks" => ChatRunningTasksGet(RunningTasksQuery) -> Vec<ChatRunningTasks>, never;
    /// Claude Code's prompt history for one folder of an account, newest first, a page at a
    /// time, as the message box's ↑ walks it (`gui` only). Never starts the account.
    "chat.promptHistory" => ChatPromptHistoryGet(PromptHistoryQuery) -> PromptHistoryPage, never;
    /// Drops a notice the person has seen; the phone stays as it is.
    "remote.noticeDismiss" => RemoteNoticeDismiss(PhoneNoticeTarget) -> (), never;
    /// Has the server sign out the phone a notice names, removing it here first if it is
    /// paired; the notice stays while the server has not.
    "remote.phoneSignOut" => RemotePhoneSignOut(PhoneNoticeTarget) -> PairedPhoneRemoved, never;
    /// Ends one phone's look at a chat host's terminal: its stream ends with `closedOnComputer`,
    /// and the phone may open it again. Nothing happens when it has none open there.
    "remote.phoneTerminalEnd" => RemotePhoneTerminalEnd(PhoneTerminalTarget) -> (), never;
    /// Everything the app's own notice window is to show now; `deskNotice.changed` carries what
    /// it shows next, always whole (`docs/daemon-chat/remote.md`).
    "deskNotice.list" => DeskNoticeList(()) -> DeskNotices, never;
    /// Takes cards off the window. What needs the person still does.
    "deskNotice.dismiss" => DeskNoticeDismiss(DismissDeskNotices) -> (), never;
    /// No cards for an hour or until the morning, or cards again; `prefs.changed` follows.
    "deskNotice.setQuiet" => DeskNoticeSetQuiet(SetDeskQuiet) -> Preferences, never;
    /// What a window of the app shows while it is in front: nothing of it gets a card.
    "deskNotice.setSight" => DeskNoticeSetSight(SetDeskSight) -> (), never;
    /// Starts recognizing one recording: the daemon connects to the speech service at once.
    /// `busy` while another recording is under way (`docs/voice-input.md`).
    "voice.start" => VoiceStartSession(StartVoice) -> (), never;
    /// One chunk of the recording, in `seq` order; the session's failure once it failed.
    "voice.audio" => VoiceAudioChunk(VoiceAudio) -> (), never;
    /// Ends the recording, waits for the final transcript and polishes it with the style.
    "voice.finish" => VoiceFinish(FinishVoice) -> VoiceResult, never;
    /// Drops a recording, whatever it is doing; nothing happens for an unknown one.
    "voice.cancel" => VoiceCancel(VoiceTarget) -> (), never;
    /// Polishes text as if it had been spoken (the settings' 「試試看」).
    "voice.polish" => VoicePolish(PolishVoice) -> VoiceResult, never;
    /// Checks a service with its stored key.
    "voice.test" => VoiceTestPart(TestVoice) -> VoiceTest, never;
    /// Whether the keys are stored; never the keys.
    "voice.status" => VoiceStatusGet(()) -> VoiceStatus, never;
    /// Stores or, with `key: null`, deletes a key. Keys can't be read back.
    "voice.setKey" => VoiceSetKey(SetVoiceKey) -> VoiceStatus, never;
    /// The chat models the language model service lists, with the stored key and the
    /// protocol and address given; `voice_models_unsupported` when it lists none that way.
    "voice.models" => VoiceModelsList(ListVoiceModels) -> VoiceModels, never;
}

methods! {
    #[allow(
        clippy::large_enum_variant,
        reason = "decoded once per stream connection and consumed at once"
    )]
    StreamCall: Streaming, STREAM_METHODS, STREAM_EXPOSURES;
    /// With `host`, the daemon holds the session for that chat host: leaving no longer ends it.
    "terminal.attach" => TerminalAttach(AttachTerminal) -> Attached, never;
    /// Watches a held session again: a replay of what it kept, then live output. Never
    /// starts the account.
    "chatHost.attach" => ChatHostAttach(AttachChatHost) -> ChatHostAttached, never;
    /// The last `lines` lines of the newest daemon log file (at most 10000) as DATA frames; with
    /// `follow`, new lines follow as they are written.
    "logs.tail" => LogsTail(TailLogs) -> Tailing, never;
    /// Bytes to and from the account's SSH server. `ssh_access_disabled` unless turned on,
    /// `instance_not_running` unless the account runs; never starts it.
    "ssh.connect" => SshConnect(ConnectSsh) -> SshConnected, never;
    /// A desktop app in the account's Linux (Claude Desktop or Google
    /// Chrome): starts the account and installs it when needed, then carries its windows
    /// (`cm-desktop-wire`) as DATA frames both ways.
    "desktop.open" => DesktopOpen(OpenDesktopApp) -> DesktopAppOpened, never;
    /// A login shell on a registered SSH server, for the app's terminal.
    "sshServer.terminal" => SshServerTerminal(OpenSshTerminal) -> SshTerminalOpened, never;
    /// The MCP tools a task's agent on this computer reaches its lead with, as bytes;
    /// only with the run's token, while the run lasts.
    "team.taskTools" => TeamTaskToolsStream(TeamTaskTools) -> TeamTaskToolsOpened, never;
    /// One window place watching one conversation: its snapshot or the events it missed, then
    /// everything new (`chat::ChatWatchEvent`). `gui` clients only.
    "chat.watch" => ChatWatch(WatchChat) -> ChatWatching, never;
    /// Takes a linked window over, the first time it is asked for and for the app's own program
    /// alone. From then on the connection is the window: the daemon ends it to close the window,
    /// and a client that ends it without `close` lost the window rather than closed it.
    "plugin.linkedWindow" => PluginLinkedWindow(LinkedWindowTarget) -> LinkedWindow, never;
}

/// Whether `method` must be the only request on its connection.
pub fn is_stream_method(method: &str) -> bool {
    STREAM_METHODS.contains(&method)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn method_names_are_unique_and_follow_noun_dot_verb() {
        let mut names: Vec<&str> = METHODS.iter().chain(STREAM_METHODS).copied().collect();
        for name in &names {
            let (noun, verb) = name.rsplit_once('.').unwrap();
            assert!(
                noun.split('.').all(|part| {
                    part.starts_with(|c: char| c.is_ascii_lowercase())
                        && part.bytes().all(|b| b.is_ascii_alphabetic())
                }),
                "{name}"
            );
            assert!(verb.bytes().all(|b| b.is_ascii_alphabetic()), "{name}");
        }
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    #[test]
    fn decodes_typed_parameters() {
        let call = Call::decode(
            "instance.start",
            json!({"instance": "claude2", "wait": true}),
        )
        .unwrap();
        let Call::InstanceStart(params) = call else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.instance, "claude2");
        assert!(params.wait);
        assert!(matches!(
            Call::decode("system.status", Value::Null),
            Ok(Call::SystemStatus(()))
        ));
    }

    #[test]
    fn ssh_access_methods_decode_on_their_own_kind_of_connection() {
        assert!(matches!(
            Call::decode("ssh.list", Value::Null),
            Ok(Call::SshList(()))
        ));
        for method in ["ssh.enable", "ssh.disable", "ssh.test"] {
            let call = Call::decode(method, json!({"instance": "claude2"})).unwrap();
            assert_eq!(call.name(), method);
            assert!(Call::decode(method, Value::Null).is_err(), "{method}");
        }
        let StreamCall::SshConnect(params) =
            StreamCall::decode("ssh.connect", json!({"instance": "claude2"})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.instance, "claude2");
        assert!(matches!(
            Call::decode("ssh.connect", json!({"instance": "claude2"})),
            Err(DecodeError::UnknownMethod(_))
        ));
        assert!(matches!(
            StreamCall::decode("ssh.enable", json!({"instance": "claude2"})),
            Err(DecodeError::UnknownMethod(_))
        ));
    }

    #[test]
    fn chat_host_methods_decode_on_their_own_kind_of_connection() {
        let unary = [
            ("chatHost.list", json!({})),
            (
                "chatHost.create",
                json!({"instance": "work", "cwd": "/Users/me/app", "record": {"v": 1}}),
            ),
            (
                "chatHost.update",
                json!({"host": "h1", "record": {"v": 1}, "revision": 2}),
            ),
            ("chatHost.end", json!({"host": "h1"})),
            ("chatHost.putImage", json!({"host": "h1", "data": "iVBO"})),
            ("chatHost.image", json!({"host": "h1", "image": "i1"})),
            ("chatHost.dropImage", json!({"host": "h1", "image": "i1"})),
        ];
        for (method, params) in unary {
            let call = Call::decode(method, params).unwrap();
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
        }
        let StreamCall::ChatHostAttach(params) = StreamCall::decode(
            "chatHost.attach",
            json!({"host": "h1", "role": "terminal", "after": 7}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.after, Some(7));
        assert!(is_stream_method(ChatHostAttach::NAME));
        let StreamCall::TerminalAttach(params) = StreamCall::decode(
            "terminal.attach",
            json!({
                "instance": "work",
                "program": {"claude": {"args": []}},
                "cwd": "/Users/me/app",
                "host": {"id": "h1", "role": "terminal"},
            }),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.session.instance, "work");
        assert_eq!(params.host.map(|host| host.id).as_deref(), Some("h1"));
    }

    #[test]
    fn remote_methods_decode_on_request_connections() {
        let cases = [
            ("remote.status", Value::Null),
            ("remote.setEnabled", json!({"enabled": true})),
            ("remote.reconnect", Value::Null),
            ("remote.pairBegin", Value::Null),
            ("remote.pairCancel", Value::Null),
            ("remote.pairAnswer", json!({"allow": true})),
            (
                "remote.phoneSet",
                json!({"phone": "p1", "canUseFullAccess": true}),
            ),
            (
                "remote.phoneRemove",
                json!({"phone": "p1", "signOut": false}),
            ),
            ("remote.activity", json!({"phone": "p1", "limit": 20})),
            ("remote.noticeDismiss", json!({"device": "d1"})),
            ("remote.phoneSignOut", json!({"device": "d1"})),
            (
                "remote.phoneTerminalEnd",
                json!({"phone": "p1", "host": "h1"}),
            ),
        ];
        for (method, params) in cases {
            let call = Call::decode(method, params).unwrap();
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
        }
        let Call::RemotePhoneSet(params) = Call::decode(
            "remote.phoneSet",
            json!({"phone": "p1", "name": "Work phone"}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.can_answer, None);
        assert!(Call::decode("remote.pairAnswer", Value::Null).is_err());
        let Call::RemotePhoneRemove(removed) =
            Call::decode("remote.phoneRemove", json!({"phone": "p1"})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert!(
            removed.sign_out,
            "a removed phone signs out unless asked not to"
        );
        let extra = json!({"device": "d1", "phone": "p1"});
        assert!(Call::decode("remote.phoneSignOut", extra).is_err());
    }

    #[test]
    fn voice_methods_decode_on_request_connections() {
        let session = "6f1c7a52-8a83-4d4c-9b0e-0d6c2f4b1a10";
        let cases = [
            ("voice.start", json!({"session": session})),
            (
                "voice.audio",
                json!({"session": session, "seq": 0, "pcm": "AAAA"}),
            ),
            ("voice.finish", json!({"session": session})),
            ("voice.finish", json!({"session": session, "style": "raw"})),
            ("voice.cancel", json!({"session": session})),
            ("voice.polish", json!({"text": "hello"})),
            ("voice.test", json!({"part": "asr"})),
            ("voice.status", Value::Null),
            ("voice.setKey", json!({"part": "llm", "key": "sk-1"})),
            ("voice.setKey", json!({"part": "asr", "key": null})),
            (
                "voice.models",
                json!({"protocol": "openai", "baseUrl": "https://api.deepseek.com"}),
            ),
        ];
        for (method, params) in cases {
            let call = Call::decode(method, params).unwrap();
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
        }
        let Call::VoiceFinish(finish) =
            Call::decode("voice.finish", json!({"session": session})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert_eq!(finish.style, None);
        for refused in [
            (
                "voice.audio",
                json!({"session": session, "seq": -1, "pcm": ""}),
            ),
            ("voice.audio", json!({"session": session, "pcm": ""})),
            ("voice.test", json!({"part": "tts"})),
            ("voice.setKey", json!({"part": "llm"})),
            ("voice.start", json!({"session": session, "extra": 1})),
        ] {
            assert!(
                Call::decode(refused.0, refused.1.clone()).is_err(),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn chat_methods_decode_on_their_own_kind_of_connection() {
        let chat = json!({
            "instance": "0194e3a0-0000-7000-8000-000000000001",
            "session": "33333333-2222-4333-8444-555555555555",
        });
        let unary = [
            (
                "chat.hello",
                json!({"protocol": 1, "capabilities": ["images"]}),
            ),
            ("chat.list", json!({})),
            ("chat.items", json!({"chat": chat, "cursor": "o5"})),
            ("chat.itemText", json!({"chat": chat, "item": "a-1"})),
            ("chat.image", json!({"chat": chat, "image": "img-1"})),
            (
                "chat.addImage",
                json!({"instance": chat["instance"], "data": "iVBO"}),
            ),
            (
                "chat.addFile",
                json!({"instance": chat["instance"], "name": "報告 1.pdf", "data": "JVBE"}),
            ),
            (
                "chat.start",
                json!({"instance": chat["instance"], "folder": "/w", "key": "s-1", "host": "h1"}),
            ),
            (
                "chat.command",
                json!({"chat": chat, "key": "k-1", "action": {"kind": "stop"}, "viewer": "main:tab"}),
            ),
            ("chat.seen", json!({"chat": chat})),
            ("chat.desktop", json!({"chat": chat})),
            (
                "chat.desktopCommand",
                json!({"chat": chat, "key": "d-1", "action": {"kind": "refresh", "what": "usage"}}),
            ),
            (
                "chat.ask",
                json!({"chat": chat, "question": {"type": "repo_info"}}),
            ),
            ("chat.sendState", json!({"chat": chat, "key": "send-1"})),
            ("chat.subSessionModels", json!({"chat": chat})),
            ("chat.switchSubSessions", json!({"chat": chat})),
            ("chat.runningTasks", json!({"instance": chat["instance"]})),
            (
                "chat.promptHistory",
                json!({"instance": chat["instance"], "folder": "/w", "after": "40.25"}),
            ),
        ];
        for (method, params) in unary {
            let call = Call::decode(method, params.clone())
                .unwrap_or_else(|error| panic!("{method}: {error:?}"));
            assert_eq!(call.name(), method);
            assert!(!is_stream_method(method), "{method}");
            assert!(StreamCall::decode(method, params).is_err(), "{method}");
        }
        assert!(
            Call::decode(
                "chat.command",
                json!({"chat": chat, "key": "k", "action": {"kind": "stop"}, "x": 1})
            )
            .is_err()
        );
        let part = json!({
            "instance": chat["instance"], "name": "a.pdf", "data": "JVBE",
            "upload": "u1", "offset": 3, "total": 6,
        });
        let Call::ChatAddFile(file) = Call::decode("chat.addFile", part.clone()).unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!((file.offset, file.total), (Some(3), Some(6)));
        assert_eq!(serde_json::to_value(&file).unwrap(), part);
        let shown = format!("{file:?}");
        assert!(
            !shown.contains("a.pdf") && !shown.contains("JVBE"),
            "{shown}"
        );
        for refused in [
            json!({"instance": chat["instance"], "data": "JVBE"}),
            json!({"instance": chat["instance"], "name": "a", "data": "", "path": "/etc/x"}),
            json!({"name": "a", "data": ""}),
        ] {
            assert!(
                Call::decode("chat.addFile", refused.clone()).is_err(),
                "{refused}"
            );
        }
        let StreamCall::ChatWatch(params) = StreamCall::decode(
            "chat.watch",
            json!({"chat": chat, "after": 4, "viewer": {"window": "main", "place": "preview"}}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(params.after, Some(4));
        assert!(is_stream_method(ChatWatch::NAME));
        assert!(matches!(
            Call::decode("chat.watch", json!({})),
            Err(DecodeError::UnknownMethod(_))
        ));
    }

    #[test]
    fn reports_unknown_methods_and_bad_parameters() {
        assert!(matches!(
            Call::decode("instance.explode", Value::Null),
            Err(DecodeError::UnknownMethod(_))
        ));
        assert!(matches!(
            Call::decode("instance.start", json!({"wait": true})),
            Err(DecodeError::Params {
                method: "instance.start",
                ..
            })
        ));
        assert!(Call::decode("terminal.attach", Value::Null).is_err());
        assert!(is_stream_method(TerminalAttach::NAME));
        assert!(is_stream_method(LogsTail::NAME));
        assert!(is_stream_method(SshConnect::NAME));
        assert!(!is_stream_method(SshEnable::NAME));
        assert!(!is_stream_method(InstanceList::NAME));
    }
}
