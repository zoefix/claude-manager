//! A member that is an account: its run is a conversation of the chat engine in a host of its
//! own (`chat::team_chats`), in the task's worktree, as a goal's 駕駛員 is. The app watches it and
//! the person may type into it at any time; Claude Manager's messages go in for the program's
//! next step. The conversation is the account's own Claude Code, or its Codex (`codex`), with its
//! own sign-in, MCP servers and settings.

mod code_mode;
pub(in crate::crew) mod codex;
mod hosted;
mod launch;
mod run;
mod sent;
#[cfg(test)]
#[cfg(all(feature = "fake", unix))]
mod tests;
mod turns;

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::{ClaudeEngine, CrewProblem, InstanceState};
use futures::future::BoxFuture;
use jiff::Timestamp;
use tokio::sync::mpsc;

pub(in crate::crew::engine) use self::code_mode::CodeModes;
pub(in crate::crew::engine) use self::codex::fitness as codex_fitness;
pub(in crate::crew) use self::launch::{READY, ready_wait};
use self::run::Run;
pub(in crate::crew) use self::turns::Failure;
use super::{End, Input, Output, RunSpec};
use crate::chat::session_owner::{self, Crossing, Taker};
use crate::chat::{ChatService, record_size};
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;

const TURN_WAIT: Duration = Duration::from_mins(2);

/// What the engine needs of the accounts around it.
pub(in crate::crew::engine) trait Accounts: Send + Sync {
    /// `None` while the daemon is not up, or stops.
    fn chat(&self) -> Option<Arc<ChatService>>;
    /// Their Codex; the same.
    fn codex(&self) -> Option<Arc<dyn CodexAccounts>> {
        None
    }
    fn is_there(&self, account: InstanceId) -> bool;
    /// Claude Code in it names an account whose sign-in has ended.
    fn is_sign_in_ended(&self, account: InstanceId) -> bool;
    /// What keeps `engine` from working there, when that is known.
    fn trouble(&self, account: InstanceId, engine: Option<ClaudeEngine>) -> Option<CrewProblem> {
        let _ = engine;
        self.is_sign_in_ended(account)
            .then_some(CrewProblem::SignedOut)
    }
    /// The account, or the daemon, is stopping or stopped.
    fn is_stopping(&self, account: InstanceId) -> bool;
    /// `session` is the crew's from now on, opened for `task`, whatever comes of it: known after
    /// a restart too.
    fn keep_session(&self, task: &str, session: &str) -> BoxFuture<'static, Result<(), String>> {
        let _ = (task, session);
        Box::pin(std::future::ready(Ok(())))
    }
    /// Starts its Linux if needed and waits until programs can run in it.
    fn prepare(&self, account: InstanceId) -> BoxFuture<'static, Result<(), String>>;
    /// How large the record of `session` is there, when that can be read now.
    fn record_bytes(&self, account: InstanceId, session: &str) -> BoxFuture<'static, Option<u64>> {
        let _ = (account, session);
        Box::pin(std::future::ready(None))
    }
    /// How its Claude Code with `engine` comes to `session`, which it ran: not when its record
    /// names another Claude sign-in than the one it runs as now (`chat::session_owner`).
    fn crossing(
        &self,
        account: InstanceId,
        session: &str,
        engine: Option<ClaudeEngine>,
    ) -> BoxFuture<'static, Crossing> {
        let _ = (account, session, engine);
        Box::pin(std::future::ready(Crossing::Resume))
    }
    /// How long Claude Code may take to get ready there once its terminal opened.
    fn ready_wait(&self, account: InstanceId) -> BoxFuture<'static, Duration> {
        let _ = account;
        Box::pin(std::future::ready(READY))
    }
    /// How long Claude Code may take to begin a turn with what it was given.
    fn turn_wait(&self) -> Duration {
        TURN_WAIT
    }
    /// Its own conversations start in Code Mode.
    fn has_code_mode(&self, account: InstanceId) -> BoxFuture<'static, bool>;
    fn code_modes(&self) -> &CodeModes;
    /// Until when its usage readings say it is at a limit.
    fn limited_until(&self, account: InstanceId, now: Timestamp) -> Option<Timestamp>;
}

/// The daemon's accounts.
pub(in crate::crew::engine) struct DaemonAccounts {
    pub(in crate::crew::engine) daemon: Weak<Daemon>,
    pub(in crate::crew::engine) code_modes: CodeModes,
}

impl Accounts for DaemonAccounts {
    fn chat(&self) -> Option<Arc<ChatService>> {
        let daemon = self.daemon.upgrade()?;
        (!daemon.shutdown.is_cancelled()).then(|| Arc::clone(&daemon.chat))
    }

    fn codex(&self) -> Option<Arc<dyn CodexAccounts>> {
        let daemon = self.daemon.upgrade()?;
        if daemon.shutdown.is_cancelled() {
            return None;
        }
        Some(Arc::clone(&daemon.codex) as _)
    }

    fn is_there(&self, account: InstanceId) -> bool {
        self.daemon
            .upgrade()
            .is_some_and(|daemon| daemon.instances.get(account).is_some())
    }

    fn is_sign_in_ended(&self, account: InstanceId) -> bool {
        self.daemon
            .upgrade()
            .and_then(|daemon| daemon.instances.get(account))
            .is_some_and(|handle| handle.with_status(|status| status.sign_in_ended))
    }

