//! Passes a request from the window to the daemon. Decoding it here first makes a malformed
//! request fail exactly as it would in the daemon, and because the match must name every
//! protocol method, a new method can't be forgotten.

use cm_client::Client;
use cm_proto::method::{self, Call, DecodeError};
use cm_proto::{ApiError, DiskTarget, Event, MoveDisk, SetDefaultDiskLocation};
use serde::Serialize;
use serde_json::Value;

macro_rules! forward {
    ($client:expr, $call:expr, [$($method:ident),+ $(,)?]) => {
        match $call {
            $(Call::$method(params) => encode($client.call::<method::$method>(params).await),)+
            Call::EventsSubscribe(_) => Err(ApiError::invalid_request(
                "the app keeps its own event subscription",
            )),
            // The shell installs updates itself (`update_install`); pages never see the file.
            Call::UpdateFileGet(_) | Call::UpdateWithoutPatch(_) => Err(ApiError::invalid_request(
                "the app installs updates itself",
            )),
            // The shell opens and closes plugins' windows itself (`plugin_ui::wanted`).
            Call::PluginWindowsGet(_) | Call::PluginWindowClosed(_) => Err(
                ApiError::invalid_request("the app follows plugins' windows itself"),
            ),
            // The shell serves plugin pages to their frames itself (`plugin_ui`).
            Call::PluginUiFileGet(_) => Err(ApiError::invalid_request(
                "the app serves plugin pages itself",
            )),
        }
    };
}

