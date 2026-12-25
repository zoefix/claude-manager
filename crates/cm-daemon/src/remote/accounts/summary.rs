//! One account as the overview shows it, from what the daemon knows of it: its view and status,
//! its usage windows, what runs in it, its proxy's name and whether it may start. Only what a
//! phone may know leaves here: the sign-in masked, no proxy address or exit IP, no path, and an
//! error's code with a sentence of the computer's catalog that names nothing of the computer.

use std::collections::BTreeMap;

use cm_chat_proto::EngineStanding;
use cm_model::Language;
use cm_proto::{
    BootPhase, ClaudeEngine, ClaudeEngineStanding, CodexQuota, ErrorCode, InstanceState,
    InstanceView, ProxyHealth, SetupState,
};
use cm_remote::api::{
    AccountFault, AccountIdentity, AccountProxy, AccountQuota, AccountRun, AccountSeat,
    AccountSignIn, AccountState, AccountSummary, AccountWork, ComputerTask, ProxyState,
    SeatRenewal, StartStep, mask_email,
};
use jiff::Timestamp;

use super::codex::codex_of;
use super::quota::quota_of;
use crate::chat_host::HostWork;
use crate::team::UsageWindow;

/// Everything one summary is made of.
pub(super) struct Facts<'a> {
    pub(super) view: &'a InstanceView,
    /// The proxy's name, when it has one the person gave and its company does not manage it.
    pub(super) proxy_name: Option<String>,
    /// What its Claude used.
    pub(super) windows: &'a [UsageWindow],
    /// What its Codex used, as last read.
    pub(super) codex_quota: Option<CodexQuota>,
    pub(super) work: HostWork,
    /// Why it may not start, as the member's pass says.
    pub(super) start_blocked: Option<cm_proto::ApiError>,
    /// Its Claude Code asked to sign in and waits for it (a pending `login.requested`).
    pub(super) is_asking_to_sign_in: bool,
    /// For the sentences that go with errors.
    pub(super) language: Language,
    pub(super) now: Timestamp,
}

pub(super) fn summary_of(facts: &Facts<'_>) -> AccountSummary {
    let view = facts.view;
    let status = &view.status;
    // What was read of a Claude that it had says nothing any more.
    let has_claude = view.instance.has_claude;
    AccountSummary {
        id: cm_chat_proto::InstanceId::from(view.instance.id.as_uuid()),
        name: cm_remote::fit_text(view.instance.name.as_str(), cm_remote::MAX_NAME_LEN),
        color_index: cm_model::Color::ALL
            .iter()
            .position(|color| *color == view.instance.color)
            .and_then(|index| u8::try_from(index).ok())
            .unwrap_or(0),
        run: run_of(
            view,
            facts.is_asking_to_sign_in,
            &names_of(facts),
            facts.language,
        ),
        quota: if has_claude {
            quota_of(facts.windows)
        } else {
            AccountQuota::default()
        },
        work: Some(AccountWork {
            conversations: facts.work.conversations,
            working: facts.work.working,
            waiting: facts.work.waiting,
            sessions: status.sessions,
        }),
        identity: status
            .signed_in_as
            .as_deref()
            .filter(|_| has_claude)
            .map(|email| AccountIdentity {
                masked: mask_email(email),
            }),
        seat: seat_of(view),
        proxy: proxy_of(view, facts.proxy_name.clone()),
        start_blocked: start_blocked(facts),
        avatar: view.instance.avatar.clone(),
        chat_start_blocked: None,
        has_claude,
        codex: status
            .codex
            .as_ref()
            .map(|codex| codex_of(codex, facts.codex_quota.as_ref(), facts.now)),
    }
}

