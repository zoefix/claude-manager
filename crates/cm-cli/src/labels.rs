//! Words for states and phases in the user's language.

use cm_proto::catalog::describe;
use cm_proto::{
    BootPhase, CodexSetup, CodexSignIn, CodexStatus, ComponentId, ComponentState, FolderState,
    InstanceState, Notice, NoticeCode, RestoredFolderState, SshAccess, SshAccessState,
};

use crate::i18n::Texts;

pub(crate) fn state(texts: Texts, state: &InstanceState) -> String {
    match state {
        InstanceState::Stopped => texts.get("state.stopped").to_owned(),
        InstanceState::Starting { phase } => {
            texts.format("state.starting", &[("phase", &phase_label(texts, *phase))])
        }
        InstanceState::Running => texts.get("state.running").to_owned(),
        InstanceState::Stopping => texts.get("state.stopping").to_owned(),
        InstanceState::Failed { .. } => texts.get("state.failed").to_owned(),
        InstanceState::Moving { .. } => texts.get("state.moving").to_owned(),
        InstanceState::Deleting => texts.get("state.deleting").to_owned(),
    }
}

pub(crate) fn phase_label(texts: Texts, phase: BootPhase) -> &'static str {
    let key = match phase {
        BootPhase::WaitingForDownload => "phase.waiting_for_download",
        BootPhase::CheckingProxy => "phase.checking_proxy",
        BootPhase::PreparingDisk => "phase.preparing_disk",
        BootPhase::FirstTimeSetup => "phase.first_time_setup",
        BootPhase::StartingLinux => "phase.starting_linux",
        BootPhase::TidyingFirmware => "phase.tidying_firmware",
        BootPhase::WaitingForLinux => "phase.waiting_for_linux",
        BootPhase::ConnectingFolders => "phase.connecting_folders",
        BootPhase::Ready => "phase.ready",
    };
    texts.get(key)
}

/// Who is signed in to an account's Codex, or why nobody is.
pub(crate) fn codex(texts: Texts, codex: &CodexStatus) -> String {
    let key = match (&codex.sign_in, &codex.setup) {
        (
            CodexSignIn::SignedIn {
                email: Some(email), ..
            },
            _,
        ) => return email.clone(),
        (CodexSignIn::SignedIn { is_key: true, .. }, _) => "codex.key",
        (CodexSignIn::SignedIn { .. }, _) => "codex.signed_in",
        (CodexSignIn::SignedOut, _) => "codex.signed_out",
        (CodexSignIn::Ended { .. } | CodexSignIn::LeftBehind, _) => "codex.ended",
        (_, CodexSetup::Waiting) => "codex.waiting",
        (_, CodexSetup::Installing { .. }) => "codex.installing",
        (_, CodexSetup::Failed { .. }) => "codex.failed",
        (_, CodexSetup::Ready | CodexSetup::Unknown) => "codex.unsure",
    };
    texts.get(key).to_owned()
}

pub(crate) fn folder_state(texts: Texts, state: FolderState) -> &'static str {
    texts.get(match state {
        FolderState::Ok => "folder.state.ok",
        FolderState::Missing => "folder.state.missing",
        FolderState::Changed => "folder.state.changed",
        FolderState::Inaccessible => "folder.state.inaccessible",
    })
}

pub(crate) fn restored_folder_state(texts: Texts, state: RestoredFolderState) -> &'static str {
    texts.get(match state {
        RestoredFolderState::Ok => "folder.state.ok",
        RestoredFolderState::Missing => "folder.state.missing",
        RestoredFolderState::Changed => "folder.state.changed",
        RestoredFolderState::Inaccessible => "folder.state.inaccessible",
        RestoredFolderState::Forbidden => "folder.state.forbidden",
    })
}

