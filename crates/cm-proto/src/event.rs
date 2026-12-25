//! Events pushed to subscribed clients. Each carries a whole entity, never a diff, so a
//! duplicated or reordered event is harmless.

use std::collections::BTreeMap;

use cm_model::{FolderId, InstanceId, Preferences, Proxy, ProxyId, SessionId};
use serde::{Deserialize, Serialize};

use crate::app_store::StoreStatus;
use crate::auth::AuthStatus;
use crate::chat_host::ChatHost;
use crate::components::ComponentInfo;
use crate::delivery::DeliveryUpdate;
use crate::desk_notices::DeskNotices;
use crate::desktop_app::{DesktopWanted, GuestBrowserState};
use crate::disk_location::DiskLocations;
use crate::disk_move::{DiskMoveEnded, DiskMoveProgress};
use crate::feedback::{ClaudeFeedbackSummary, FeedbackProgress};
use crate::login::{LoginFinished, LoginRequest};
use crate::plugin::{InstalledPlugins, PluginProgress, PluginUiMessage, PluginUiPage};
use crate::plugin_dev::DevStatus;
use crate::plugin_grant::PluginGrantsChanged;
use crate::plugin_notice::PluginNotice;
use crate::plugin_windows::PluginWindows;
use crate::proxy::ProxyHealthChanged;
use crate::remote::{PairingView, RemoteStatus};
use crate::status::{BootPhase, InstanceStatus, SessionInfo};
use crate::team::HostAgent;
use crate::traffic::TrafficSample;
use crate::update::UpdateStatus;
use crate::view::{FolderView, InstanceView, Snapshot};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "event", content = "data")]
pub enum Event {
    /// The complete state; first event after subscribing, and again after falling behind.
    #[serde(rename = "snapshot")]
    Snapshot(Box<Snapshot>),
    #[serde(rename = "instance.changed")]
    InstanceChanged(Box<InstanceView>),
    #[serde(rename = "instance.removed")]
    InstanceRemoved(Removed<InstanceId>),
    #[serde(rename = "instance.status")]
    InstanceStatus(Box<StatusChanged>),
    #[serde(rename = "instance.progress")]
    InstanceProgress(Progress),
    /// A running account's network traffic, once a second; a last one at 0/0 when it stops.
    #[serde(rename = "instance.traffic")]
    InstanceTraffic(TrafficSample),
    /// The copying and checking of an account's Linux disk moves along; its stage is in the
    /// account's state too.
    #[serde(rename = "instance.moveDisk.progress")]
    DiskMoveProgress(DiskMoveProgress),
    #[serde(rename = "instance.moveDisk.ended")]
    DiskMoveEnded(Box<DiskMoveEnded>),
    #[serde(rename = "session.opened")]
    SessionOpened(SessionInfo),
    #[serde(rename = "session.closed")]
    SessionClosed(SessionClosed),
    #[serde(rename = "proxy.changed")]
    ProxyChanged(Proxy),
    #[serde(rename = "proxy.removed")]
    ProxyRemoved(Removed<ProxyId>),
    /// An account's connections through its proxy started or stopped working.
    #[serde(rename = "proxy.health")]
    ProxyHealth(ProxyHealthChanged),
    #[serde(rename = "folder.changed")]
    FolderChanged(FolderView),
    #[serde(rename = "folder.removed")]
    FolderRemoved(Removed<FolderId>),
    /// Boxed like the other large payloads; the JSON is the preferences themselves.
    #[serde(rename = "prefs.changed")]
    PrefsChanged(Box<Preferences>),
    /// A place of accounts' Linux disks was added, moved, went away or came back, or new
    /// accounts' disks go elsewhere; every place, whole.
    #[serde(rename = "diskLocation.changed")]
    DiskLocationsChanged(Box<DiskLocations>),
    /// Installed, removed, or progress while installing (at most four a second).
    #[serde(rename = "component.changed")]
    ComponentChanged(ComponentInfo),
    /// Claude Code asked to open a sign-in page.
    #[serde(rename = "login.requested")]
    LoginRequested(LoginRequest),
    #[serde(rename = "login.finished")]
    LoginFinished(LoginFinished),
    /// An authorization started, waits for its code, or ended (`docs/engines.md`).
    #[serde(rename = "engine.authorization")]
    EngineAuthorization(Box<crate::engine::EngineAuthorization>),
    /// Whether an account's conversations may use the one somebody just signed in to its Claude
    /// Desktop with is asked, or no more.
    #[serde(rename = "engine.offer")]
    EngineOffer(crate::engine::EngineOfferChanged),
    /// An account's Claude Code offers other models or efforts than before; the list, whole.
    #[serde(rename = "claude.modelsChanged")]
    ClaudeModelsChanged(Box<crate::claude_models::ClaudeModels>),
    /// Kept for versions up to 0.1.62; no longer sent, as no browser of an account runs on this
    /// computer.
    #[serde(rename = "browser.status")]
    BrowserStatus(crate::BrowserStatus),
    /// A desktop app of an account is wanted on screen, such as its Google Chrome for a page
    /// opened there. `Snapshot::desktop_wanted` has those still waiting, so
    /// a client that starts later learns of them too.
    #[serde(rename = "desktop.wanted")]
    DesktopWanted(DesktopWanted),
    /// Kept for versions up to 0.1.62; no longer sent: the accounts' browser is always Google
    /// Chrome in their Linux.
    #[serde(rename = "browser.guest")]
    GuestBrowser(GuestBrowserState),
    #[serde(rename = "notice")]
    Notice(Notice),
    /// Signing in or out, the connection to the server, or the profile changed.
    #[serde(rename = "auth.changed")]
    AuthChanged(Box<AuthStatus>),
    /// A check, a download's progress (at most four a second), or the required state changed.
    #[serde(rename = "update.changed")]
    UpdateChanged(Box<UpdateStatus>),
    /// An account's conversation titles or pins changed; carries the account's whole list.
    #[serde(rename = "conversations.labels")]
    ConversationLabelsChanged(crate::ConversationLabels),
    /// An account's conversation list changed: a conversation came, went or was retitled, a
    /// project was arranged or a sub-session linked; clients read `conversations.index` again.
    #[serde(rename = "conversations.indexChanged")]
    ConversationIndexChanged(crate::ConversationIndexChanged),
    /// The registered agents on this computer changed; carries the whole list.
    #[serde(rename = "team.agents")]
    TeamAgents(Vec<HostAgent>),
    /// A project of the crew was made or changed; whole (`docs/crew.md`).
    #[serde(rename = "crew.project")]
    CrewProject(Box<crate::crew::CrewProject>),
    #[serde(rename = "crew.projectRemoved")]
    CrewProjectRemoved(Removed<String>),
    #[serde(rename = "crew.handbook")]
    CrewHandbook(Box<crate::crew::CrewHandbook>),
    /// Every account and agent of the crew as it is now, at most once a second.
    #[serde(rename = "crew.workers")]
    CrewWorkers(Vec<crate::crew::CrewWorker>),
    #[serde(rename = "crew.goal")]
    CrewGoal(Box<crate::crew::CrewGoal>),
    /// A task changed; whole.
    #[serde(rename = "crew.task")]
    CrewTask(Box<crate::crew_tasks::CrewTask>),
    /// What an agent's task added to its transcript (`job` is the task).
    #[serde(rename = "crew.taskEvents")]
    CrewTaskEvents(Box<crate::team_live::TeamJobEvents>),
    #[serde(rename = "crew.lineup")]
    CrewLineup(Box<crate::crew_lineup::CrewLineup>),
    #[serde(rename = "crew.pauseState")]
    CrewPauseState(crate::teams_pause::TeamsPauseState),
    /// A watch or a member's wait was made or ended; whole.
    #[serde(rename = "crew.watch")]
    CrewWatch(Box<crate::crew_waits::CrewWatch>),
    /// A background job of a lead or member started or ended; whole.
    #[serde(rename = "crew.job")]
    CrewJob(Box<crate::crew_jobs::CrewJob>),
    /// What waits for the person in a project changed; the whole list.
    #[serde(rename = "crew.inbox")]
    CrewInbox(Box<crate::crew_overview::CrewInbox>),
    /// Threads of a goal's board changed (`docs/crew-board.md`); each whole, with the budget.
    #[serde(rename = "crew.board")]
    CrewBoard(Box<crate::crew_board::CrewBoardChange>),
    /// A registered SSH server was added, changed or removed; carries the whole list.
    #[serde(rename = "sshServer.changed")]
    SshServersChanged(Vec<crate::SshServer>),
    /// An account copy the company delivered is downloading, importing, imported or failed.
    #[serde(rename = "delivery.changed")]
    DeliveryChanged(Box<DeliveryUpdate>),
    /// An account export, inspection or import named by its client moves along.
    #[serde(rename = "account.archive.progress")]
    AccountArchiveProgress(Box<crate::AccountArchiveProgress>),
    /// A bug report or suggestion is being packed or sent.
    #[serde(rename = "feedback.progress")]
    FeedbackProgress(FeedbackProgress),
    /// An account's Claude sent a report by itself with the built-in `cm-feedback` tool.
    #[serde(rename = "feedback.claudeSent")]
    FeedbackClaudeSent(Box<ClaudeFeedbackSummary>),
    /// An account's Claude published, changed or removed a share page; the list is read again
    /// with `sharePage.list`.
    #[serde(rename = "sharePage.changed")]
    SharePagesChanged,
    /// A chat host was created, or its `record`, a role's state or its viewers changed.
    #[serde(rename = "chatHost.changed")]
    ChatHostChanged(Box<ChatHost>),
    /// A chat host ended for good: `chatHost.end`, its account deleted, or left unattached.
    #[serde(rename = "chatHost.removed")]
    ChatHostRemoved(Removed<String>),
    /// Anything in phone remote control changed: the switch, the relay connection, a phone (its
    /// presence, session, name or switches), the pairing under way, or keeping awake.
    #[serde(rename = "remote.changed")]
    RemoteChanged(Box<RemoteStatus>),
    /// Adding a phone moved along; `remote.changed` follows with the same pairing.
    #[serde(rename = "remote.pairing")]
    RemotePairing(Box<PairingView>),
    /// An open conversation's list entry, whole: at once when it comes to need the person or is
    /// unseen no more, else at most once a second for each conversation
    /// (`docs/daemon-chat/stage2.md`).
    #[serde(rename = "chat.listChanged")]
    ChatListChanged(Box<crate::chat::ChatListChanged>),
    /// A live conversation's running tasks, whole (`docs/protocol.md`, 背景任務): at once when
    /// one starts or ends, else at most every [`crate::RUNNING_TASKS_EVERY`].
    #[serde(rename = "chat.tasks")]
    ChatTasks(Box<crate::chat_tasks::ChatRunningTasks>),
    /// Anything `store.status` says of the plugin store changed.
    #[serde(rename = "store.changed")]
    StoreChanged(StoreStatus),
    /// Anything about the plugins here changed: one installed, updated, removed, restored,
    /// turned on or off, stopped by the blocklist, its state, accounts or update, or the
    /// auto-update switch. The list, whole.
    #[serde(rename = "plugin.changed")]
    PluginsChanged(Box<InstalledPlugins>),
    /// An install or update under way moved along.
    #[serde(rename = "plugin.progress")]
    PluginProgress(PluginProgress),
    /// A plugin sent one of its pages JSON text.
    #[serde(rename = "plugin.uiMessage")]
    PluginUiMessage(Box<PluginUiMessage>),
    /// A plugin asks to show one of its pages.
    #[serde(rename = "plugin.uiOpen")]
    PluginUiOpen(PluginUiPage),
    /// The windows plugins want open changed; all of them, for the app's shell alone.
    #[serde(rename = "plugin.windowsChanged")]
    PluginWindowsChanged(Box<PluginWindows>),
    /// A plugin sent a notification (`notify.send`), past its permission and rate limit.
    #[serde(rename = "plugin.notified")]
    PluginNotified(Box<PluginNotice>),
    /// A session an official plugin asked for changed: asked for, allowed, connected, lost its
    /// connection, or ended. Those that have not ended, whole.
    #[serde(rename = "plugin.grantsChanged")]
    PluginGrantsChanged(Box<PluginGrantsChanged>),
    /// Anything about developer mode changed: switched on or off, who may use it, a build
    /// moved along (at most four times a second), or a plugin loaded from a folder changed.
    /// The status, whole.
    #[serde(rename = "plugin.devChanged")]
    PluginDevChanged(Box<DevStatus>),
    /// What the app's own notice window is to show changed; all of it.
    #[serde(rename = "deskNotice.changed")]
    DeskNoticesChanged(Box<DeskNotices>),
    /// What voice input recognized so far (`docs/voice-input.md`).
    #[serde(rename = "voice.partial")]
    VoicePartial(crate::voice::VoicePartial),
    /// The polished text so far, at most about ten a second.
    #[serde(rename = "voice.polishing")]
    VoicePolishing(crate::voice::VoicePolishing),
    #[serde(rename = "daemon.stopping")]
    DaemonStopping,
}

