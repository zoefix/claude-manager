//! Each running account's MCP hub (`docs/mcp.md`): started when Linux is ready, started again
//! after a pause if it ends while Linux runs, and every connection it carried ended when Linux
//! stops. The hub and its connections never count as activity.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_instance::{
    InstanceState, MCP_ACCOUNT, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION, SessionCommand,
};
use cm_model::SessionId;
use cm_proto::ApiError;
use futures::future::BoxFuture;
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::RealAccount;
use crate::errors::Chain;
use crate::mcp::session::{NoTools, tools_late};
use crate::mcp::{self, Ended, GuestPipe, GuestProcess, Launcher, SessionTools, codex};

const FIRST_PAUSE: Duration = Duration::from_secs(2);
const MAX_PAUSE: Duration = Duration::from_secs(300);
/// A hub that ran this long counts as healthy: the next restart comes quickly again.
const HEALTHY_RUN: Duration = Duration::from_secs(120);

/// Starts bridge programs in the account's Linux, as long as the account exists.
struct AccountLauncher(Weak<RealAccount>);

impl Launcher for AccountLauncher {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        let account = self.0.clone();
        Box::pin(async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let label = match argv.first().map(String::as_str) {
                Some(MCP_REGISTRATION | MCP_FILES) => "registration",
                Some(MCP_ACCOUNT) => "scan",
                _ if argv.get(1).map(String::as_str) == Some("attach") => "attach",
                _ => "write-config",
            };
            let handle = account
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| Chain(&error).to_string())?;
            Ok(mcp::from_session(handle, label))
        })
    }

    fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        let account = self.0.clone();
        Box::pin(async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let handle = account
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| Chain(&error).to_string())?;
            Ok(mcp::process_from_session(handle))
        })
    }
}

/// Follows the account's Linux until the account goes away.
pub(super) fn spawn(account: &Arc<RealAccount>) {
    let states = account.runtime.state();
    tokio::spawn(follow(
        Arc::downgrade(account),
        states,
        account.closing.clone(),
    ));
}

async fn follow(
    account: Weak<RealAccount>,
    mut states: watch::Receiver<InstanceState>,
    closing: CancellationToken,
) {
    loop {
        if !wait_until(&mut states, &closing, true).await {
            return;
        }
        let connections = closing.child_token();
        let is_open = tokio::select! {
            () = run_hubs(account.clone(), connections.clone()) => false,
            () = keep_codex(account.clone()) => false,
            is_open = wait_until(&mut states, &closing, false) => is_open,
        };
        connections.cancel();
        if !is_open {
            return;
        }
    }
}

/// Waits until Linux is ready, or no longer is; `false` once the account is closing.
async fn wait_until(
    states: &mut watch::Receiver<InstanceState>,
    closing: &CancellationToken,
    is_ready: bool,
) -> bool {
    tokio::select! {
        () = closing.cancelled() => false,
        result = states.wait_for(|state| state.is_ready() == is_ready) => result.is_ok(),
    }
}

/// Runs the hub over and over, pausing longer each time it ends early; returns only when the
/// account is gone.
async fn run_hubs(account: Weak<RealAccount>, connections: CancellationToken) {
    let mut pause = FIRST_PAUSE;
    loop {
        let Some(current) = account.upgrade() else {
            return;
        };
        let (host, bridge, instance) = (
            Arc::clone(&current.services.mcp),
            Arc::clone(&current.mcp),
            current.id,
        );
        let opened = current
            .runtime
            .open_service(vec![MCP_BRIDGE.to_owned(), "hub".to_owned()])
            .await;
        drop(current);
        let started = Instant::now();
        match opened {
            Ok(handle) => {
                let launcher: Arc<dyn Launcher> = Arc::new(AccountLauncher(account.clone()));
                let hub = mcp::from_session(handle, "hub");
                match mcp::serve(hub, bridge, host, launcher, connections.clone()).await {
                    Ended::Exited if started.elapsed() >= HEALTHY_RUN => {
                        tracing::info!(%instance, "the MCP hub ended; starting it again");
                    }
                    Ended::Exited => {
                        tracing::warn!(%instance, pause_s = pause.as_secs(), "the MCP hub ended early");
                    }
                    Ended::Broken(reason) => {
                        tracing::warn!(%instance, reason, pause_s = pause.as_secs(), "stopped an MCP hub that misbehaved");
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%instance, error = %Chain(&error), pause_s = pause.as_secs(), "could not start the MCP hub");
            }
        }
        if started.elapsed() >= HEALTHY_RUN {
            pause = FIRST_PAUSE;
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(MAX_PAUSE);
    }
}

/// Keeps the account's servers in the settings of its Codex; returns only when the account is
/// gone.
async fn keep_codex(account: Weak<RealAccount>) {
    let Some(current) = account.upgrade() else {
        return;
    };
    let (host, bridge) = (Arc::clone(&current.services.mcp), Arc::clone(&current.mcp));
    let install = current.codex_install();
    drop(current);
    let write = |servers: Map<String, Value>| {
        let account = account.clone();
        async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let written = account.runtime.set_codex_servers(&servers).await;
            written.map_err(|error| Chain(&error).to_string())
        }
    };
    codex::account::keep(&host, &bridge, install, write).await;
}

impl RealAccount {
    /// Gives `claude` this computer's MCP servers for where it works, with `--mcp-config`;
    /// `false` when they did not get ready in time. One of the crew's own sessions is not
    /// opened then.
    pub(super) async fn with_mcp(
        self: &Arc<Self>,
        mut request: cm_instance::SessionRequest,
        session: SessionId,
        task_tools: Option<String>,
        lead_tools: Option<String>,
    ) -> Result<(cm_instance::SessionRequest, bool), ApiError> {
        let SessionCommand::Claude(args) = &mut request.command else {
            return Ok((request, true));
        };
        let tools = SessionTools {
            task: task_tools.as_deref(),
            lead: lead_tools.as_deref(),
            developer: crate::mcp::builtin_developer::is_mounted(args),
        };
        let launcher = AccountLauncher(Arc::downgrade(self));
        let prepared = self
            .services
            .mcp
            .prepare_session(&self.mcp, &launcher, session, &request.cwd, tools)
            .await;
        match prepared {
            // The `=` form: these options take any number of values otherwise.
            Ok(Some(session)) => {
                args.insert(0, format!("--mcp-config={}", session.path));
                if !session.allowed.is_empty() {
                    args.insert(0, format!("--allowedTools={}", session.allowed.join(",")));
                }
            }
            Ok(None) => {}
            Err(NoTools) if tools.is_crews() => return Err(tools_late()),
            Err(NoTools) => return Ok((request, false)),
        }
        Ok((request, true))
    }
}