/// Why it may not start: the member's pass, or its Linux disk, which moves or is not connected.
/// Phones have no error of their own for the latter, so this sentence is what tells people.
fn start_blocked(facts: &Facts<'_>) -> Option<AccountFault> {
    let status = &facts.view.status;
    let by_disk = match &status.state {
        InstanceState::Moving { .. } => Some(ErrorCode::DiskMoveInProgress),
        _ => status.disk_missing.as_ref().map(|_| ErrorCode::DiskMissing),
    };
    let by_disk = by_disk.map(|code| cm_proto::ApiError::new(code, ""));
    let error = facts.start_blocked.as_ref().or(by_disk.as_ref())?;
    Some(fault_of(error, &names_of(facts), facts.language))
}

/// An account's two sign-ins, each as it stands; none of one whose Claude Desktop is signed in
/// as Claude Code is, or to nothing.
pub(super) fn sign_ins_of(view: &InstanceView) -> Vec<AccountSignIn> {
    let Some(engines) = view.status.engines.as_deref() else {
        return Vec::new();
    };
    if engines.is_one_sign_in || engines.desktop.state == ClaudeEngineStanding::SignedOut {
        return Vec::new();
    }
    let in_use = engines.resolve(None, view.instance.engine);
    ClaudeEngine::ALL
        .into_iter()
        .map(|engine| {
            let found = engines.of(engine);
            AccountSignIn {
                engine: engine.into(),
                state: standing_of(found.state),
                identity: found.email.as_deref().map(|email| AccountIdentity {
                    masked: mask_email(email),
                }),
                is_in_use: engine == in_use,
            }
        })
        .collect()
}

pub(crate) fn standing_of(standing: ClaudeEngineStanding) -> EngineStanding {
    match standing {
        ClaudeEngineStanding::Ready => EngineStanding::Ready,
        ClaudeEngineStanding::NeedsAuthorization => EngineStanding::NeedsAuthorization,
        ClaudeEngineStanding::Ended => EngineStanding::Ended,
        ClaudeEngineStanding::SignedOut => EngineStanding::SignedOut,
    }
}

/// What a sentence may name: the account and its proxy, as the phone knows them anyway.
fn names_of(facts: &Facts<'_>) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    names.insert(
        "account".to_owned(),
        facts.view.instance.name.as_str().to_owned(),
    );
    if let Some(proxy) = facts
        .proxy_name
        .as_ref()
        .filter(|_| !facts.view.proxy_hidden)
    {
        names.insert("proxy".to_owned(), proxy.clone());
    }
    names
}

fn run_of(
    view: &InstanceView,
    is_asking_to_sign_in: bool,
    names: &BTreeMap<String, String>,
    language: Language,
) -> AccountRun {
    let status = &view.status;
    let has_claude = view.instance.has_claude;
    let is_setting_up = matches!(
        status.setup,
        Some(SetupState::Pending | SetupState::Running { .. })
    );
    let state = match &status.state {
        // What phones say themselves while Claude Code is set up, and as far along.
        InstanceState::Running if is_setting_up && !has_claude => {
            AccountState::Starting { percent: Some(90) }
        }
        InstanceState::Running => AccountState::Running,
        InstanceState::Stopping | InstanceState::Deleting => AccountState::Stopping,
        // Starting it says that it moves.
        InstanceState::Stopped | InstanceState::Moving { .. } => AccountState::Stopped,
        InstanceState::Starting { .. } => AccountState::Starting { percent: None },
        InstanceState::Failed { error } => AccountState::Failed {
            code: error.code.as_str().to_owned(),
        },
    };
    let step = match &status.state {
        InstanceState::Starting { phase } => Some(step_of(*phase)),
        InstanceState::Running if is_setting_up && has_claude => Some(StartStep::SettingUpClaude),
        InstanceState::Running if is_setting_up => Some(StartStep::FirstTimeSetup),
        _ => None,
    };
    let error = match &status.state {
        InstanceState::Failed { error } => Some(error),
        _ => status.last_error.as_ref(),
    };
    // No address read is no sign-in asked for: one signed in with an API key has none.
    let needs_computer = match (&status.state, &status.setup) {
        (InstanceState::Running, Some(SetupState::Failed { .. })) if has_claude => {
            Some(ComputerTask::Setup)
        }
        // Phones explain `Setup` as Claude Code's, and this as whatever waits at the computer.
        (InstanceState::Running, Some(SetupState::Failed { .. })) => Some(ComputerTask::Unknown),
        (InstanceState::Running, _) if has_claude && !is_setting_up && is_asking_to_sign_in => {
            Some(ComputerTask::SignIn)
        }
        _ => None,
    };
    AccountRun {
        state,
        since: status.since,
        step,
        error: error.map(|error| fault_of(error, names, language)),
        needs_computer,
    }
}