impl Event {
    /// The account an event is about, for per-account subscriptions.
    pub fn instance(&self) -> Option<InstanceId> {
        match self {
            Self::InstanceChanged(view) => Some(view.instance.id),
            Self::InstanceRemoved(removed) => Some(removed.id),
            Self::InstanceStatus(change) => Some(change.instance),
            Self::InstanceProgress(progress) => Some(progress.instance),
            Self::InstanceTraffic(sample) => Some(sample.instance),
            Self::DiskMoveProgress(progress) => Some(progress.instance),
            Self::DiskMoveEnded(ended) => Some(ended.instance),
            Self::SessionOpened(session) => Some(session.instance),
            Self::SessionClosed(closed) => Some(closed.instance),
            Self::Notice(notice) => notice.instance,
            Self::ProxyHealth(change) => Some(change.instance),
            Self::LoginRequested(request) => Some(request.instance),
            Self::LoginFinished(finished) => Some(finished.instance),
            Self::EngineAuthorization(authorization) => Some(authorization.instance),
            Self::EngineOffer(changed) => Some(changed.instance),
            Self::ClaudeModelsChanged(models) => Some(models.instance),
            Self::BrowserStatus(status) => Some(status.instance),
            Self::DesktopWanted(wanted) => Some(wanted.instance),
            Self::ConversationLabelsChanged(labels) => Some(labels.instance),
            Self::ConversationIndexChanged(changed) => Some(changed.instance),
            Self::FeedbackClaudeSent(sent) => Some(sent.instance),
            Self::ChatHostChanged(host) => Some(host.instance),
            Self::ChatListChanged(changed) => {
                Some(InstanceId::from(changed.entry.chat.instance.as_uuid()))
            }
            Self::ChatTasks(changed) => Some(InstanceId::from(changed.chat.instance.as_uuid())),
            Self::Snapshot(_)
            | Self::ProxyChanged(_)
            | Self::ProxyRemoved(_)
            | Self::FolderChanged(_)
            | Self::FolderRemoved(_)
            | Self::PrefsChanged(_)
            // Each place may hold several accounts.
            | Self::DiskLocationsChanged(_)
            | Self::ComponentChanged(_)
            | Self::AuthChanged(_)
            | Self::GuestBrowser(_)
            | Self::UpdateChanged(_)
            | Self::TeamAgents(_)
            // A project spans several accounts.
            | Self::CrewProject(_)
            | Self::CrewProjectRemoved(_)
            | Self::CrewHandbook(_)
            | Self::CrewWorkers(_)
            | Self::CrewGoal(_)
            | Self::CrewTask(_)
            | Self::CrewTaskEvents(_)
            | Self::CrewLineup(_)
            | Self::CrewPauseState(_)
            | Self::CrewWatch(_)
            | Self::CrewJob(_)
            | Self::CrewInbox(_)
            | Self::CrewBoard(_)
            | Self::SshServersChanged(_)
            | Self::DeliveryChanged(_)
            | Self::FeedbackProgress(_)
            | Self::AccountArchiveProgress(_)
            | Self::SharePagesChanged
            | Self::RemoteChanged(_)
            | Self::RemotePairing(_)
            | Self::VoicePartial(_)
            | Self::VoicePolishing(_)
            // Only its id is left.
            | Self::ChatHostRemoved(_)
            | Self::StoreChanged(_)
            | Self::PluginsChanged(_)
            | Self::PluginProgress(_)
            | Self::PluginUiMessage(_)
            | Self::PluginUiOpen(_)
            | Self::PluginWindowsChanged(_)
            | Self::PluginNotified(_)
            | Self::PluginGrantsChanged(_)
            | Self::PluginDevChanged(_)
            // They are of several accounts.
            | Self::DeskNoticesChanged(_)
            | Self::DaemonStopping => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Removed<Id> {
    pub id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StatusChanged {
    pub instance: InstanceId,
    pub status: InstanceStatus,
}

/// Progress within a boot phase, such as a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub instance: InstanceId,
    pub phase: BootPhase,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionClosed {
    pub instance: InstanceId,
    pub session: SessionId,
}

/// Something worth telling the user that is not the answer to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub code: NoticeCode,
    #[serde(default)]
    pub instance: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl Notice {
    pub fn new(code: NoticeCode, instance: Option<InstanceId>) -> Self {
        Self {
            code,
            instance,
            params: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum NoticeCode {
    /// The previous daemon stopped unexpectedly; all accounts were stopped.
    DaemonRecovered,
    /// The previous daemon was replaced by an updated one while accounts ran; they stopped.
    DaemonUpdated,
    /// The daemon is shutting down; sessions are ending.
    DaemonStopping,
    /// The account is stopping; its sessions are ending.
    InstanceStopping,
    /// An account stopped after being idle.
    IdleStopped,
    /// Installing Claude Code inside an account failed; `params.detail` says why.
    SetupFailed,
    /// The git guard took configuration that would make git run a program out of a shared
    /// repository: `params.id` (for `guard.restore`), `folder`, `repo`, `path`, `keys`,
    /// `account`.
    GitConfigReverted,
    /// The git guard moved hooks out of a shared repository: `params.id`, `folder`, `repo`,
    /// `path` (the hooks folder), `hooks`, `account`.
    GitHookQuarantined,
    /// The git guard moved away a `.git` file or link that pointed elsewhere: `params.id`,
    /// `folder`, `repo`, `path`, `target`, `account`.
    GitLinkQuarantined,
    /// The git guard could not undo a change; git must not be run there until it is checked:
    /// `params.folder`, `repo`, `path`, `detail`, `account`.
    GitGuardFailed,
    /// More changes were handled than are announced one by one: `params.folder`, `count`,
    /// `account`. `guard.list` has them all.
    GitGuardThrottled,
    /// The account may no longer run, so it stopped: `params.reason` is the error code saying
    /// why (`auth_required`: nobody is signed in to Claude Manager any more;
    /// `account_copy_restricted`: the account is a copy of a company seat this user may not
    /// run). Sessions that end because of it end with this code.
    AccessEnded,
    /// The account's browser on this computer is using most of its memory limit; if it keeps
    /// growing, its largest page is stopped, or the browser is closed. Versions up to 0.1.62
    /// only, as are the next two.
    BrowserMemoryWarning,
    /// The account's browser went over its memory limit, so its largest page was stopped.
    BrowserMemoryPageStopped,
    /// The account's browser went over its memory limit, so it was closed; its data is kept.
    BrowserMemoryClosed,
    /// This Mac has almost used up the files it can have open at once (`kern.maxfiles`):
    /// `params.percent`, `open`, `limit` and `programs` (the names of the programs holding the
    /// most, one per line). Sent once per peak.
    OpenFilesLow,
    /// A crew worker's quota is nearly full: `params.name` (the account or agent), `window`
    /// (`five_hour` or `weekly`), `percent`, `resetsAt` (RFC 3339, when known), `level`
    /// (`90` or `95`) and `holds` (`true` while new tasks wait for it). Sent once per window,
    /// reset and level.
    CrewQuotaNearlyFull,
    /// A question of a crew lead's comes near its due time or passes it unanswered:
    /// `params.stage` (`soon` or `overdue`), `due` (RFC 3339), `project`, `goal`, `ask`, `title`
    /// (the goal's) and `question`. Sent once per question and stage.
    CrewAskDue,
    /// A goal's lead has nearly used up a window and no other lead card can take the goal over
    /// before the limit: `params.goal`, `title` (the goal's), `name` (the lead card's), `window`,
    /// `percent` and `resetsAt` (when known). Sent once per goal, account and reset of the window.
    CrewLeadNearlyFull,
    /// A crew task's conversation has long waited on what only the person answers (its
    /// terminal, a permission, a plan, a question): `params.minutes` (`10` or `60`), `project`,
    /// `goal`, `task`, `title` (the task's), `member`, `question` (its id), `kind` and, for a
    /// menu of Claude Code's own, `menu` (its title); `place` is `conversation` for a member
    /// that has no terminal. Sent once per question and stage.
    CrewTerminalWaits,
    /// Claude Manager ended while the account's Linux disk moved to another place
    /// (`params.path`), so the move was called off: the disk is still where it was.
    DiskMoveUnfinished,
    /// Accounts were deleted while the place of their Linux disks (`params.path`) couldn't be
    /// reached: `accounts` (their names, one per line). What is left there is deleted by itself
    /// once the place is back.
    DiskLeftover,
    /// What accounts deleted earlier (`params.accounts`, one name per line) had left in a place
    /// (`path`) is deleted too, now that it is back: `bytes` came free.
    DiskLeftoverRemoved,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn events_are_adjacently_tagged() {
        let id = InstanceId::generate();
        let event = Event::InstanceRemoved(Removed { id });
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "instance.removed", "data": {"id": id}})
        );
        assert_eq!(event.instance(), Some(id));
        assert_eq!(
            serde_json::to_value(Event::DaemonStopping).unwrap(),
            json!({"event": "daemon.stopping"})
        );
        let notice = Event::Notice(Notice::new(NoticeCode::IdleStopped, Some(id)));
        assert_eq!(
            serde_json::to_value(&notice).unwrap(),
            json!({"event": "notice", "data": {"code": "idle_stopped", "instance": id}})
        );
    }

    #[test]
    fn a_wanted_desktop_app_belongs_to_its_account() {
        let instance = InstanceId::generate();
        let event = Event::DesktopWanted(DesktopWanted {
            instance,
            app: cm_model::DesktopApp::Chrome,
            from_guest: false,
        });
        assert_eq!(event.instance(), Some(instance));
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(
            wire,
            json!({"event": "desktop.wanted", "data": {"instance": instance, "app": "chrome"}})
        );
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    }

    #[test]
    fn a_disk_moves_events_belong_to_its_account() {
        let instance = InstanceId::generate();
        let progress = Event::DiskMoveProgress(DiskMoveProgress {
            instance,
            stage: crate::DiskMoveStage::Copying,
            done: 12_992_276_070,
            total: 25_125_558_681,
        });
        assert_eq!(progress.instance(), Some(instance));
        let wire = serde_json::to_value(&progress).unwrap();
        assert_eq!(
            wire,
            json!({"event": "instance.moveDisk.progress", "data": {"instance": instance,
                "stage": "copying", "done": 12_992_276_070_u64, "total": 25_125_558_681_u64}})
        );
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), progress);
        let ended = Event::DiskMoveEnded(Box::new(DiskMoveEnded {
            instance,
            from: "/data".into(),
            to: "/Volumes/T7/Claude Manager Linux".into(),
            outcome: crate::DiskMoveOutcome::Cancelled,
        }));
        assert_eq!(ended.instance(), Some(instance));
        let wire = serde_json::to_value(&ended).unwrap();
        assert_eq!(wire["event"], "instance.moveDisk.ended");
        assert_eq!(wire["data"]["outcome"], json!({"kind": "cancelled"}));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), ended);
    }