    fn trouble(&self, account: InstanceId, engine: Option<ClaudeEngine>) -> Option<CrewProblem> {
        self.daemon
            .upgrade()?
            .instances
            .get(account)?
            .engine_standing(engine)
            .problem
    }

    fn is_stopping(&self, account: InstanceId) -> bool {
        let Some(daemon) = self.daemon.upgrade() else {
            return true;
        };
        daemon.shutdown.is_cancelled()
            || daemon.instances.get(account).is_none_or(|handle| {
                handle.with_status(|status| {
                    matches!(
                        status.state,
                        InstanceState::Stopping
                            | InstanceState::Stopped
                            | InstanceState::Moving { .. }
                            | InstanceState::Deleting
                    )
                })
            })
    }

    fn keep_session(&self, task: &str, session: &str) -> BoxFuture<'static, Result<(), String>> {
        let daemon = self.daemon.upgrade();
        let (task, session) = (task.to_owned(), session.to_owned());
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            daemon
                .store
                .call(move |store| store.keep_crew_session(&session, &task))
                .await
                .map_err(|error| {
                    tracing::warn!(code = %error.code, "could not keep which conversation is a member's");
                    "Claude Manager could not keep its conversation's id".to_owned()
                })
        })
    }

    fn prepare(&self, account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        let daemon = self.daemon.upgrade();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            crate::team::linux::prepare(&daemon, account).await
        })
    }

    fn record_bytes(&self, account: InstanceId, session: &str) -> BoxFuture<'static, Option<u64>> {
        let daemon = self.daemon.upgrade();
        let session = session.to_owned();
        Box::pin(async move { record_size::size(daemon?.as_ref(), account, &session).await })
    }

    fn crossing(
        &self,
        account: InstanceId,
        session: &str,
        engine: Option<ClaudeEngine>,
    ) -> BoxFuture<'static, Crossing> {
        let daemon = self.daemon.upgrade();
        let session = session.to_owned();
        Box::pin(async move {
            let Some(daemon) = daemon else {
                return Crossing::Resume;
            };
            let taker = Taker {
                account,
                choice: engine,
                last: None,
            };
            session_owner::crossing(&daemon, &session, taker, Some(account)).await
        })
    }

    fn ready_wait(&self, account: InstanceId) -> BoxFuture<'static, Duration> {
        let daemon = self.daemon.upgrade();
        Box::pin(async move {
            match daemon {
                Some(daemon) => daemon.crew.ready_within(account).await,
                None => READY,
            }
        })
    }

    fn has_code_mode(&self, account: InstanceId) -> BoxFuture<'static, bool> {
        let daemon = self.daemon.upgrade();
        Box::pin(async move {
            match daemon {
                Some(daemon) => crate::crew::lead::code_mode::has_option(&daemon, account).await,
                None => false,
            }
        })
    }

    fn code_modes(&self) -> &CodeModes {
        &self.code_modes
    }

    fn limited_until(&self, account: InstanceId, now: Timestamp) -> Option<Timestamp> {
        let daemon = self.daemon.upgrade()?;
        daemon
            .team
            .usage_of(account, now)
            .into_iter()
            .filter(|window| window.is_limited)
            .map(|window| window.limited_until)
            .max()
    }
}

/// Why the account's `provider` cannot work, for 駕駛員 to read.
pub(super) fn words(provider: Provider, problem: CrewProblem) -> &'static str {
    match (provider, problem) {
        (Provider::Claude, CrewProblem::NeedsAuthorization) => {
            "Claude Code in this account needs the user to authorize it once for the account \
             Claude Desktop is signed in with"
        }
        (Provider::Claude, CrewProblem::OrgSettings) => super::ORG_SETTINGS_DETAIL,
        (Provider::Claude, _) => "Claude Code in this account is signed out",
        (Provider::Codex, CrewProblem::ProgramMissing) => "Codex is not installed in this account",
        (Provider::Codex, CrewProblem::CannotStart) => {
            "Codex in this account does not take the settings in ~/.codex/config.toml"
        }
        (Provider::Codex, _) => "Codex in this account is signed out",
    }
}

/// What the program of an account's `provider` is called.
pub(in crate::crew) fn program(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "Claude Code",
        Provider::Codex => "Codex",
    }
}

/// Runs `spec` as a conversation of `account` until asked to stop or something ends it.
pub(super) async fn run(
    accounts: &dyn Accounts,
    account: InstanceId,
    spec: RunSpec,
    mut input: mpsc::Receiver<Input>,
    output: mpsc::Sender<Output>,
) -> End {
    let launched = launch::launch(accounts, account, &spec, &mut input, &output).await;
    let launched = match launched {
        Ok(launched) => launched,
        Err(end) => return end,
    };
    let code_mode = launched.code_mode;
    let mut run = Run::new(accounts, account, &spec, output, launched);
    let end = run.follow(&mut input).await;
    if run.is_kept_by_code_mode() {
        tracing::info!(task = spec.task, instance = %account, is_on = code_mode.is_on, "Code Mode kept a member's conversation from starting");
        accounts
            .code_modes()
            .refused(&spec.task, account, code_mode);
    }
    run.finish().await;
    end
}