/// Passes `method` on. A daemon on another computer (`is_remote`) never gets the requests that
/// [`kept_from_remote`] names.
pub(super) async fn call(
    client: &Client,
    method: &str,
    params: Value,
    is_remote: bool,
) -> Result<Value, ApiError> {
    let call = Call::decode(method, params).map_err(decode_error)?;
    if is_remote && kept_from_remote(&call) {
        return Err(super::remote_refusal(method));
    }
    forward!(
        client,
        call,
        [
            SystemStatus,
            AuthStatusGet,
            AuthSignInOptions,
            AuthSendCode,
            AuthRegister,
            AuthLogin,
            AuthLogout,
            AuthStartWebSignIn,
            AuthCancelWebSignIn,
            AuthPasskeys,
            AuthRemovePasskey,
            AuthAddPasskey,
            AuthIdentities,
            ProfileUpdate,
            ProfileSetAvatar,
            ProfileRemoveAvatar,
            UpdateStatusGet,
            UpdateCheck,
            UpdateDownload,
            SystemSnapshot,
            SystemShutdown,
            SystemDoctor,
            FeedbackPrepare,
            FeedbackAddImage,
            FeedbackRemoveImage,
            FeedbackSubmit,
            FeedbackDiscard,
            FeedbackClaudeList,
            FeedbackClaudeGet,
            SharePageList,
            SharePageSetEnabled,
            SharePageSetExpiry,
            SharePageDelete,
            SystemDiskUsage,
            SystemReset,
            InstanceList,
            InstanceGet,
            HardwarePresets,
            ClaudeLaunchOptions,
            ClaudeModelsGet,
            InstanceCreate,
            InstanceUpdate,
            InstanceDelete,
            InstanceSetAvatar,
            InstanceClearAvatar,
            InstanceAvatarGet,
            InstanceStart,
            InstanceStop,
            InstanceRestart,
            InstanceStopAll,
            InstanceMoveDisk,
            InstanceMoveDiskCancel,
            InstanceMoveDiskBack,
            InstanceMoveDiskRemoveOld,
            InstanceMoveDiskKeepOld,
            DiskLocationList,
            DiskLocationCheck,
            DiskLocationRecheck,
            DiskLocationSetDefault,
            DiskLocationRelocate,
            InstanceSessions,
            InstanceUsageGet,
            InstanceQuotaGet,
            InstructionsGet,
            InstructionsSet,
            SshList,
            SshEnable,
            SshDisable,
            SshTest,
            SshServerList,
            SshServerAdd,
            SshServerUpdate,
            SshServerRemove,
            SshServerSetAccess,
            SshServerTest,
            SshServerInstallKey,
            SshServerScanConfig,
            SshServerImport,
            SshServerActivityList,
            SshServerCloseForward,
            BrowserOpen,
            BrowserOpenFile,
            BrowserClose,
            BrowserStatusGet,
            BrowserClaudeExtension,
            BrowserLocalServicesList,
            BrowserLocalServiceSet,
            BrowserLocalServiceRemove,
            ProxyList,
            ProxyCreate,
            ProxyUpdate,
            ProxyDelete,
            ProxyTest,
            ProxyRecheck,
            ProxyTestDraft,
            ProxyParseLink,
            FolderList,
            FolderAdd,
            FolderSetAccess,
            FolderSetReadOnly,
            FolderRemove,
            FolderRefresh,
            FolderCheck,
            FolderWorkspace,
            PrefsGet,
            PrefsUpdate,
            CrossAccountSetConsent,
            WallpaperBeginUpload,
            WallpaperUploadChunk,
            WallpaperSet,
            WallpaperClear,
            WallpaperGet,
            ShortcutsStatus,
            ShortcutsInstall,
            ShortcutsUninstall,
            BackupCreate,
            BackupInspect,
            BackupRestore,
            AccountArchiveCreate,
            AccountArchiveInspect,
            AccountArchiveImport,
            AccountArchiveCancel,
            ComponentsList,
            ComponentsInstall,
            ComponentsCancel,
            ComponentsRemove,
            LoginDismiss,
            EngineAuthorize,
            EngineSubmitCode,
            EngineOpenPage,
            EngineCancel,
            EngineRefresh,
            EngineSignOut,
            EngineDeclineOffer,
            InstanceAddProvider,
            InstanceRemoveProvider,
            CodexSignInStart,
            CodexOpenSignInPage,
            CodexCancelSignIn,
            CodexSignOut,
            CodexRefresh,
            CodexModelsGet,
            CodexInstructionsGet,
            CodexInstructionsSet,
            GuardList,
            GuardRestore,
            McpList,
            McpSetEnabled,
            McpAdd,
            McpRemove,
            HostStatus,
            HostStop,
            HostUsageGet,
            ConversationsInUse,
            ConversationsOrigins,
            ConversationsStatus,
            ConversationsLabels,
            ConversationsRename,
            ConversationsPin,
            ConversationsDelete,
            ConversationsContinueInDesktop,
            ConversationsIndex,
            ConversationsArrangeProjects,
            ConversationsLink,
            TeamAgents,
            TeamAgentCatalog,
            TeamDetectAgents,
            TeamAddAgent,
            TeamUpdateAgent,
            TeamRemoveAgent,
            TeamCheckAgent,
            TeamAgentOptions,
            CrewProjects,
            CrewCreateProject,
            CrewUpdateProject,
            CrewDeleteProject,
            CrewAddMember,
            CrewUpdateMember,
            CrewRemoveMember,
            CrewMoveMember,
            CrewHoldMember,
            CrewSetMemberImage,
            CrewMemberImage,
            CrewHandbookGet,
            CrewSetHandbook,
            CrewGiveFolder,
            CrewWorkers,
            CrewEndRest,
            CrewGoals,
            CrewStartGoal,
            CrewOpenGoal,
            CrewSendGoal,
            CrewUpdateGoal,
            CrewBranchesGet,
            CrewStopGoal,
            CrewLandGoal,
            CrewDismissLanding,
            CrewTasks,
            CrewTaskDetailGet,
            CrewOldWorktreesGet,
            CrewCleanOldWorktrees,
            CrewTranscript,
            CrewAddImage,
            CrewSend,
            CrewAnswer,
            CrewStopTask,
            CrewMoveTask,
            CrewMergeTasks,
            CrewCloseTask,
            CrewLineups,
            CrewApplyLineup,
            CrewDismissLineup,
            CrewPauseAll,
            CrewResumeAll,
            CrewPauseStateGet,
            CrewInboxGet,
            CrewDigestGet,
            CrewFlowGet,
            CrewBoardGet,
            CrewThreadGet,
            CrewBoardPost,
            CrewBoardSettle,
            CrewBoardWake,
            CrewBatchRun,
            CrewForkTask,
            CrewTaskDiffGet,
            CrewChangeHandIn,
            CrewWorktreesGet,
            CrewRemoveWorktree,
            CrewClearClosedWorktrees,
            CrewWatches,
            CrewCancelWatch,
            CrewJobs,
            CrewStopJob,
            CrewMachinesGet,
            CrewDashboardGet,
            CrewHandoverGet,
            CrewAnswerAsk,
            CrewDismissAsk,
            CrewDecisionsGet,
            CrewApproveCommand,
            CrewApproveCommands,
            CrewCommandScriptGet,
            CrewDecideRule,
            CrewRuleHitsGet,
            CrewSendBack,
            PortList,
            PortInterfaces,
            PortAdd,
            PortUpdate,
            PortRemove,
            ChatHostList,
            ChatHostCreate,
            ChatHostUpdate,
            ChatHostEnd,
            ChatHostPutImage,
            ChatHostImageGet,
            ChatHostDropImage,
            RemoteStatusGet,
            RemoteSetEnabled,
            RemoteReconnect,
            RemotePairBegin,
            RemotePairCancel,
            RemotePairAnswer,
            RemotePhoneSet,
            RemotePhoneRemove,
            RemoteActivityList,
            ChatGreet,
            ChatList,
            ChatItems,
            ChatItemText,
            ChatImageGet,
            ChatAddImage,
            ChatAddFile,
            ChatStart,
            ChatCommandSend,
            ChatSeen,
            ChatEnd,
            ChatDesktopGet,
            ChatDesktopCommandSend,
            ChatAsk,
            ChatSendStateGet,
            ChatSubSessionModelsGet,
            ChatSubSessionsSwitch,
            ChatRunningTasksGet,
            ChatPromptHistoryGet,
            RemoteNoticeDismiss,
            RemotePhoneSignOut,
            RemotePhoneTerminalEnd,
            DeskNoticeList,
            DeskNoticeDismiss,
            DeskNoticeSetQuiet,
            DeskNoticeSetSight,
            StoreStatusGet,
            StoreCatalogGet,
            StorePluginGet,
            StoreImageGet,
            StoreReleaseNotesGet,
            StoreRatingGet,
            StoreSetRating,
            StoreRemoveRating,
            StoreRatingsGet,
            StoreCommentsGet,
            StoreAddComment,
            StoreRemoveComment,
            StoreLikeComment,
            StoreReport,
            PluginList,
            PluginPreviewGet,
            PluginInstall,
            PluginCancel,
            PluginUninstall,
            PluginRestore,
            PluginSetEnabled,
            PluginCheckUpdates,
            PluginUpdate,
            PluginSetAutoUpdate,
            PluginSetAccounts,
            PluginSetFolders,
            PluginLogs,
            PluginIcon,
            PluginUiCallSend,
            PluginGrantsGet,
            PluginGrantAnswer,
            PluginGrantEndNow,
            PluginGrantLogGet,
            PluginDevStatus,
            PluginDevSetEnabled,
            PluginDevBuild,
            PluginDevCancel,
            PluginDevInstall,
            PluginDevReload,
            PluginDevSetAutoReload,
            PluginDevRemove,
            PluginDevLogs,
            PluginDevUsage,
            PluginDevTool,
            DeveloperApplicationGet,
            DeveloperApply,
            DeveloperKeysGet,
            DeveloperCreateKey,
            DeveloperRevokeKey,
            DeveloperProfileGet,
            DeveloperUpdateProfile,
            DeveloperSetAvatar,
            DeveloperRemoveAvatar,
            VoiceStartSession,
            VoiceAudioChunk,
            VoiceFinish,
            VoiceCancel,
            VoicePolish,
            VoiceTestPart,
            VoiceStatusGet,
            VoiceSetKey,
            VoiceModelsList,
        ]
    )
}