    #[test]
    fn changed_disk_places_belong_to_no_account() {
        let event = Event::DiskLocationsChanged(Box::new(DiskLocations {
            default: crate::DiskPlaceView {
                id: None,
                path: "/data".into(),
                available_bytes: Some(1),
                accounts: Vec::new(),
                missing: None,
            },
            locations: Vec::new(),
            new_accounts: None,
        }));
        assert_eq!(event.instance(), None);
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(
            wire,
            json!({"event": "diskLocation.changed", "data": {
                "default": {"path": "/data", "availableBytes": 1, "accounts": []},
                "locations": []}})
        );
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    }

    #[test]
    fn traffic_samples_name_their_account() {
        let id = InstanceId::generate();
        let event = Event::InstanceTraffic(TrafficSample {
            instance: id,
            up: 1200,
            down: 48_000,
            sent: 5_000_000_000,
            received: 7,
        });
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "instance.traffic", "data": {
                "instance": id, "up": 1200, "down": 48_000, "sent": 5_000_000_000_u64, "received": 7
            }})
        );
        assert_eq!(event.instance(), Some(id));
    }

    #[test]
    fn chat_host_events_belong_to_the_hosts_account() {
        let instance = InstanceId::generate();
        let host = crate::ChatHost {
            id: "h1".into(),
            instance,
            provider: cm_model::Provider::Claude,
            cwd: "/Users/me/app".into(),
            record: crate::ChatRecord(json!({"v": 1})),
            revision: 0,
            app_version: "0.1.41".into(),
            state: crate::ChatHostState::Live,
            terminal: None,
            bridge: None,
            engine: cm_model::ChatEngine::App,
            chat: None,
            is_blank: false,
            recovery: None,
            phone_terminals: Vec::new(),
            terminal_fit: None,
            next: None,
        };
        let changed = Event::ChatHostChanged(Box::new(host));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chatHost.changed");
        assert_eq!(wire["data"]["record"], json!({"v": 1}));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
        let removed = Event::ChatHostRemoved(Removed { id: "h1".into() });
        assert_eq!(
            serde_json::to_value(&removed).unwrap(),
            json!({"event": "chatHost.removed", "data": {"id": "h1"}})
        );
        assert_eq!(removed.instance(), None);
    }

    #[test]
    fn remote_events_belong_to_no_account() {
        let since: jiff::Timestamp = "2026-11-21T10:00:00Z".parse().unwrap();
        let status = RemoteStatus {
            is_enabled: true,
            link: crate::RemoteLink {
                state: crate::RemoteLinkState::Idle,
                retry_at: None,
                since,
                reason: Some(crate::RemoteLinkReason::NoPhones),
            },
            phones: Vec::new(),
            pairing: Some(PairingView::Expired),
            is_keeping_awake: false,
            phone_limit: 5,
            notices: Vec::new(),
        };
        let changed = Event::RemoteChanged(Box::new(status));
        assert_eq!(changed.instance(), None);
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "remote.changed");
        assert_eq!(wire["data"]["link"]["state"], "idle");
        assert_eq!(wire["data"]["pairing"], json!({"state": "expired"}));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);

        let pairing = Event::RemotePairing(Box::new(PairingView::Waiting { expires_at: since }));
        assert_eq!(pairing.instance(), None);
        assert_eq!(
            serde_json::to_value(&pairing).unwrap(),
            json!({
                "event": "remote.pairing",
                "data": {"state": "waiting", "expiresAt": "2026-11-21T10:00:00Z"},
            })
        );
    }

    #[test]
    fn changed_preferences_are_sent_as_they_are() {
        let preferences = Preferences {
            menu_bar: false,
            ..Preferences::default()
        };
        let event = Event::PrefsChanged(Box::new(preferences.clone()));
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(
            wire,
            json!({"event": "prefs.changed", "data": serde_json::to_value(&preferences).unwrap()})
        );
        assert_eq!(wire["data"]["menuBar"], false);
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
        assert_eq!(event.instance(), None);
    }

    #[test]
    fn voice_events_belong_to_no_account() {
        let partial = Event::VoicePartial(crate::voice::VoicePartial {
            session: "s1".into(),
            text: "帮我".into(),
            is_final: false,
        });
        assert_eq!(partial.instance(), None);
        assert_eq!(
            serde_json::to_value(&partial).unwrap(),
            json!({"event": "voice.partial", "data": {"session": "s1", "text": "帮我", "isFinal": false}})
        );
        let polishing = Event::VoicePolishing(crate::voice::VoicePolishing {
            session: "s1".into(),
            text: "幫我".into(),
        });
        let wire = serde_json::to_value(&polishing).unwrap();
        assert_eq!(wire["event"], "voice.polishing");
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), polishing);
    }

    #[test]
    fn browser_memory_notices_use_snake_case_codes() {
        for (code, name) in [
            (NoticeCode::BrowserMemoryWarning, "browser_memory_warning"),
            (
                NoticeCode::BrowserMemoryPageStopped,
                "browser_memory_page_stopped",
            ),
            (NoticeCode::BrowserMemoryClosed, "browser_memory_closed"),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
        }
    }
}

