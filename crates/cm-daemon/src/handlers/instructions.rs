//! `instructions.*`, `codex.instructions` and `codex.saveInstructions`: an account's
//! `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md` inside its Linux. None of them starts Linux;
//! while it is not running they answer `instance_not_running`.

use cm_model::{Instance, Provider};
use cm_proto::{
    ApiError, ClaudeInstructions, ClientKind, ErrorCode, InstanceState, InstanceTarget,
    SetClaudeInstructions, provider,
};

use super::codex::with_codex;
use crate::daemon::Daemon;
use crate::resolve;
use crate::runtime::Account;

pub(crate) async fn get(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ClaudeInstructions, ApiError> {
    let account = with_claude(daemon, &params.instance).await?;
    account.instructions(Provider::Claude).await
}

pub(crate) async fn set(
    daemon: &Daemon,
    params: SetClaudeInstructions,
) -> Result<ClaudeInstructions, ApiError> {
    let account = with_claude(daemon, &params.instance).await?;
    account
        .save_instructions(Provider::Claude, params.content, params.revision)
        .await
}

pub(crate) async fn codex(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<ClaudeInstructions, ApiError> {
    with_codex(daemon, client, &params.instance).await?;
    let account = running_account(daemon, &params.instance).await?;
    account.instructions(Provider::Codex).await
}

pub(crate) async fn save_codex(
    daemon: &Daemon,
    client: ClientKind,
    params: SetClaudeInstructions,
) -> Result<ClaudeInstructions, ApiError> {
    with_codex(daemon, client, &params.instance).await?;
    let account = running_account(daemon, &params.instance).await?;
    account
        .save_instructions(Provider::Codex, params.content, params.revision)
        .await
}

/// As [`running_account`], of an account that has Claude.
async fn with_claude(daemon: &Daemon, reference: &str) -> Result<Account, ApiError> {
    let instance = resolve::instance(daemon, reference).await?;
    provider::require(&instance, Provider::Claude)?;
    running_account(daemon, reference).await
}

/// The account `reference` names, whose Linux is running: `instance_not_running` otherwise.
pub(crate) async fn running_account(daemon: &Daemon, reference: &str) -> Result<Account, ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    match handle.account() {
        Some(account) if is_running => Ok(account.clone()),
        _ => Err(not_running(&instance)),
    }
}

fn not_running(instance: &Instance) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", instance.command())
}