/// What a daemon on another computer must not be asked from here: to stop or erase itself, to
/// delete an account, take Claude or Codex from one or sign out, or to read or write files at this
/// computer's paths, which mean nothing there. That computer's own app does these. Nor anything of
/// the store or its plugins yet: installing, changing or reaching that computer's plugins, and the
/// store's signed-in writes; its reads too, until plugins on another computer are shown here.
fn kept_from_remote(call: &Call) -> bool {
    matches!(
        call,
        Call::SystemShutdown(_)
            | Call::SystemReset(_)
            | Call::InstanceDelete(_)
            | Call::InstanceRemoveProvider(_)
            | Call::AuthLogout(_)
            | Call::BackupCreate(_)
            | Call::BackupInspect(_)
            | Call::BackupRestore(_)
            | Call::AccountArchiveCreate(_)
            | Call::AccountArchiveInspect(_)
            | Call::AccountArchiveImport(_)
            | Call::FolderAdd(_)
            | Call::DiskLocationCheck(_)
            | Call::DiskLocationRelocate(_)
            | Call::DiskLocationSetDefault(SetDefaultDiskLocation {
                to: DiskTarget::Folder { .. },
            })
            | Call::InstanceMoveDisk(MoveDisk {
                to: DiskTarget::Folder { .. },
                ..
            })
            | Call::BrowserOpenFile(_)
            | Call::StoreStatusGet(_)
            | Call::StoreCatalogGet(_)
            | Call::StorePluginGet(_)
            | Call::StoreImageGet(_)
            | Call::StoreReleaseNotesGet(_)
            | Call::StoreRatingGet(_)
            | Call::StoreSetRating(_)
            | Call::StoreRemoveRating(_)
            | Call::StoreRatingsGet(_)
            | Call::StoreCommentsGet(_)
            | Call::StoreAddComment(_)
            | Call::StoreRemoveComment(_)
            | Call::StoreLikeComment(_)
            | Call::StoreReport(_)
            | Call::PluginList(_)
            | Call::PluginPreviewGet(_)
            | Call::PluginInstall(_)
            | Call::PluginCancel(_)
            | Call::PluginUninstall(_)
            | Call::PluginRestore(_)
            | Call::PluginSetEnabled(_)
            | Call::PluginCheckUpdates(_)
            | Call::PluginUpdate(_)
            | Call::PluginSetAutoUpdate(_)
            | Call::PluginSetAccounts(_)
            | Call::PluginSetFolders(_)
            | Call::PluginLogs(_)
            | Call::PluginIcon(_)
            | Call::PluginWindowsGet(_)
            | Call::PluginWindowClosed(_)
            | Call::PluginUiFileGet(_)
            | Call::PluginUiCallSend(_)
            | Call::PluginGrantsGet(_)
            | Call::PluginGrantAnswer(_)
            | Call::PluginGrantEndNow(_)
            | Call::PluginGrantLogGet(_)
            | Call::PluginDevStatus(_)
            | Call::PluginDevSetEnabled(_)
            | Call::PluginDevBuild(_)
            | Call::PluginDevCancel(_)
            | Call::PluginDevInstall(_)
            | Call::PluginDevReload(_)
            | Call::PluginDevSetAutoReload(_)
            | Call::PluginDevRemove(_)
            | Call::PluginDevLogs(_)
            | Call::PluginDevUsage(_)
            | Call::PluginDevTool(_)
            | Call::DeveloperApplicationGet(_)
            | Call::DeveloperApply(_)
            | Call::DeveloperKeysGet(_)
            | Call::DeveloperCreateKey(_)
            | Call::DeveloperRevokeKey(_)
            | Call::DeveloperProfileGet(_)
            | Call::DeveloperUpdateProfile(_)
            | Call::DeveloperSetAvatar(_)
            | Call::DeveloperRemoveAvatar(_)
            | Call::DeskNoticeList(_)
            | Call::DeskNoticeDismiss(_)
            | Call::DeskNoticeSetQuiet(_)
            | Call::DeskNoticeSetSight(_)
    )
}

