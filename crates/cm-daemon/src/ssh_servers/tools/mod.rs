//! The built-in MCP server `ssh` (`docs/ssh-servers.md`「MCP 工具」), answered by the daemon
//! over the connection an account's hub handed over. The caller is the hub's account; every
//! call checks again that the server exists, is authorized for it and has a trusted host
//! key. Jobs, transfers and forwards belong to the connection and end with it.

mod arguments;
mod audit;
mod definitions;
mod forwards;
mod guest_shell;
mod jobs;
mod launch;
mod marker;
mod output;
mod paths;
mod quote;
mod run;
mod transfers;
mod windows;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use async_trait::async_trait;
use cm_model::{InstanceId, SshServerId};
use cm_store::SshServerRecord;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use self::arguments::{parse, short};
pub(crate) use self::forwards::{Forwarded, Registry as ForwardRegistry};
use super::{SshServers, limits, routes};
use crate::mcp::builtin_rpc::{self, Settings};
use crate::mcp::{AccountBridge, GuestPipe, Launcher};

const SETTINGS: Settings = Settings {
    name: "cm-ssh",
    instructions: definitions::INSTRUCTIONS,
    // `stdin` and `data` are up to 1 MiB, which JSON may spell six times as long.
    max_line: 8 * 1024 * 1024,
    max_calls: limits::MAX_CALLS,
    busy: "too many ssh tool calls at once",
};

/// Numbers MCP connections, so forwards know which one opened them.
static CONNECTIONS: AtomicU64 = AtomicU64::new(0);

/// Who connected, and through what.
pub(crate) struct Caller {
    pub(crate) servers: Arc<SshServers>,
    pub(crate) instance: InstanceId,
    /// The session's working folder in Linux, for relative Linux paths.
    pub(crate) cwd: String,
    pub(crate) bridge: Arc<AccountBridge>,
    pub(crate) launcher: Arc<dyn Launcher>,
    pub(crate) pipe: GuestPipe,
    pub(crate) cancel: CancellationToken,
}

/// Serves one connection until it ends; what it started ends with it.
pub(crate) async fn serve(caller: Caller) {
    let Caller {
        servers,
        instance,
        cwd,
        bridge,
        launcher,
        pipe,
        cancel,
    } = caller;
    let account = servers
        .store
        .call(move |store| store.instance(instance))
        .await
        .ok()
        .flatten()
        .map_or_else(
            || instance.to_string(),
            |found| found.name.as_str().to_owned(),
        );
    let session = Arc::new(Session {
        number: CONNECTIONS.fetch_add(1, Ordering::Relaxed) + 1,
        limits: servers.limits(instance),
        servers,
        instance,
        account,
        cwd,
        bridge,
        launcher,
        jobs: jobs::Jobs::default(),
        transfers: transfers::Transfers::default(),
    });
    tracing::debug!(%instance, "ssh MCP connection opened");
    builtin_rpc::serve(
        &SETTINGS,
        Arc::clone(&session) as Arc<dyn builtin_rpc::Tools>,
        pipe,
        cancel,
    )
    .await;
    session.close().await;
    tracing::debug!(%instance, "ssh MCP connection closed");
}

pub(crate) struct Session {
    number: u64,
    servers: Arc<SshServers>,
    instance: InstanceId,
    account: String,
    cwd: String,
    bridge: Arc<AccountBridge>,
    launcher: Arc<dyn Launcher>,
    limits: Arc<limits::Account>,
    jobs: jobs::Jobs,
    transfers: transfers::Transfers,
}

/// A server this account may use now, with every server for its jump chain.
pub(crate) struct Authorized {
    pub(crate) record: SshServerRecord,
    pub(crate) servers: Vec<SshServerRecord>,
}

impl Authorized {
    pub(crate) fn name(&self) -> &str {
        &self.record.name
    }
}

impl Session {
    /// The server named `name` (ignoring case), when this account may use it.
    async fn authorize(&self, name: &str) -> Result<Authorized, String> {
        arguments::server(name)?;
        self.authorize_where(|server| server.name.eq_ignore_ascii_case(name))
            .await?
            .ok_or_else(|| {
                format!(
                    "there is no SSH server named {} for this account; the servers tool lists them",
                    short(name)
                )
            })
    }

    /// The server a job, transfer or forward was started on, while still allowed.
    async fn authorize_id(&self, id: SshServerId) -> Result<Authorized, String> {
        self.authorize_where(|server| server.id == id)
            .await?
            .ok_or_else(|| "this account may no longer use that SSH server".to_owned())
    }

    async fn authorize_where(
        &self,
        matches: impl Fn(&SshServerRecord) -> bool,
    ) -> Result<Option<Authorized>, String> {
        authorize(&self.servers, self.instance, matches).await
    }

    async fn close(&self) {
        self.jobs.end_all();
        self.transfers.cancel_all();
        self.servers.close_forwards_of_session(self).await;
    }

