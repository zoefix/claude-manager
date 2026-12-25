//! The gate's own table. A method or event open to plugins in `cm_proto::plugin_api` still
//! reaches no plugin until it is registered here with what it is about; those that need checks
//! of their own (`super::checks`) name them, or wait in [`PENDING_METHODS`] and
//! [`PENDING_EVENTS`] until they are written.

use super::checks::Check;

/// What a method is about, which decides whether a plugin of accounts may call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// The account its parameter of this name names.
    Account(&'static str),
    /// The account its parameter of this name names when given; every account without it.
    MaybeAccount(&'static str),
    /// The account the field `.1` of its parameter `.0` names: `chat.instance`.
    Inner(&'static str, &'static str),
    /// No account, and it tells nothing of any.
    Neutral,
    /// Several accounts or the whole app: plugins of accounts may not call it.
    App,
}

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventTarget {
    /// One account, which plugins of accounts hear only when it is theirs.
    Account,
    /// The whole app: plugins of accounts do not hear it.
    App,
}

use Target::{Account, App, Inner, MaybeAccount, Neutral};

/// Open methods that need no checks beyond the gate's, by public name.
const METHODS: &[(&str, Target)] = &[
    ("accounts.avatar", Account("instance")),
    ("accounts.sessions", Account("instance")),
    ("accounts.usage", Account("instance")),
    ("instructions.get", Account("instance")),
    ("hardware.presets", Neutral),
    ("claude.launchOptions", Neutral),
    ("browser.open", Account("instance")),
    ("browser.close", Account("instance")),
    ("browser.status", Account("instance")),
    ("browser.claudeExtension", Account("instance")),
    ("browser.localServices.list", Account("instance")),
    ("browser.localServices.remove", Account("instance")),
    ("browser.localServices.set", Account("instance")),
    ("conversations.inUse", App),
    ("conversations.origins", App),
    ("conversations.status", App),
    ("conversations.labels", Account("instance")),
    ("conversations.index", Account("instance")),
    ("chats.list", MaybeAccount("instance")),
    // A plugin starts conversations that only read the folders the person picked for it, and
    // reaches only those it opened; the daemon refuses it the rest (`chat::plugin_chats`).
    ("chats.start", Account("instance")),
    ("chats.command", Inner("chat", "instance")),
    ("chats.items", Inner("chat", "instance")),
    ("chats.itemText", Inner("chat", "instance")),
    ("chats.end", Inner("chat", "instance")),
    ("chats.image", App),
    ("chats.seen", App),
    ("host.usage", App),
    ("team.agentCatalog", App),
    ("crew.projects", App),
    ("crew.deleteProject", App),
    ("crew.removeMember", App),
    ("crew.moveMember", App),
    ("crew.setMemberImage", App),
    ("crew.memberImage", App),
    ("crew.handbook", App),
    ("crew.oldWorktrees", App),
    ("crew.addImage", App),
    ("crew.flow", App),
    ("crew.worktrees", App),
    ("crew.watches", App),
    ("crew.decisions", App),
    ("crew.pauseState", App),
    ("crew.giveFolder", App),
    // What a plugin does in the crew is recorded as that plugin's, and the daemon refuses it
    // what only the person decides (`crew::asker`).
    ("crew.pauseAll", App),
    ("crew.resumeAll", App),
    ("crew.holdMember", App),
    ("crew.cancelWatch", App),
    ("folders.list", App),
    // Which folders and what the accounts it adds may do: the daemon checks for plugins.
    ("folders.setAccess", App),
    ("folders.remove", App),
    ("folders.workspace", Account("instance")),
    ("guard.list", App),
    ("proxies.list", App),
    ("proxies.delete", App),
    ("proxies.test", App),
    ("proxies.parseLink", App),
    ("wallpaper.beginUpload", App),
    ("wallpaper.uploadChunk", App),
    ("wallpaper.get", App),
    ("shortcuts.uninstall", App),
    ("components.list", App),
    ("sharePages.delete", App),
    ("ports.list", App),
    ("ports.interfaces", App),
    ("ports.remove", App),
    ("ssh.list", App),
    ("ssh.disable", Account("instance")),
    ("ssh.test", Account("instance")),
    ("sshServers.list", App),
    ("sshServers.remove", App),
    ("sshServers.activity", App),
    ("sshServers.closeForward", App),
];

/// Open methods that pass the gate and then a check of their own, by public name.
const CHECKED_METHODS: &[(&str, Target, Check)] = &[
    ("accounts.list", App, Check::Accounts),
    ("accounts.get", Account("instance"), Check::Account),
    ("accounts.quota", Account("instance"), Check::AccountQuota),
    ("accounts.setAvatar", Account("instance"), Check::Account),
    ("accounts.clearAvatar", Account("instance"), Check::Account),
    ("accounts.start", Account("instance"), Check::AccountStatus),
    (
        "accounts.restart",
        Account("instance"),
        Check::AccountStatus,
    ),
    ("team.detectAgents", App, Check::DetectAgents),
    ("crew.workers", App, Check::CrewWorkers),
    ("crew.tasks", App, Check::CrewTasks),
    ("crew.taskDetail", App, Check::CrewTaskDetail),
    ("crew.inbox", App, Check::CrewInbox),
    ("crew.goals", App, Check::CrewGoals),
    ("crew.stopGoal", App, Check::CrewGoal),
    ("crew.dismissAsk", App, Check::CrewGoal),
    ("crew.digest", App, Check::CrewDigest),
    ("crew.lineups", App, Check::CrewLineups),
    ("system.status", App, Check::SystemStatus),
    ("system.doctor", App, Check::Doctor),
    ("system.diskUsage", App, Check::DiskUsage),
    ("prefs.get", App, Check::Prefs),
    ("wallpaper.set", App, Check::Prefs),
    ("wallpaper.clear", App, Check::Prefs),
    ("sharePages.list", App, Check::SharePages),
    ("accounts.create", App, Check::CreateAccount),
    ("accounts.update", Account("id"), Check::UpdateAccount),
    ("accounts.stop", Account("instance"), Check::StopAccount),
    ("accounts.stopAll", App, Check::StopAllAccounts),
    (
        "conversations.rename",
        Account("instance"),
        Check::RenameConversation,
    ),
    (
        "conversations.pin",
        Account("instance"),
        Check::PinConversation,
    ),
    (
        "conversations.arrangeProjects",
        Account("instance"),
        Check::ArrangeProjects,
    ),
    (
        "conversations.link",
        Account("instance"),
        Check::LinkConversation,
    ),
    // The task in the answer as `crew.tasks` gives it.
    ("crew.send", App, Check::CrewSent),
    ("crew.sendBack", App, Check::CrewTask),
    ("crew.stopTask", App, Check::CrewTask),
    ("crew.moveTask", App, Check::CrewTask),
    ("crew.forkTask", App, Check::CrewTask),
    ("crew.removeWorktree", App, Check::RemoveWorktree),
    ("crew.dashboard", App, Check::Dashboard),
    ("crew.closeTask", App, Check::CloseTask),
    ("crew.openGoal", App, Check::OpenGoal),
    ("crew.updateGoal", App, Check::UpdateGoal),
    ("crew.batch", App, Check::CrewBatch),
    ("prefs.update", App, Check::UpdatePrefs),
    ("sharePages.setEnabled", App, Check::EnableSharePage),
    ("sharePages.setExpiry", App, Check::SharePageExpiry),
    ("ports.add", App, Check::AddPort),
    ("ports.update", App, Check::UpdatePort),
    ("folders.add", App, Check::AddFolder),
    ("folders.setReadOnly", App, Check::FolderReadOnly),
    ("folders.check", Account("instance"), Check::FolderOfPath),
    ("sshServers.add", App, Check::AddSshServer),
    ("sshServers.setAccess", App, Check::SshServerAccess),
];

/// Open methods that stay closed to plugins until their own checks are written, with the check;
/// and those only the person decides, which stay closed whatever a plugin is granted.
pub(crate) const PENDING_METHODS: &[(&str, &str)] = &[
    (
        "crew.setHandbook",
        "only the person decides: what every goal's pilot keeps to",
    ),
    (
        "crew.answer",
        "only the person decides: a plugin's answer is not the person's consent",
    ),
    (
        "crew.taskDiff",
        "the account's binding, through the task; reading may start an account's Linux",
    ),
    (
        "crew.handIn",
        "only the person decides: what goes to the project's merge queue",
    ),
    (
        "mcp.remove",
        "servers added in the app only; the account's binding",
    ),
    (
        "crew.dismissLineup",
        "only the person decides: the project's lineup",
    ),
    (
        "chats.addImage",
        "the image waits under the app's name for the next message",
    ),
    (
        "folders.refresh",
        "accepts whatever is now at the path; only while it is the same folder",
    ),
];

/// Open events plugins hear, by public name; `super::checks::event` leaves out of each what
/// plugins may not read.
const EVENTS: &[(&str, EventTarget)] = &[
    ("accounts.changed", EventTarget::Account),
    ("accounts.removed", EventTarget::Account),
    ("accounts.progress", EventTarget::Account),
    ("accounts.traffic", EventTarget::Account),
    ("accounts.sessionOpened", EventTarget::Account),
    ("accounts.sessionClosed", EventTarget::Account),
    ("proxies.health", EventTarget::Account),
    ("browser.status", EventTarget::Account),
    ("conversations.labels", EventTarget::Account),
    ("conversations.indexChanged", EventTarget::Account),
    ("chats.listChanged", EventTarget::Account),
    ("components.changed", EventTarget::App),
    ("proxies.changed", EventTarget::App),
    ("proxies.removed", EventTarget::App),
    ("folders.changed", EventTarget::App),
    ("folders.removed", EventTarget::App),
    ("prefs.changed", EventTarget::App),
    ("browser.guest", EventTarget::App),
    ("crew.project", EventTarget::App),
    ("crew.projectRemoved", EventTarget::App),
    ("crew.handbook", EventTarget::App),
    ("crew.goal", EventTarget::App),
    ("crew.lineup", EventTarget::App),
    ("crew.pauseState", EventTarget::App),
    ("crew.watch", EventTarget::App),
    ("sshServers.changed", EventTarget::App),
    ("delivery.changed", EventTarget::App),
    ("sharePages.changed", EventTarget::App),
    ("accounts.status", EventTarget::Account),
    ("crew.workers", EventTarget::App),
    ("crew.task", EventTarget::App),
    ("crew.inbox", EventTarget::App),
];

/// Open events no plugin hears until their own checks are written, with the check.
pub(crate) const PENDING_EVENTS: &[(&str, &str)] = &[];

/// Names under which nothing is ever open to plugins.
pub(crate) const NEVER_PREFIXES: &[&str] = &[
    "auth.",
    "profile.",
    "update.",
    "backup.",
    "account.archive.",
    "feedback.",
    "remote.",
    "plugin.",
    "store.",
    "voice.",
];

/// What `api` is about and the check of its own it needs, when plugins may call it.
pub(crate) fn method(api: &str) -> Option<(Target, Option<Check>)> {
    let plain = METHODS
        .iter()
        .find(|(name, _)| *name == api)
        .map(|(_, target)| (*target, None));
    plain.or_else(|| {
        CHECKED_METHODS
            .iter()
            .find(|(name, ..)| *name == api)
            .map(|(_, target, check)| (*target, Some(*check)))
    })
}

pub(crate) fn event(api: &str) -> Option<EventTarget> {
    EVENTS
        .iter()
        .find(|(name, _)| *name == api)
        .map(|(_, target)| *target)
}

#[cfg(test)]
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, Target)> {
    let checked = CHECKED_METHODS
        .iter()
        .map(|(name, target, _)| (*name, *target));
    METHODS.iter().copied().chain(checked)
}

#[cfg(test)]
pub(crate) fn checked() -> impl Iterator<Item = (&'static str, Check)> {
    CHECKED_METHODS
        .iter()
        .map(|(name, _, check)| (*name, *check))
}

#[cfg(test)]
pub(crate) fn events() -> impl Iterator<Item = (&'static str, EventTarget)> {
    EVENTS.iter().copied()
}
