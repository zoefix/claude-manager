//! Checks the names, tags, missing keys and number widths `api.json` gives against the types the
//! daemon reads and writes: JSON made from the public types goes through them and comes back.

use std::collections::BTreeSet;

use cm_proto::Event;
use cm_proto::method::{self, Method};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::fit::Reader;
use super::sample::Sampler;
use super::{EVERYTHING, functions};
use crate::model::Type;

#[test]
fn what_the_daemon_reads_it_writes_the_same() {
    let wrong: Vec<String> = passages().iter().flat_map(differences).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn numbers_are_as_wide_as_the_daemons() {
    let mut seen = BTreeSet::new();
    let mut wrong = Vec::new();
    for passage in passages() {
        let mut sampler = Sampler::default();
        while passage.sample(&mut sampler).is_some() {}
        for place in sampler.numbers.difference(&seen) {
            let mut sampler = Sampler::too_big_at(place);
            let mut samples = std::iter::from_fn(|| {
                let sample = passage.sample(&mut sampler)?;
                Some((sample, sampler.numbers.contains(place)))
            });
            let (sample, _) = samples.find(|(_, has_it)| *has_it).unwrap();
            // Reading fails, or leaves out what it can't read.
            let written = (passage.through)(&sample).unwrap_or_default();
            if BIG.iter().any(|big| holds(&written, &json!(big))) {
                wrong.push(format!("{place} is wider for the daemon"));
            }
        }
        seen.extend(sampler.numbers);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(seen.len() > 100, "{seen:?}");
}

/// One more than each whole number type below 64 bits has room for.
const BIG: [i64; 6] = [1 << 7, 1 << 8, 1 << 15, 1 << 16, 1 << 31, 1 << 32];

fn holds(json: &Value, number: &Value) -> bool {
    match json {
        Value::Array(items) => items.iter().any(|item| holds(item, number)),
        Value::Object(fields) => fields.values().any(|value| holds(value, number)),
        other => other == number,
    }
}

/// A public type and the daemon's own of the same JSON.
struct Passage {
    /// The method or event it belongs to.
    name: &'static str,
    ty: Option<Type>,
    /// Reads JSON into the daemon's type and writes it again.
    through: Through,
}

type Through = Box<dyn Fn(&Value) -> serde_json::Result<Value>>;

impl Passage {
    fn sample(&self, sampler: &mut Sampler<'_>) -> Option<Value> {
        sampler.next(self.ty.as_ref(), self.name)
    }
}

fn passages() -> Vec<Passage> {
    let mut passages = Vec::new();
    for function in functions(&EVERYTHING) {
        let name = function.method;
        let Some((params, output)) = wire(name) else {
            panic!("add the type of {name} to the list in this file");
        };
        passages.push(Passage {
            name,
            ty: function.params.clone(),
            through: Box::new(params),
        });
        passages.push(Passage {
            name,
            ty: function.result.clone(),
            through: Box::new(output),
        });
    }
    passages.extend(EVERYTHING.events.iter().map(|event| Passage {
        name: event.event,
        ty: event.payload.clone(),
        through: Box::new(|payload| read_and_write_event(event.event, payload)),
    }));
    passages
}

type ReadAndWrite = fn(&Value) -> serde_json::Result<Value>;

fn read_and_write<T: Serialize + DeserializeOwned>(json: &Value) -> serde_json::Result<Value> {
    serde_json::to_value(T::deserialize(json)?)
}

fn read_and_write_event(name: &str, payload: &Value) -> serde_json::Result<Value> {
    let whole = match payload {
        Value::Null => json!({"event": name}),
        payload => json!({"event": name, "data": payload}),
    };
    let mut written = read_and_write::<Event>(&whole)?;
    assert_eq!(written["event"], name);
    Ok(written["data"].take())
}

fn differences(passage: &Passage) -> Vec<String> {
    let mut sampler = Sampler::default();
    let mut reader = Reader::default();
    let mut wrong = BTreeSet::new();
    while let Some(sample) = passage.sample(&mut sampler) {
        match (passage.through)(&sample) {
            Ok(written) => {
                wrong.extend(
                    passage
                        .ty
                        .as_ref()
                        .and_then(|ty| reader.misfit(ty, &written)),
                );
                wrong.extend(change(&sample, &written));
            }
            Err(error) => return vec![format!("{}: {error}, reading {sample}", passage.name)],
        }
    }
    // The daemon leaves out what is empty, zero, false or another default, but not every time.
    let lost = sampler.made.difference(&reader.seen);
    wrong.extend(lost.map(|place| format!("{place} never came back")));
    let name = passage.name;
    wrong
        .iter()
        .map(|wrong| format!("{name}: {wrong}"))
        .collect()
}

/// Where a value that is in both is not the same, and how.
fn change(sample: &Value, written: &Value) -> Option<String> {
    match (sample, written) {
        (Value::Object(sample), Value::Object(written)) => {
            sample.iter().find_map(|(key, sample)| {
                let change = change(sample, written.get(key)?)?;
                Some(format!(".{key}{change}"))
            })
        }
        (Value::Array(sample), Value::Array(written)) if sample.len() == written.len() => {
            let mut pairs = sample.iter().zip(written);
            pairs.find_map(|(sample, written)| Some(format!("[]{}", change(sample, written)?)))
        }
        _ if sample == written => None,
        _ => Some(format!(": {sample} became {written}")),
    }
}

/// Reads and writes a method's parameters, and its answer.
fn wire(method: &str) -> Option<(ReadAndWrite, ReadAndWrite)> {
    macro_rules! methods {
        ($($marker:ident),+ $(,)?) => {
            match method {
                $(method::$marker::NAME => Some((
                    read_and_write::<<method::$marker as Method>::Params>,
                    read_and_write::<<method::$marker as Method>::Output>,
                )),)+
                _ => None,
            }
        };
    }
    methods! {
        SystemStatus, AuthStatusGet, AuthSignInOptions, AuthSendCode, AuthRegister, AuthLogin,
        AuthLogout, AuthStartWebSignIn, AuthCancelWebSignIn, AuthPasskeys, AuthRemovePasskey,
        AuthAddPasskey, AuthIdentities, ProfileUpdate, ProfileSetAvatar, ProfileRemoveAvatar,
        UpdateStatusGet, UpdateCheck, UpdateDownload, UpdateFileGet, UpdateWithoutPatch,
        SystemSnapshot, SystemShutdown, SystemDoctor, SystemDiskUsage, FeedbackPrepare,
        FeedbackAddImage, FeedbackRemoveImage, FeedbackSubmit, FeedbackDiscard, FeedbackClaudeList,
        FeedbackClaudeGet, SharePageList, SharePageSetEnabled, SharePageSetExpiry, SharePageDelete,
        StoreStatusGet, StoreCatalogGet, StorePluginGet, StoreImageGet, StoreReleaseNotesGet, StoreRatingGet, StoreSetRating, StoreRemoveRating, StoreRatingsGet, StoreCommentsGet, StoreAddComment, StoreRemoveComment, StoreLikeComment, StoreReport, PluginList, PluginPreviewGet, PluginInstall, PluginCancel, PluginUninstall, PluginRestore, PluginSetEnabled, PluginCheckUpdates, PluginUpdate, PluginSetAutoUpdate, PluginSetAccounts, PluginSetFolders, PluginLogs, PluginIcon, PluginWindowsGet, PluginWindowClosed, PluginUiFileGet, PluginUiCallSend,
        PluginGrantsGet, PluginGrantAnswer, PluginGrantEndNow, PluginGrantLogGet,
        PluginDevStatus, PluginDevSetEnabled, PluginDevBuild, PluginDevCancel, PluginDevInstall,
        PluginDevReload, PluginDevSetAutoReload, PluginDevRemove, PluginDevLogs, PluginDevUsage,
        PluginDevTool, DeveloperApplicationGet, DeveloperApply, DeveloperKeysGet,
        DeveloperCreateKey, DeveloperRevokeKey, DeveloperProfileGet, DeveloperUpdateProfile,
        DeveloperSetAvatar, DeveloperRemoveAvatar,
        SystemReset, EventsSubscribe, InstanceList, InstanceGet, InstanceCreate, InstanceUpdate,
        InstanceDelete, InstanceSetAvatar, InstanceClearAvatar, InstanceAvatarGet, InstanceStart,
        InstanceStop, InstanceRestart, InstanceStopAll, InstanceMoveDisk, InstanceMoveDiskCancel,
        InstanceMoveDiskBack, InstanceMoveDiskRemoveOld, InstanceMoveDiskKeepOld, InstanceSessions,
        InstanceUsageGet,
        InstanceQuotaGet, InstructionsGet, InstructionsSet, HardwarePresets, ClaudeLaunchOptions,
        ClaudeModelsGet, EngineAuthorize, EngineSubmitCode, EngineOpenPage, EngineCancel, EngineRefresh,
        EngineSignOut, EngineDeclineOffer, InstanceAddProvider, InstanceRemoveProvider,
        CodexSignInStart, CodexOpenSignInPage, CodexCancelSignIn, CodexSignOut, CodexRefresh,
        CodexModelsGet, CodexInstructionsGet, CodexInstructionsSet, BrowserOpen, BrowserOpenFile,
        BrowserClose, BrowserStatusGet,
        BrowserClaudeExtension, BrowserLocalServicesList, BrowserLocalServiceSet, BrowserLocalServiceRemove, ProxyList,
        ProxyCreate, ProxyUpdate, ProxyDelete, ProxyTest, ProxyRecheck, ProxyTestDraft, ProxyParseLink,
        FolderList, FolderAdd, FolderSetAccess, FolderSetReadOnly, FolderRemove, FolderRefresh,
        FolderCheck, FolderWorkspace, DiskLocationList, DiskLocationCheck, DiskLocationRecheck,
        DiskLocationSetDefault, DiskLocationRelocate, PrefsGet, PrefsUpdate, CrossAccountSetConsent,
        WallpaperBeginUpload,
        WallpaperUploadChunk, WallpaperSet, WallpaperClear, WallpaperGet, ShortcutsStatus,
        ShortcutsInstall, ShortcutsUninstall, BackupCreate, BackupInspect, BackupRestore,
        AccountArchiveCreate, AccountArchiveInspect, AccountArchiveImport, AccountArchiveCancel,
        ComponentsList, ComponentsInstall, ComponentsCancel, ComponentsRemove, LoginDismiss,
        GuardList, GuardRestore, McpList, McpSetEnabled, McpAdd, McpRemove, HostStatus, HostStop,
        HostUsageGet, PortList, PortInterfaces, PortAdd, PortUpdate, PortRemove, SshList, SshEnable,
        SshDisable, SshTest, SshServerList, SshServerAdd, SshServerUpdate, SshServerRemove,
        SshServerSetAccess, SshServerTest, SshServerInstallKey, SshServerScanConfig,
        SshServerImport, SshServerActivityList, SshServerCloseForward, ConversationsInUse,
        ConversationsOrigins, ConversationsStatus, ConversationsLabels, ConversationsRename,
        ConversationsPin, ConversationsDelete, ConversationsContinueInDesktop, ConversationsIndex,
        ConversationsArrangeProjects,
        ConversationsLink, TeamAgents, TeamDetectAgents, TeamAgentCatalog, TeamAddAgent,
        TeamUpdateAgent, TeamRemoveAgent, TeamCheckAgent, TeamAgentOptions, CrewProjects,
        CrewCreateProject, CrewUpdateProject, CrewDeleteProject, CrewAddMember, CrewUpdateMember,
        CrewRemoveMember, CrewMoveMember, CrewHoldMember, CrewSetMemberImage, CrewMemberImage,
        CrewHandbookGet, CrewSetHandbook, CrewGiveFolder, CrewWorkers, CrewEndRest, CrewGoals,
        CrewStartGoal, CrewOpenGoal, CrewSendGoal, CrewUpdateGoal, CrewBranchesGet, CrewStopGoal,
        CrewLandGoal, CrewDismissLanding,
        CrewTasks, CrewTaskDetailGet, CrewOldWorktreesGet, CrewCleanOldWorktrees, CrewTranscript,
        CrewAddImage, CrewSend, CrewAnswer, CrewStopTask, CrewMoveTask, CrewMergeTasks,
        CrewCloseTask, CrewInboxGet, CrewDigestGet, CrewFlowGet, CrewBoardGet, CrewThreadGet,
        CrewBoardPost, CrewBoardSettle, CrewBoardWake, CrewBatchRun, CrewForkTask,
        CrewTaskDiffGet, CrewChangeHandIn, CrewWorktreesGet, CrewRemoveWorktree,
        CrewClearClosedWorktrees, CrewWatches,
        CrewCancelWatch, CrewJobs, CrewStopJob, CrewMachinesGet, CrewDashboardGet, CrewHandoverGet,
        CrewAnswerAsk, CrewDismissAsk, CrewDecisionsGet, CrewApproveCommand, CrewApproveCommands,
        CrewCommandScriptGet, CrewDecideRule, CrewRuleHitsGet, CrewSendBack,
        CrewLineups, CrewApplyLineup, CrewDismissLineup, CrewPauseAll, CrewResumeAll,
        CrewPauseStateGet, ChatHostList, ChatHostCreate, ChatHostUpdate, ChatHostEnd,
        ChatHostPutImage, ChatHostImageGet, ChatHostDropImage, RemoteStatusGet, RemoteSetEnabled,
        RemoteReconnect, RemotePairBegin, RemotePairCancel, RemotePairAnswer, RemotePhoneSet,
        RemotePhoneRemove, RemoteActivityList, ChatGreet, ChatList, ChatItems, ChatItemText,
        ChatImageGet, ChatAddImage, ChatAddFile, ChatStart, ChatCommandSend, ChatSeen, ChatEnd,
        ChatDesktopGet, ChatDesktopCommandSend, ChatAsk, ChatSendStateGet,
        ChatSubSessionModelsGet, ChatSubSessionsSwitch, ChatRunningTasksGet,
        ChatPromptHistoryGet, RemoteNoticeDismiss,
        RemotePhoneSignOut, RemotePhoneTerminalEnd, DeskNoticeList, DeskNoticeDismiss,
        DeskNoticeSetQuiet, DeskNoticeSetSight, VoiceStartSession, VoiceAudioChunk,
        VoiceFinish, VoiceCancel, VoicePolish, VoiceTestPart, VoiceStatusGet, VoiceSetKey,
        VoiceModelsList, TerminalAttach, ChatHostAttach, LogsTail,
        SshConnect, DesktopOpen, SshServerTerminal, TeamTaskToolsStream, ChatWatch,
        PluginLinkedWindow,
    }
}