/// Events of the store and its plugins from a daemon on another computer stay there, as their
/// requests do ([`kept_from_remote`]): that computer's plugins are not shown here, and what they
/// have to tell is for that computer's own app.
pub(super) fn event_kept_from_remote(event: &Event) -> bool {
    matches!(
        event,
        Event::StoreChanged(_)
            | Event::PluginsChanged(_)
            | Event::PluginProgress(_)
            | Event::PluginUiMessage(_)
            | Event::PluginUiOpen(_)
            | Event::PluginWindowsChanged(_)
            | Event::PluginNotified(_)
            | Event::PluginGrantsChanged(_)
            | Event::PluginDevChanged(_)
            | Event::DeskNoticesChanged(_)
    )
}

fn encode(output: Result<impl Serialize, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(output?)
        .map_err(|error| ApiError::internal(format!("could not encode the answer: {error}")))
}

fn decode_error(error: DecodeError) -> ApiError {
    match error {
        DecodeError::UnknownMethod(method) => {
            ApiError::invalid_request(format!("unknown method {method:?}"))
                .with_param("method", method)
        }
        DecodeError::Params { method, source } => {
            ApiError::invalid_request(format!("invalid parameters for {method}: {source}"))
                .with_param("method", method)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use cm_proto::ErrorCode;
    use cm_proto::method::Method;

    use super::*;

    /// The window's real client calls the daemon only through `PROTOCOL_METHODS` in
    /// `src/ipc/methods.ts`, so that list must name exactly the methods cm-proto defines:
    /// a method added to (or renamed in) cm-proto fails here until the interface knows it.
    /// The names in `PROTOCOL_METHODS`, in order.
    fn listed_methods() -> Vec<&'static str> {
        let source = include_str!("../../../src/ipc/methods.ts");
        let start = source
            .find("export const PROTOCOL_METHODS = [")
            .expect("methods.ts declares PROTOCOL_METHODS");
        let list = &source[start..];
        let list = &list[..list.find(']').expect("the list ends")];
        list.split('\'').skip(1).step_by(2).collect()
    }

    #[test]
    fn the_interface_lists_exactly_the_forwarded_methods() {
        let names = listed_methods();
        let listed: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(
            listed.len(),
            names.len(),
            "PROTOCOL_METHODS repeats a method"
        );

        // The shell keeps the event subscription itself.
        let kept = [method::EventsSubscribe::NAME];
        let forwarded: BTreeSet<&str> = method::METHODS
            .iter()
            .copied()
            .filter(|name| !kept.contains(name))
            .collect();
        let unlisted: Vec<_> = forwarded.difference(&listed).collect();
        let unknown: Vec<_> = listed.difference(&forwarded).collect();
        assert!(
            unlisted.is_empty() && unknown.is_empty(),
            "methods.ts is out of step with cm-proto: add {unlisted:?} to PROTOCOL_METHODS and \
             ProtocolMethods (after `just gen`), and drop {unknown:?}"
        );
    }

    /// The window reaches the conversations the daemon runs through `rpc` for every `chat.*`
    /// request, and never opens a stream that way: `chat.watch` is the shell's own stream.
    #[test]
    fn forwards_every_chat_request_but_never_a_stream() {
        let chat = serde_json::json!({
            "instance": "0194e3a0-0000-7000-8000-000000000001",
            "session": "33333333-2222-4333-8444-555555555555",
        });
        let requests = [
            (
                "chat.hello",
                serde_json::json!({"protocol": 1, "capabilities": ["terminal"]}),
            ),
            ("chat.list", serde_json::json!({})),
            (
                "chat.items",
                serde_json::json!({"chat": chat, "cursor": "o5"}),
            ),
            (
                "chat.itemText",
                serde_json::json!({"chat": chat, "item": "a-1"}),
            ),
            (
                "chat.image",
                serde_json::json!({"chat": chat, "image": "img-1"}),
            ),
            (
                "chat.addImage",
                serde_json::json!({"instance": chat["instance"], "data": "iVBO"}),
            ),
            (
                "chat.addFile",
                serde_json::json!({"instance": chat["instance"], "name": "a.pdf", "data": "JVBE"}),
            ),
            (
                "chat.start",
                serde_json::json!({"instance": chat["instance"], "folder": "/w", "key": "s-1"}),
            ),
            (
                "chat.command",
                serde_json::json!({"chat": chat, "key": "k-1", "action": {"kind": "stop"}}),
            ),
            ("chat.seen", serde_json::json!({"chat": chat})),
            ("chat.end", serde_json::json!({"chat": chat})),
            ("chat.desktop", serde_json::json!({"chat": chat})),
            (
                "chat.desktopCommand",
                serde_json::json!({"chat": chat, "key": "d-1", "action": {"kind": "refresh", "what": "usage"}}),
            ),
            (
                "chat.ask",
                serde_json::json!({"chat": chat, "question": {"type": "repo_info"}}),
            ),
            (
                "chat.sendState",
                serde_json::json!({"chat": chat, "key": "send-1"}),
            ),
            ("chat.subSessionModels", serde_json::json!({"chat": chat})),
            ("chat.switchSubSessions", serde_json::json!({"chat": chat})),
            (
                "chat.runningTasks",
                serde_json::json!({"instance": chat["instance"]}),
            ),
            (
                "chat.promptHistory",
                serde_json::json!({"instance": chat["instance"], "folder": "/w"}),
            ),
        ];
        let chat_methods: BTreeSet<&str> = method::METHODS
            .iter()
            .copied()
            .filter(|name| name.starts_with("chat."))
            .collect();
        let covered: BTreeSet<&str> = requests.iter().map(|(name, _)| *name).collect();
        assert_eq!(covered, chat_methods, "every chat.* request is tried here");
        for (name, params) in requests {
            assert!(Call::decode(name, params).is_ok(), "{name} is forwarded");
        }

        let listed = listed_methods();
        assert!(chat_methods.iter().all(|name| listed.contains(name)));
        for stream in method::STREAM_METHODS {
            let Err(error) = Call::decode(stream, Value::Null).map_err(decode_error) else {
                panic!("{stream} is not a request");
            };
            assert_eq!(error.param("method"), Some(*stream));
            assert!(
                !listed.contains(stream),
                "the window must not list the stream {stream} as a request"
            );
        }
    }

    /// Every `store.*` and `plugin.*` request stays here while the daemon runs on another
    /// computer.
    #[test]
    fn keeps_the_store_and_plugins_from_a_remote_daemon() {
        let plugin = serde_json::json!({"plugin": "0f8fad5b-d9cb-469f-a165-70867728950e"});
        let slug = serde_json::json!({"slug": "weather"});
        let requests = [
            ("store.status", Value::Null),
            ("store.catalog", serde_json::json!({})),
            ("store.plugin", slug.clone()),
            (
                "store.image",
                serde_json::json!({"path": "weather/icon.png"}),
            ),
            (
                "store.releaseNotes",
                serde_json::json!({"slug": "weather", "version": "1.2.0"}),
            ),
            ("store.rating", slug.clone()),
            (
                "store.setRating",
                serde_json::json!({"slug": "weather", "stars": 5}),
            ),
            ("store.removeRating", slug.clone()),
            ("store.ratings", slug.clone()),
            ("store.comments", slug.clone()),
            (
                "store.addComment",
                serde_json::json!({"slug": "weather", "text": "Nice"}),
            ),
            ("store.removeComment", serde_json::json!({"comment": "c-1"})),
            (
                "store.likeComment",
                serde_json::json!({"comment": "c-1", "liked": true}),
            ),
            (
                "store.report",
                serde_json::json!({"target": {"kind": "plugin", "slug": "weather"}, "reason": "spam"}),
            ),
            ("plugin.list", Value::Null),
            ("plugin.preview", slug.clone()),
            (
                "plugin.install",
                serde_json::json!({"slug": "weather", "package": "p-1"}),
            ),
            ("plugin.cancel", slug),
            ("plugin.uninstall", plugin.clone()),
            ("plugin.restore", plugin.clone()),
            (
                "plugin.setEnabled",
                serde_json::json!({"plugin": plugin["plugin"], "enabled": false}),
            ),
            ("plugin.checkUpdates", Value::Null),
            ("plugin.update", plugin.clone()),
            ("plugin.setAutoUpdate", serde_json::json!({"enabled": true})),
            (
                "plugin.setAccounts",
                serde_json::json!({"plugin": plugin["plugin"], "accounts": []}),
            ),
            (
                "plugin.setFolders",
                serde_json::json!({"plugin": plugin["plugin"], "folders": []}),
            ),
            ("plugin.logs", plugin.clone()),
            ("plugin.icon", plugin.clone()),
            (
                "plugin.uiFile",
                serde_json::json!({"slug": "weather", "path": "ui/index.html"}),
            ),
            (
                "plugin.uiCall",
                serde_json::json!({"plugin": plugin["plugin"], "page": "main", "json": "{}"}),
            ),
            ("plugin.grants", Value::Null),
            (
                "plugin.grantAnswer",
                serde_json::json!({"grant": "0b9c2f5e", "allow": true}),
            ),
            ("plugin.grantEnd", serde_json::json!({"grant": "0b9c2f5e"})),
            ("plugin.grantLog", serde_json::json!({"limit": 20})),
            ("plugin.devStatus", Value::Null),
            ("plugin.devSetEnabled", serde_json::json!({"enabled": true})),
            (
                "plugin.devBuild",
                serde_json::json!({"folder": "/tmp/weather"}),
            ),
            ("plugin.devCancel", Value::Null),
            ("plugin.devInstall", serde_json::json!({"package": "p-1"})),
            ("plugin.devReload", plugin.clone()),
            (
                "plugin.devSetAutoReload",
                serde_json::json!({"plugin": plugin["plugin"], "enabled": false}),
            ),
            (
                "plugin.devRemove",
                serde_json::json!({"plugin": plugin["plugin"], "deleteData": false}),
            ),
            ("plugin.windows", Value::Null),
            (
                "plugin.windowClosed",
                serde_json::json!({"id": "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60", "reason": "byPerson"}),
            ),
            ("plugin.devLogs", plugin.clone()),
            ("plugin.devUsage", plugin.clone()),
            (
                "plugin.devTool",
                serde_json::json!({"name": "dev_plugin_logs", "arguments": {}}),
            ),
            ("developer.application", Value::Null),
            (
                "developer.apply",
                serde_json::json!({"displayName": "Sky", "contact": "sky@example.com", "reason": "Plugins"}),
            ),
            ("developer.keys", Value::Null),
            (
                "developer.createKey",
                serde_json::json!({"name": "Mac", "scopes": ["stats:read"], "expiresInDays": 30}),
            ),
            ("developer.revokeKey", serde_json::json!({"id": "k-1"})),
            ("developer.profile", Value::Null),
            (
                "developer.updateProfile",
                serde_json::json!({"website": "https://sky.example.com/"}),
            ),
            (
                "developer.setAvatar",
                serde_json::json!({"file": "/Users/sky/Pictures/sky.png"}),
            ),
            ("developer.removeAvatar", Value::Null),
        ];
        let store_and_plugins: BTreeSet<&str> = method::METHODS
            .iter()
            .copied()
            .filter(|name| {
                name.starts_with("store.")
                    || name.starts_with("plugin.")
                    || name.starts_with("developer.")
            })
            .collect();
        let covered: BTreeSet<&str> = requests.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            covered, store_and_plugins,
            "every store.*, plugin.* and developer.* request is tried here"
        );
        for (name, params) in requests {
            let call =
                Call::decode(name, params).unwrap_or_else(|error| panic!("{name}: {error:?}"));
            assert!(
                kept_from_remote(&call),
                "{name} reached another computer's daemon"
            );
        }
    }

    /// Every `store.*` and `plugin.*` event of a daemon on another computer stays there; the
    /// others come through.
    #[test]
    fn keeps_the_store_and_plugin_events_of_a_remote_daemon() {
        let plugin = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let samples = [
            (
                "store.changed",
                serde_json::json!({"open": true, "installable": true}),
            ),
            (
                "plugin.changed",
                serde_json::json!({"plugins": [], "removed": [], "autoUpdate": true}),
            ),
            (
                "plugin.progress",
                serde_json::json!({
                    "slug": "weather",
                    "phase": "downloading",
                    "receivedBytes": 1,
                    "totalBytes": 2,
                }),
            ),
            (
                "plugin.uiMessage",
                serde_json::json!({"plugin": plugin, "page": "main", "json": "{}"}),
            ),
            (
                "plugin.uiOpen",
                serde_json::json!({"plugin": plugin, "page": "main"}),
            ),
            (
                "plugin.windowsChanged",
                serde_json::json!({"linked": [], "floating": []}),
            ),
            (
                "plugin.notified",
                serde_json::json!({
                    "plugin": plugin,
                    "slug": "weather",
                    "name": "Weather",
                    "title": "Rain",
                    "body": "",
                    "at": "2026-12-12T08:00:00Z",
                }),
            ),
            ("plugin.grantsChanged", serde_json::json!({"grants": []})),
            (
                "plugin.devChanged",
                serde_json::json!({
                    "access": "developer",
                    "tier": "regular",
                    "enabled": true,
                    "turnedOff": null,
                    "build": null,
                    "plugins": [],
                }),
            ),
        ];
        let store_and_plugins: BTreeSet<&str> = cm_proto::plugin_api::exposed_events()
            .iter()
            .map(|exposed| exposed.event)
            .filter(|name| name.starts_with("store.") || name.starts_with("plugin."))
            .collect();
        let covered: BTreeSet<&str> = samples.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            covered, store_and_plugins,
            "every store.* and plugin.* event is tried here"
        );
        for (name, data) in samples {
            let event: Event =
                serde_json::from_value(serde_json::json!({"event": name, "data": data}))
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(
                event_kept_from_remote(&event),
                "{name} came from another computer's daemon"
            );
        }
        assert!(!event_kept_from_remote(&Event::DaemonStopping));
        assert!(!event_kept_from_remote(&Event::SharePagesChanged));
    }

    #[test]
    fn rejects_unknown_methods_and_bad_parameters_like_the_daemon() {
        let unknown = Call::decode("instance.explode", Value::Null).map_err(decode_error);
        let Err(error) = unknown else {
            panic!("instance.explode is not a protocol method");
        };
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("method"), Some("instance.explode"));

        let bad = Call::decode("instance.start", serde_json::json!({"wait": true}));
        let Err(error) = bad.map_err(decode_error) else {
            panic!("instance.start needs an instance");
        };
        assert_eq!(error.param("method"), Some("instance.start"));
    }
}