/// Whether `ssh` can reach the account, with the reason when it cannot.
pub(crate) fn ssh_state(texts: Texts, access: &SshAccess) -> String {
    let key = match access.state {
        SshAccessState::Disabled => "ssh.state.disabled",
        SshAccessState::Stopped => "ssh.state.stopped",
        SshAccessState::Ready => "ssh.state.ready",
        SshAccessState::Error => match &access.problem {
            Some(problem) => {
                let title = describe(problem, texts.language()).title;
                return texts.format("ssh.state.error_because", &[("problem", &title)]);
            }
            None => "ssh.state.error",
        },
    };
    texts.get(key).to_owned()
}

pub(crate) fn notice(texts: Texts, notice: &Notice) -> &'static str {
    // A crew worker's quota holds new tasks only from a point of its own.
    let is_held = notice
        .params
        .get("holds")
        .is_some_and(|holds| holds == "true");
    // A crew member that is Codex has no terminal to wait in.
    let is_in_conversation = notice
        .params
        .get("place")
        .is_some_and(|place| place == "conversation");
    texts.get(match notice.code {
        NoticeCode::DaemonRecovered => "notice.daemon_recovered",
        NoticeCode::DaemonUpdated => "notice.daemon_updated",
        NoticeCode::DaemonStopping => "notice.daemon_stopping",
        NoticeCode::InstanceStopping => "notice.instance_stopping",
        NoticeCode::IdleStopped => "notice.idle_stopped",
        NoticeCode::SetupFailed => "notice.setup_failed",
        NoticeCode::GitConfigReverted => "notice.git_config_reverted",
        NoticeCode::GitHookQuarantined => "notice.git_hook_quarantined",
        NoticeCode::GitLinkQuarantined => "notice.git_link_quarantined",
        NoticeCode::GitGuardFailed => "notice.git_guard_failed",
        NoticeCode::GitGuardThrottled => "notice.git_guard_throttled",
        NoticeCode::AccessEnded => "notice.access_ended",
        NoticeCode::BrowserMemoryWarning => "notice.browser_memory_warning",
        NoticeCode::BrowserMemoryPageStopped => "notice.browser_memory_page_stopped",
        NoticeCode::BrowserMemoryClosed => "notice.browser_memory_closed",
        NoticeCode::OpenFilesLow => "notice.open_files_low",
        NoticeCode::CrewQuotaNearlyFull if is_held => "notice.crew_quota_nearly_full",
        NoticeCode::CrewQuotaNearlyFull => "notice.crew_quota_high",
        NoticeCode::CrewAskDue => "notice.crew_ask_due",
        NoticeCode::CrewLeadNearlyFull => "notice.crew_lead_nearly_full",
        NoticeCode::CrewTerminalWaits if is_in_conversation => "notice.crew_conversation_waits",
        NoticeCode::CrewTerminalWaits => "notice.crew_terminal_waits",
        NoticeCode::DiskMoveUnfinished => "notice.disk_move_unfinished",
        NoticeCode::DiskLeftover => "notice.disk_leftover",
        NoticeCode::DiskLeftoverRemoved => "notice.disk_leftover_removed",
    })
}

pub(crate) fn component(texts: Texts, id: ComponentId) -> &'static str {
    texts.get(match id {
        ComponentId::Linux => "component.linux",
    })
}

pub(crate) fn component_state(texts: Texts, state: &ComponentState) -> String {
    match state {
        ComponentState::NotInstalled => texts.get("component.state.not_installed").to_owned(),
        ComponentState::Resolving => texts.get("component.state.resolving").to_owned(),
        ComponentState::Downloading {
            percent: Some(percent),
            received_mib,
            ..
        } => texts.format(
            "component.state.downloading",
            &[("percent", percent), ("received", received_mib)],
        ),
        ComponentState::Downloading { received_mib, .. } => texts.format(
            "component.state.downloading_size",
            &[("received", received_mib)],
        ),
        ComponentState::Extracting {
            percent: Some(percent),
        } => texts.format("component.state.extracting", &[("percent", percent)]),
        ComponentState::Extracting { percent: None } => {
            texts.format("component.state.extracting", &[("percent", &0)])
        }
        ComponentState::Installed => texts.get("component.state.installed").to_owned(),
        ComponentState::Failed { .. } => texts.get("component.state.failed").to_owned(),
    }
}
