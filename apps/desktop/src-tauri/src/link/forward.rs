//! Passes a request from the window to the daemon. Decoding it here first makes a malformed
//! request fail exactly as it would in the daemon, and because the match must name every
//! protocol method, a new method can't be forgotten.

use cm_client::Client;
use cm_proto::ApiError;
use cm_proto::method::{self, Call, DecodeError};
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
        }
    };
}

pub(super) async fn call(client: &Client, method: &str, params: Value) -> Result<Value, ApiError> {
    let call = Call::decode(method, params).map_err(decode_error)?;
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
            InstanceSessions,
            InstanceUsageGet,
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
            CrewStopGoal,
            CrewLandGoal,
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
            CrewBatchRun,
            CrewForkTask,
            CrewTaskDiffGet,
            CrewChangeHandIn,
            CrewWorktreesGet,
            CrewRemoveWorktree,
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
            ChatDesktopGet,
            ChatDesktopCommandSend,
            ChatAsk,
            ChatRunningTasksGet,
            RemoteNoticeDismiss,
            RemotePhoneSignOut,
            RemotePhoneTerminalEnd,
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
                "chat.runningTasks",
                serde_json::json!({"instance": chat["instance"]}),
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