#[cfg(test)]
mod chat_tests {
    use serde_json::json;

    use super::*;
    use crate::chat::{ChatListChanged, ChatListEntry, ChatRef, ConversationState};

    #[test]
    fn list_changes_belong_to_the_conversations_account() {
        let instance = InstanceId::generate();
        let entry = ChatListEntry {
            chat: ChatRef {
                instance: instance.as_uuid().into(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            provider: crate::chat::Provider::Claude,
            title: "Fix auth".into(),
            project: "app".into(),
            worktree: None,
            updated_at: "2026-11-21T08:00:00Z".parse().unwrap(),
            state: ConversationState::Replying,
            need: None,
            is_unseen: false,
            is_linux_only: false,
            parent: None,
            is_headless: false,
            previous: Vec::new(),
        };
        let changed = Event::ChatListChanged(Box::new(ChatListChanged { entry }));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chat.listChanged");
        assert_eq!(wire["data"]["entry"]["state"], json!("replying"));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
    }

    #[test]
    fn running_tasks_belong_to_the_conversations_account() {
        let instance = InstanceId::generate();
        let changed = Event::ChatTasks(Box::new(crate::ChatRunningTasks {
            chat: ChatRef {
                instance: instance.as_uuid().into(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            tasks: Vec::new(),
        }));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chat.tasks");
        assert_eq!(wire["data"]["tasks"], json!([]));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
    }
}