    async fn dispatch(
        &self,
        tool: &str,
        arguments: Value,
        server: &mut String,
    ) -> Result<Value, String> {
        match tool {
            "servers" => {
                parse::<arguments::Nothing>(arguments)?;
                self.list().await
            }
            "run" => run::run(self, parse(arguments)?, server).await,
            "job_start" => jobs::start(self, parse(arguments)?, server).await,
            "job_read" => jobs::read(self, parse(arguments)?, server).await,
            "job_write" => jobs::write(self, parse(arguments)?, server).await,
            "job_signal" => jobs::signal(self, parse(arguments)?, server).await,
            "job_list" => {
                parse::<arguments::Nothing>(arguments)?;
                Ok(jobs::list(self))
            }
            "upload" => transfers::upload(self, parse(arguments)?, server).await,
            "download" => transfers::download(self, parse(arguments)?, server).await,
            "sync" => transfers::sync(self, parse(arguments)?, server).await,
            "transfer_wait" => transfers::wait(self, parse(arguments)?, server).await,
            "transfer_cancel" => transfers::cancel(self, parse(arguments)?, server),
            "forward_open" => forwards::open(self, parse(arguments)?, server).await,
            "forward_close" => forwards::close(self, parse(arguments)?, server).await,
            "forward_list" => {
                parse::<arguments::Nothing>(arguments)?;
                forwards::list(self).await
            }
            other => Err(format!("there is no tool named {}", short(other))),
        }
    }

    /// The servers this account may use.
    async fn list(&self) -> Result<Value, String> {
        let loaded = self
            .servers
            .load()
            .await
            .map_err(|_| "Claude Manager could not read its SSH servers".to_owned())?;
        let listed: Vec<SshServerRecord> = loaded
            .servers
            .iter()
            .filter(|server| loaded.allows(server.id, self.instance))
            .cloned()
            .collect();
        let platforms = self.servers.platforms(&listed, &loaded.servers).await;
        let servers: Vec<Value> = listed
            .iter()
            .map(|server| {
                let platform = platforms.get(&server.id).copied();
                let mut entry = json!({
                    "name": server.name,
                    "address": address(server),
                    "os": match platform {
                        Some(cm_ssh::Platform::Windows) => "windows",
                        Some(cm_ssh::Platform::Unix) => "unix",
                        None => "unknown",
                    },
                    "connected": self.servers.pool.connections(&self.servers.key(server)) > 0,
                    "host_key_trusted": routes::trusted_key(server).is_ok(),
                });
                if let Some(shell) = platform.and_then(launch::shell_note) {
                    entry["shell"] = json!(shell);
                }
                if !server.note.is_empty() {
                    entry["note"] = json!(server.note);
                }
                entry
            })
            .collect();
        Ok(json!({"servers": servers}))
    }
}

#[async_trait]
impl builtin_rpc::Tools for Session {
    fn definitions(&self) -> Value {
        definitions::definitions()
    }

    async fn call(&self, name: String, arguments: Value, _: builtin_rpc::Progress) -> Value {
        let started = Instant::now();
        // The name came from Linux: only known ones reach the log.
        let tool = definitions::NAMES
            .into_iter()
            .find(|known| *known == name)
            .unwrap_or("unknown");
        let mut server = "-".to_owned();
        let outcome = match self.limits.call() {
            Ok(_permit) => self.dispatch(tool, arguments, &mut server).await,
            Err(refusal) => Err(refusal),
        };
        let (instances, instance, account) = (
            self.servers.instances.clone(),
            self.instance,
            self.account.clone(),
        );
        let (elapsed, is_error) = (started.elapsed(), outcome.is_err());
        let _ = tokio::task::spawn_blocking(move || {
            audit::record(
                &instances,
                instance,
                &audit::Call {
                    account: &account,
                    tool,
                    server: &server,
                    elapsed,
                    is_error,
                },
            );
        })
        .await;
        builtin_rpc::answer(outcome)
    }
}

/// The server matching `matches` when `instance` may use it and its host key is trusted.
pub(crate) async fn authorize(
    servers: &SshServers,
    instance: InstanceId,
    matches: impl Fn(&SshServerRecord) -> bool,
) -> Result<Option<Authorized>, String> {
    let loaded = servers
        .load()
        .await
        .map_err(|_| "Claude Manager could not read its SSH servers".to_owned())?;
    let Some(record) = loaded
        .servers
        .iter()
        .find(|server| matches(server) && loaded.allows(server.id, instance))
        .cloned()
    else {
        return Ok(None);
    };
    routes::trusted_key(&record).map_err(|refused| refused.text)?;
    Ok(Some(Authorized {
        record,
        servers: loaded.servers,
    }))
}

/// `user@host:port`, with brackets around an IPv6 address.
fn address(server: &SshServerRecord) -> String {
    if server.host.contains(':') {
        format!("{}@[{}]:{}", server.user, server.host, server.port)
    } else {
        format!("{}@{}:{}", server.user, server.host, server.port)
    }
}