fn step_of(phase: BootPhase) -> StartStep {
    match phase {
        BootPhase::WaitingForDownload => StartStep::WaitingForDownload,
        BootPhase::CheckingProxy => StartStep::CheckingProxy,
        BootPhase::PreparingDisk => StartStep::PreparingDisk,
        BootPhase::FirstTimeSetup => StartStep::FirstTimeSetup,
        BootPhase::StartingLinux => StartStep::StartingLinux,
        BootPhase::TidyingFirmware => StartStep::TidyingFirmware,
        BootPhase::WaitingForLinux => StartStep::WaitingForLinux,
        BootPhase::ConnectingFolders | BootPhase::Ready => StartStep::ConnectingFolders,
    }
}

/// A seat its company or team manages: reported to its provider, its proxy managed, or due for
/// renewal. The renewal's address stays here.
fn seat_of(view: &InstanceView) -> Option<AccountSeat> {
    let status = &view.status;
    let renewal = status.renewal.as_ref().map(|renewal| SeatRenewal {
        expires_at: renewal.expires_at,
        is_expired: renewal.expired,
        days_left: renewal.days_left,
    });
    (status.monitored || view.managed || renewal.is_some()).then_some(AccountSeat { renewal })
}

fn proxy_of(view: &InstanceView, name: Option<String>) -> Option<AccountProxy> {
    if view.instance.proxy_id.is_none() && !view.proxy_hidden {
        return None;
    }
    let health = match view.status.proxy_health {
        Some(ProxyHealth::Healthy) => ProxyState::Healthy,
        Some(ProxyHealth::Degraded) => ProxyState::Degraded,
        Some(ProxyHealth::Down) => ProxyState::Down,
        Some(ProxyHealth::AuthFailed) => ProxyState::AuthFailed,
        Some(ProxyHealth::Unknown) | None => ProxyState::Unknown,
    };
    Some(AccountProxy {
        name: name
            .filter(|_| !view.proxy_hidden)
            .map(|name| cm_remote::fit_text(&name, cm_remote::MAX_NAME_LEN))
            .filter(|name| !name.is_empty()),
        is_managed: view.proxy_hidden,
        health,
    })
}

/// The error's code, and the catalog's title for it in `language` when that title needs nothing
/// of the error's own details beyond `names`: its parameters may name a path, a host or an
/// address, so none of them is used.
pub(super) fn fault_of(
    error: &cm_proto::ApiError,
    names: &BTreeMap<String, String>,
    language: Language,
) -> AccountFault {
    let mut bare = cm_proto::ApiError::new(error.code, "");
    bare.params = names.clone();
    let title = cm_proto::catalog::describe(&bare, language).title;
    let message = (!title.is_empty() && !title.contains('{'))
        .then(|| cm_remote::fit_text(&title, MAX_FAULT_MESSAGE_LEN))
        .filter(|message| !message.is_empty());
    AccountFault {
        code: error.code.as_str().to_owned(),
        message,
    }
}

const MAX_FAULT_MESSAGE_LEN: usize = 256;

/// The language of a phone's notification preferences, for the computer's own sentences.
pub(super) fn language_of(tag: &str) -> Language {
    let tag = tag.to_ascii_lowercase();
    let mut parts = tag.split(['-', '_']);
    match parts.next() {
        Some("zh") => {
            let is_traditional = parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo"));
            if is_traditional {
                Language::ZhTw
            } else {
                Language::ZhCn
            }
        }
        Some("ja") => Language::Ja,
        _ => Language::En,
    }
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
