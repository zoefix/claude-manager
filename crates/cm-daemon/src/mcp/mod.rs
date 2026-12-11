//! The MCP servers of this computer, offered to every account's Claude Code as if they were
//! configured inside its Linux (`docs/mcp.md`). Linux is not trusted: every connection it asks
//! for is checked against what this computer offers that account in that folder.

mod builtin;
#[cfg(all(test, unix))]
mod builtin_browser_tests;
mod builtin_feedback;
mod builtin_pages;
pub(crate) mod builtin_progress;
pub(crate) mod builtin_rpc;
mod catalog;
pub(crate) mod command;
mod config;
mod connection;
#[cfg(test)]
mod crew_tests;
mod desktop;
#[cfg(test)]
mod desktop_tests;
mod devtools;
mod discovery;
mod expand;
#[cfg(test)]
mod feedback_tests;
mod host_control;
mod host_jobs;
#[cfg(all(unix, any(test, feature = "fake")))]
pub(crate) mod host_linux;
mod host_process;
mod hub;
#[cfg(test)]
mod hub_limits_tests;
pub(crate) mod limits;
mod login_env;
mod manual;
#[cfg(test)]
mod pages_tests;
mod pipe;
mod protocol;
mod registration;
mod route;
pub(crate) mod secret_reads;
mod spec;
#[cfg(test)]
mod ssh_sshd_tests;
#[cfg(test)]
mod ssh_tests;
#[cfg(test)]
mod ssh_windows_tests;
mod stderr_tail;
#[cfg(test)]
mod tests;
mod vm;
mod vm_protocol;
mod vm_watch;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::MCP_BRIDGE;
use cm_model::{Folder, InstanceId};
use cm_platform::SecretStore;
use cm_proto::{ApiError, HostControlStatus, McpRoute, McpServer, McpServers, NewMcpServer};
use cm_store::{FolderRecord, McpServerRecord};
use sha2::{Digest, Sha256};

pub(crate) use self::catalog::is_within;
use self::catalog::{Catalog, Place, Plan, Server};
pub(crate) use self::desktop::DesktopOffer;
use self::discovery::{Discovery, Scope};
pub(crate) use self::host_control::HostControl;
pub(crate) use self::host_jobs::{
    BUILD_SLOTS, BuildEntry, EndCause, HostJob, HostJobKey, HostJobKind, HostJobState, HostJobs,
    JobOwner, MAX_OWN_RUNNING, OwnStart, OwnStartError, StopJobError,
};
pub(crate) use self::host_process::Launch;
pub(crate) use self::hub::{AccountBridge, Ended, serve};
pub(crate) use self::login_env::{Environment, LoginEnvironment};
use self::manual::StoredSecrets;
pub(crate) use self::pipe::{
    GuestPipe, GuestProcess, Launcher, ToGuest, from_session, process_from_session,
};
pub(crate) use self::protocol::ListenFor;
use crate::children::ChildRegistry;
use crate::errors::{Chain, api};
use crate::store_handle::StoreHandle;
#[cfg(test)]
pub(crate) use devtools::fixture::FixtureMcp;

/// Forwarded servers one account may have listening at once.
pub(crate) const MAX_FORWARDED: usize = 64;
const WRITE_CONFIG_LIMIT: Duration = Duration::from_secs(10);
const MAX_CONFIG_PATH: usize = 4096;
/// How long one decision waits for the configuration files; the read itself carries on.
const DISCOVERY_LIMIT: Duration = Duration::from_secs(8);
/// How long a browser connection waits for a settings change that holds the lock.
const MUTATION_LIMIT: Duration = Duration::from_secs(10);

/// What an accepted connection goes to on this computer.
#[derive(Debug)]
pub(crate) enum Target {
    Run(Launch),
    Browser {
        launch: Launch,
        epoch: u64,
        roots: Vec<Folder>,
    },
    Connect {
        host: String,
        port: u16,
    },
    /// The `task` server of one run of a crew's task, for the account doing it.
    CrewTask {
        crew: Arc<crate::crew::Crew>,
        task: String,
        token: String,
    },
    /// A goal's `crew` server for its lead's conversation run by the connecting account.
    CrewLead {
        crew: Arc<crate::crew::Crew>,
        admission: crate::crew::LeadAdmission,
    },
    /// The daemon's own `ssh` server, for a session working in `cwd` (a Linux path).
    Ssh {
        servers: Arc<crate::ssh_servers::SshServers>,
        cwd: String,
    },
    /// A port an account's Claude forwarded to a registered SSH server.
    SshForward(Arc<crate::ssh_servers::Forwarded>),
    /// The daemon's own `cm-feedback` server, for a session working in `cwd` (a Linux path).
    Feedback {
        reports: Arc<crate::feedback::ClaudeReports>,
        cwd: String,
    },
    /// The daemon's own `cm-pages` server, for a session working in `cwd` (a Linux path).
    Pages {
        pages: Arc<crate::share_pages::SharePages>,
        cwd: String,
    },
}

impl Target {
    /// Whether the connection runs a program on this computer, and so takes one of its
    /// [`limits::MAX_PROGRAMS`] places.
    pub(crate) fn starts_program(&self) -> bool {
        match self {
            Self::Run(_) | Self::Browser { .. } => true,
            Self::Connect { .. }
            | Self::CrewTask { .. }
            | Self::CrewLead { .. }
            | Self::Ssh { .. }
            | Self::SshForward(_)
            | Self::Feedback { .. }
            | Self::Pages { .. } => false,
        }
    }
}

pub(crate) struct McpHost {
    home: PathBuf,
    store: StoreHandle,
    secrets: Arc<dyn SecretStore>,
    children: ChildRegistry,
    environment: Arc<LoginEnvironment>,
    discovery: Arc<Mutex<Discovery>>,
    /// One configuration read at a time, waited for without a blocking thread.
    discovering: Arc<tokio::sync::Mutex<()>>,
    secret_reads: secret_reads::SecretReads,
    mutation: tokio::sync::Mutex<()>,
    revision: tokio::sync::watch::Sender<u64>,
    vm: vm::Accounts,
    /// Whether someone looks at the MCP list, so the VMs' own settings are scanned.
    vm_watch: vm_watch::VmWatch,
    host_control: Arc<HostControl>,
    /// The commands accounts run on this computer through `host`.
    host_jobs: Arc<HostJobs>,
    devtools: Arc<devtools::Service>,
    crew: OnceLock<Arc<crate::crew::Crew>>,
    ssh: OnceLock<Arc<crate::ssh_servers::SshServers>>,
    feedback: OnceLock<Arc<crate::feedback::ClaudeReports>>,
    pages: OnceLock<Arc<crate::share_pages::SharePages>>,
    /// Takes what a program in an account's Linux asks to open.
    guest_browser: OnceLock<Arc<crate::guest_browser::GuestBrowser>>,
    /// MCP programs running for every account together.
    programs: limits::Programs,
}

/// What a Claude session is started with: the MCP configuration in its Linux, and the
/// permission rules for tools it may use without asking.
pub(crate) struct SessionMcp {
    pub(crate) path: String,
    pub(crate) allowed: Vec<&'static str>,
}

/// Everything read for one decision.
struct Loaded {
    catalog: Catalog,
    folders: Vec<FolderRecord>,
    environment: Arc<Environment>,
}

impl McpHost {
    pub(crate) fn new(
        home: PathBuf,
        store: StoreHandle,
        secrets: Arc<dyn SecretStore>,
        children: ChildRegistry,
        instances: PathBuf,
    ) -> Arc<Self> {
        let host_control = HostControl::new(
            builtin::program(),
            Some(instances.clone()),
            store.clone(),
            children.clone(),
        );
        Arc::new(Self {
            environment: LoginEnvironment::new(home.clone()),
            host_jobs: HostJobs::new(Some(instances.clone()), host_control.build_slots()),
            devtools: devtools::Service::new(instances),
            host_control,
            home,
            store,
            secret_reads: secret_reads::SecretReads::new(Arc::clone(&secrets)),
            secrets,
            children,
            discovery: Arc::default(),
            discovering: Arc::default(),
            mutation: tokio::sync::Mutex::new(()),
            revision: tokio::sync::watch::Sender::new(0),
            vm: vm::Accounts::default(),
            vm_watch: vm_watch::VmWatch::default(),
            crew: OnceLock::new(),
            ssh: OnceLock::new(),
            feedback: OnceLock::new(),
            pages: OnceLock::new(),
            guest_browser: OnceLock::new(),
            programs: limits::Programs::default(),
        })
    }

    #[cfg(all(test, unix))]
    fn with_environment(
        home: PathBuf,
        store: StoreHandle,
        secrets: Arc<dyn SecretStore>,
        children: ChildRegistry,
        environment: Environment,
    ) -> Arc<Self> {
        Arc::new(Self {
            environment: LoginEnvironment::fixed(environment),
            devtools: devtools::Service::new(home.join("instances")),
            host_control: HostControl::new(None, None, store.clone(), children.clone()),
            host_jobs: HostJobs::new(
                Some(home.join("instances")),
                Some(home.join("run").join("host-builds")),
            ),
            home,
            store,
            secret_reads: secret_reads::SecretReads::new(Arc::clone(&secrets)),
            secrets,
            children,
            discovery: Arc::default(),
            discovering: Arc::default(),
            mutation: tokio::sync::Mutex::new(()),
            revision: tokio::sync::watch::Sender::new(0),
            vm: vm::Accounts::default(),
            vm_watch: vm_watch::VmWatch::default(),
            crew: OnceLock::new(),
            ssh: OnceLock::new(),
            feedback: OnceLock::new(),
            pages: OnceLock::new(),
            guest_browser: OnceLock::new(),
            programs: limits::Programs::default(),
        })
    }

    /// Reads the login shell's environment ahead of the first session that needs it.
    pub(crate) fn warm_up(self: &Arc<Self>) {
        let environment = Arc::clone(&self.environment);
        tokio::spawn(async move {
            environment.get().await;
        });
        let jobs = Arc::clone(&self.host_jobs);
        tokio::spawn(async move {
            jobs.recover().await;
        });
    }

    pub(crate) fn children(&self) -> &ChildRegistry {
        &self.children
    }

    pub(super) fn programs(&self) -> &limits::Programs {
        &self.programs
    }

    /// The environment programs on this computer start with; agents get it too.
    pub(crate) fn login_environment(&self) -> Arc<LoginEnvironment> {
        Arc::clone(&self.environment)
    }

    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    pub(crate) fn host_control(&self) -> &Arc<HostControl> {
        &self.host_control
    }

    pub(crate) fn host_jobs(&self) -> &Arc<HostJobs> {
        &self.host_jobs
    }

    pub(crate) async fn host_status(&self) -> HostControlStatus {
        self.host_control.status().await
    }

    pub(crate) fn bind_daemon(&self, daemon: std::sync::Weak<crate::daemon::Daemon>) {
        self.devtools.bind(daemon);
    }

    pub(crate) fn bind_guest_browser(&self, browser: Arc<crate::guest_browser::GuestBrowser>) {
        let _ = self.guest_browser.set(browser);
    }

    /// A program in `instance`'s Linux asked its hub to open `url`. This is no MCP
    /// connection: it takes none of the account's places.
    fn browse(&self, instance: InstanceId, url: String) {
        if let Some(browser) = self.guest_browser.get() {
            browser.from_guest(instance, &url);
        }
    }

    pub(crate) fn bind_crew(&self, crew: Arc<crate::crew::Crew>) {
        let _ = self.crew.set(crew);
    }

    pub(crate) fn bind_ssh(&self, servers: Arc<crate::ssh_servers::SshServers>) {
        let _ = self.ssh.set(servers);
    }

    pub(crate) fn bind_feedback(&self, reports: Arc<crate::feedback::ClaudeReports>) {
        let _ = self.feedback.set(reports);
    }

    pub(crate) fn bind_pages(&self, pages: Arc<crate::share_pages::SharePages>) {
        let _ = self.pages.set(pages);
    }

    /// The `cm-feedback` server, unless turned off for the account; checked again on every
    /// tool call.
    async fn feedback_target(
        &self,
        instance: InstanceId,
        cwd: Option<&str>,
    ) -> Result<Target, String> {
        let reports = self
            .feedback
            .get()
            .ok_or("sending reports is unavailable")?;
        let cwd = self
            .daemon_answered(builtin_feedback::ID, instance, cwd)
            .await?;
        Ok(Target::Feedback {
            reports: Arc::clone(reports),
            cwd,
        })
    }

    /// The `cm-pages` server, unless turned off for the account; checked again on every tool
    /// call.
    async fn pages_target(
        &self,
        instance: InstanceId,
        cwd: Option<&str>,
    ) -> Result<Target, String> {
        let pages = self.pages.get().ok_or("share pages are unavailable")?;
        let cwd = self
            .daemon_answered(builtin_pages::ID, instance, cwd)
            .await?;
        Ok(Target::Pages {
            pages: Arc::clone(pages),
            cwd,
        })
    }

    /// The checked working folder for a built-in server the daemon answers itself, unless the
    /// server is turned off for the account.
    async fn daemon_answered(
        &self,
        server: &'static str,
        instance: InstanceId,
        cwd: Option<&str>,
    ) -> Result<String, String> {
        let cwd = cwd
            .filter(|cwd| valid_guest_cwd(cwd))
            .ok_or("the working folder is not valid")?;
        let disabled = self
            .store
            .call(|store| store.mcp_disabled())
            .await
            .map_err(|_| "Claude Manager could not read its MCP settings".to_owned())?;
        if disabled
            .iter()
            .any(|row| row.server == server && row.instance == instance)
        {
            return Err("this MCP server is turned off for this account".into());
        }
        Ok(cwd.to_owned())
    }

    /// The `ssh` server for an account with at least one server; checked again on every
    /// tool call.
    async fn ssh_target(&self, instance: InstanceId, cwd: Option<&str>) -> Result<Target, String> {
        let servers = self.ssh.get().ok_or("SSH servers are unavailable")?;
        let cwd = cwd
            .filter(|cwd| valid_guest_cwd(cwd))
            .ok_or("the working folder is not valid")?;
        if !servers.admits(instance).await {
            return Err("no SSH server is available to this account".into());
        }
        Ok(Target::Ssh {
            servers: Arc::clone(servers),
            cwd: cwd.to_owned(),
        })
    }

    pub(crate) fn host_stop(&self) {
        self.host_control.stop_all();
    }

    async fn account_name(&self, instance: InstanceId) -> String {
        self.store
            .call(move |store| store.instance(instance))
            .await
            .ok()
            .flatten()
            .map_or_else(|| instance.to_string(), |found| found.name.to_string())
    }

    /// Covers database changes and their keychain writes or deletions, including reset.
    pub(crate) async fn mutation(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.mutation.lock().await
    }

    fn changed(&self) {
        self.revision
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub(super) fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.revision.subscribe()
    }

    async fn load(&self, with_secrets: bool) -> Result<Loaded, ApiError> {
        let (manual, disabled, enabled, folders) = self
            .store
            .call(|store| {
                Ok((
                    store.list_mcp_servers()?,
                    store.mcp_disabled()?,
                    store.mcp_enabled()?,
                    store.list_folders()?,
                ))
            })
            .await?;
        let accounts = self
            .store
            .call(|store| store.list_instances())
            .await?
            .into_iter()
            .map(|instance| instance.id)
            .collect::<Vec<_>>();
        let environment = self.environment.get().await;
        let secrets = if with_secrets {
            self.manual_secrets(&manual).await
        } else {
            HashMap::new()
        };
        let claude_json = claude_json(&self.home, &environment);
        let discovery = Arc::clone(&self.discovery);
        let shared: Vec<PathBuf> = folders
            .iter()
            .map(|record| PathBuf::from(&record.folder.path))
            .collect();
        let writable: Vec<PathBuf> = folders
            .iter()
            .filter(|record| record.writers().next().is_some())
            .map(|record| PathBuf::from(&record.folder.path))
            .collect();
        // A read stuck in the file system keeps its turn until it returns; later decisions
        // give up waiting instead of each parking another blocking thread behind it.
        let deadline = tokio::time::Instant::now() + DISCOVERY_LIMIT;
        let turn = tokio::time::timeout_at(deadline, Arc::clone(&self.discovering).lock_owned())
            .await
            .map_err(|_| discovery_late())?;
        let reading = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            let mut discovery = discovery.lock().unwrap_or_else(PoisonError::into_inner);
            discovery.read(
                &claude_json,
                &shared,
                |project| {
                    shared
                        .iter()
                        .any(|folder| is_within(folder, project) || is_within(project, folder))
                },
                |file| writable.iter().any(|folder| is_within(file, folder)),
            )
        });
        let mut found = tokio::time::timeout_at(deadline, reading)
            .await
            .map_err(|_| discovery_late())?
            .map_err(api)?;
        for record in &manual {
            let mut entry = manual::entry(record, secrets.get(&record.id).and_then(Option::as_ref));
            if with_secrets
                && record.has_secrets
                && !matches!(secrets.get(&record.id), Some(Some(_)))
            {
                entry.spec = Err("its values cannot be read from the keychain".into());
            }
            found.push(entry);
        }
        // The built-in browser tools drive this computer's account browser, so they are not
        // offered while every account's browser is in its Linux. Choices made before are kept.
        if !self
            .guest_browser
            .get()
            .is_some_and(|browser| browser.is_active())
        {
            found.push(self.devtools.discovered());
        }
        if self.feedback.get().is_some() {
            found.push(builtin_feedback::discovered());
        }
        if self.pages.get().is_some() {
            found.push(builtin_pages::discovered());
        }
        if let Some(program) = self.host_control.program() {
            found.push(builtin::discovered(program));
        }
        let lookup = |name: &str| environment.get(name).map(str::to_owned);
        let catalog = Catalog::build(found, &disabled, &enabled, &accounts, &lookup);
        Ok(Loaded {
            catalog,
            folders,
            environment,
        })
    }

    async fn manual_secrets(
        &self,
        records: &[McpServerRecord],
    ) -> HashMap<String, Option<StoredSecrets>> {
        let reads = records
            .iter()
            .filter(|record| record.has_secrets)
            .map(|record| async move {
                let value = match self.secret_reads.read(&record.id).await {
                    Ok(Some(bytes)) => StoredSecrets::from_bytes(&bytes),
                    Ok(None) => None,
                    Err(error) => {
                        tracing::warn!(server = %record.name, %error, "cannot read an MCP server's values from the keychain");
                        None
                    }
                };
                (record.id.clone(), value)
            });
        futures::future::join_all(reads).await.into_iter().collect()
    }

    /// Everything there is, for clients. Reading it keeps the VMs' own settings scanned for a
    /// while (`vm_watch`).
    pub(crate) async fn list(&self) -> Result<McpServers, ApiError> {
        self.vm_watch.read();
        let loaded = self.load(false).await?;
        let mut servers: Vec<_> = loaded
            .catalog
            .servers
            .iter()
            .map(|server| loaded.catalog.view(server))
            .collect();
        servers.extend(self.vm_servers().await?);
        Ok(McpServers { servers })
    }

    pub(crate) async fn set_enabled(
        &self,
        server: &str,
        instance: InstanceId,
        enabled: bool,
    ) -> Result<McpServer, ApiError> {
        if server == builtin::ID {
            return Err(ApiError::invalid_request(
                "the host server is on for every account and cannot be turned on or off",
            )
            .with_param("server", server));
        }
        if server.starts_with("vm:") {
            return self.set_vm_enabled(server, instance, enabled).await;
        }
        let _mutation = self.mutation().await;
        let loaded = self.load(false).await?;
        if loaded.catalog.get(server).is_none() {
            return Err(ApiError::not_found("MCP server", server));
        }
        let id = server.to_owned();
        if server == devtools::ID {
            if !enabled {
                self.devtools.stop(instance);
            }
            self.store
                .call(move |store| store.set_mcp_opted_in(&id, instance, enabled))
                .await?;
        } else {
            self.store
                .call(move |store| store.set_mcp_enabled(&id, instance, enabled))
                .await?;
        }
        self.changed();
        tracing::info!(%instance, server, enabled, "changed an MCP server for an account");
        self.view(server).await
    }

    pub(crate) async fn browser_sharing_changed(&self, records: &[FolderRecord]) {
        let _mutation = self.mutation().await;
        self.devtools.revoke_sharing(records);
    }

    async fn view(&self, server: &str) -> Result<McpServer, ApiError> {
        let loaded = self.load(false).await?;
        loaded
            .catalog
            .get(server)
            .map(|found| loaded.catalog.view(found))
            .ok_or_else(|| ApiError::not_found("MCP server", server))
    }

    pub(crate) async fn add(&self, params: NewMcpServer) -> Result<McpServer, ApiError> {
        let _mutation = self.mutation().await;
        let name = params.name.clone();
        let (record, secrets) = manual::prepare(params).map_err(ApiError::invalid_request)?;
        let name_in_use = || {
            ApiError::invalid_request(format!("an MCP server named {name:?} already exists"))
                .with_param("name", &name)
        };
        let loaded = self.load(false).await?;
        if matches!(
            name.as_str(),
            builtin::NAME
                | devtools::NAME
                | builtin_feedback::NAME
                | builtin_pages::NAME
                | crate::crew::LEAD_SERVER_NAME
                | crate::ssh_servers::SERVER_NAME
        ) || loaded
            .catalog
            .servers
            .iter()
            .any(|server| server.name == name)
        {
            return Err(name_in_use());
        }
        let saved = record.clone();
        match self
            .store
            .call(move |store| store.add_mcp_server(&saved))
            .await
        {
            Ok(()) => {}
            Err(error) if error.code == cm_proto::ErrorCode::NameTaken => return Err(name_in_use()),
            Err(error) => return Err(error),
        }
        if !secrets.is_empty() {
            let store = Arc::clone(&self.secrets);
            let id = record.id.clone();
            let bytes = secrets.to_bytes();
            let saved =
                match tokio::task::spawn_blocking(move || store.set_mcp_secrets(&id, &bytes)).await
                {
                    Ok(saved) => saved.map_err(api),
                    Err(error) => {
                        tracing::error!(
                            panicked = error.is_panic(),
                            "could not save an MCP server's values"
                        );
                        Err(ApiError::internal("could not save the MCP server's values"))
                    }
                };
            if let Err(error) = saved {
                // A failing worker may already have written the values.
                let (name, id) = (record.name.clone(), manual::server_id(&record.name));
                if let Err(rollback) = self
                    .store
                    .call(move |store| store.remove_mcp_server(&name, &id))
                    .await
                {
                    tracing::error!(code = %rollback.code, "could not roll back an MCP server's settings");
                }
                self.forget_secrets(record.id.clone()).await;
                return Err(error);
            }
        }
        tracing::info!(server = %record.name, "added an MCP server");
        self.changed();
        self.view(&manual::server_id(&record.name)).await
    }

    pub(crate) async fn remove(&self, server: &str) -> Result<(), ApiError> {
        if server.starts_with("vm:") {
            return self.remove_vm(server).await;
        }
        let _mutation = self.mutation().await;
        let Some(name) = server.strip_prefix("manual:") else {
            return Err(ApiError::invalid_request(
                "only MCP servers added in Claude Manager can be removed; turn the others off",
            ));
        };
        let (name, id) = (name.to_owned(), server.to_owned());
        let removed = self
            .store
            .call(move |store| store.remove_mcp_server(&name, &id))
            .await?
            .ok_or_else(|| ApiError::not_found("MCP server", server))?;
        if removed.has_secrets {
            self.forget_secrets(removed.id).await;
        }
        tracing::info!(server = %removed.name, "removed an MCP server");
        self.changed();
        Ok(())
    }

    /// Removes a server's values from the keychain, logging rather than failing: the server
    /// is already gone.
    pub(crate) async fn forget_secrets(&self, id: String) {
        let secrets = Arc::clone(&self.secrets);
        let deleted = tokio::task::spawn_blocking(move || secrets.delete_mcp_secrets(&id)).await;
        if let Ok(Err(error)) = deleted {
            tracing::warn!(error = %Chain(&error), "could not remove an MCP server's values from the keychain");
        }
    }

    /// Checks an enabled server and a plain Linux cwd. Project servers also require a
    /// related shared folder; global host programs always start in the host home folder.
    pub(crate) async fn target(
        &self,
        instance: InstanceId,
        server: &str,
        cwd: Option<&str>,
    ) -> Result<Target, String> {
        if server.starts_with(crate::crew::LEAD_SERVER_PREFIX) {
            let crew = self.crew.get().ok_or("the crew is unavailable")?;
            let admission = crew.admits_lead_server(instance, server)?;
            return Ok(Target::CrewLead {
                crew: Arc::clone(crew),
                admission,
            });
        }
        if server.starts_with(crate::crew::TASK_SERVER_PREFIX) {
            let crew = self
                .crew
                .get()
                .filter(|crew| crew.serves_task(server))
                .ok_or("this task is over, so its tools are closed")?;
            let (task, token) = crew.admits_task_server(instance, server)?;
            return Ok(Target::CrewTask {
                crew: Arc::clone(crew),
                task,
                token,
            });
        }
        if server == crate::ssh_servers::SERVER_ID {
            return self.ssh_target(instance, cwd).await;
        }
        if server == builtin_feedback::ID {
            return self.feedback_target(instance, cwd).await;
        }
        if server == builtin_pages::ID {
            return self.pages_target(instance, cwd).await;
        }
        if server.starts_with(crate::ssh_servers::FORWARD_PREFIX) {
            let servers = self.ssh.get().ok_or("SSH servers are unavailable")?;
            if cwd.is_some() {
                return Err("this forwarded port is not an MCP server".into());
            }
            return servers
                .forwarded(instance, server)
                .await
                .map(Target::SshForward);
        }
        let loaded = self.load(true).await.map_err(|error| {
            tracing::warn!(code = %error.code, "cannot read the MCP settings");
            "Claude Manager could not read its MCP settings".to_owned()
        })?;
        let shared = shared_folders(&loaded.folders, instance);
        let Some(cwd) = cwd else {
            let refused = || refusal(&loaded.catalog, instance, server);
            let found = loaded
                .catalog
                .offered(instance, None, &shared)
                .into_iter()
                .find(|found| found.id == server && found.route == McpRoute::Forwarded)
                .ok_or_else(refused)?;
            let Some(Plan::Remote { url, .. }) = &found.plan else {
                return Err(refused());
            };
            let (host, port) = route::connect_target(url).ok_or_else(refused)?;
            return Ok(Target::Connect { host, port });
        };
        if !valid_guest_cwd(cwd) {
            return Err("the working folder is not valid".into());
        }
        if server == devtools::ID {
            let found = loaded
                .catalog
                .get(server)
                .ok_or("the built-in browser server is unavailable")?;
            if !loaded.catalog.is_enabled(server, instance) || found.plan.is_none() {
                return Err(refusal(&loaded.catalog, instance, server));
            }
            let service = Arc::clone(&self.devtools);
            let environment = Arc::clone(&loaded.environment);
            let folders: Vec<_> = loaded
                .folders
                .iter()
                .filter(|record| record.instances.contains(&instance))
                .map(|record| record.folder.clone())
                .collect();
            let (launch, roots) = tokio::task::spawn_blocking(move || {
                service.launch(instance, &folders, &environment)
            })
            .await
            .map_err(|_| "the built-in browser components could not be checked")?
            .map_err(|_| "the built-in Chrome DevTools components are missing or invalid")?;
            let epoch = self.browser_epoch(instance, &roots).await?;
            return Ok(Target::Browser {
                launch,
                epoch,
                roots,
            });
        }
        if let Some(found) = loaded.catalog.get(server)
            && found.id == builtin::ID
        {
            if !loaded.catalog.is_enabled(server, instance) || found.plan.is_none() {
                return Err(refusal(&loaded.catalog, instance, server));
            }
            let state = self
                .host_control
                .state_dir(instance)
                .ok_or("Claude Manager has no folder for this account")?;
            let lease = self.host_control.input_lease();
            let slots = self.host_control.build_slots();
            let account = self.account_name(instance).await;
            // The session's folder when it is shared; the host home folder otherwise.
            let folder = cm_instance::host_path(cwd)
                .filter(|cwd| shared.iter().any(|folder| is_within(cwd, folder)));
            let found = found.clone();
            let home = self.home.clone();
            let environment = Arc::clone(&loaded.environment);
            return tokio::task::spawn_blocking(move || {
                let mut launch = launch(&found, &home, &environment)?;
                let folder = folder.filter(|folder| folder.is_dir());
                launch.args.extend(builtin::arguments(
                    &account,
                    &state,
                    lease.as_deref(),
                    slots.as_deref(),
                    folder.as_deref(),
                ));
                if let Some(folder) = folder {
                    launch.cwd = folder;
                }
                launch.is_host_control = true;
                Ok(Target::Run(launch))
            })
            .await
            .map_err(|_| "Claude Manager could not check the request".to_owned())?;
        }
        if let Some(found) = loaded.catalog.get(server)
            && matches!(found.scope, Scope::User | Scope::Manual)
        {
            if !loaded.catalog.is_enabled(server, instance)
                || found.plan.is_none()
                || found.route != McpRoute::ThisComputer
            {
                return Err(refusal(&loaded.catalog, instance, server));
            }
            let found = found.clone();
            let home = self.home.clone();
            let environment = Arc::clone(&loaded.environment);
            return tokio::task::spawn_blocking(move || {
                launch(&found, &home, &environment).map(Target::Run)
            })
            .await
            .map_err(|_| "Claude Manager could not check the request".to_owned())?;
        }
        let cwd = cm_instance::host_path(cwd).ok_or("the working folder is not valid")?;
        if !shared.iter().any(|folder| is_within(&cwd, folder)) {
            return Err("the working folder is not shared with this account".into());
        }
        let home = self.home.clone();
        let environment = Arc::clone(&loaded.environment);
        let id = server.to_owned();
        tokio::task::spawn_blocking(move || {
            let project = project_folder(&cwd);
            let place = Place {
                cwd: &cwd,
                project: &project,
            };
            let found = loaded
                .catalog
                .offered(instance, Some(place), &shared)
                .into_iter()
                .find(|found| found.id == id && found.route == McpRoute::ThisComputer)
                .ok_or_else(|| refusal(&loaded.catalog, instance, &id))?;
            launch(found, &home, &environment).map(Target::Run)
        })
        .await
        .map_err(|_| "Claude Manager could not check the request".to_owned())?
    }

    /// Turning the browser server off and unsharing a folder both change the database and the
    /// epoch under `mutation`. Checking both under it, after the slow preparation, means a
    /// revocation that began meanwhile is never missed, without holding the lock throughout.
    async fn browser_epoch(&self, instance: InstanceId, roots: &[Folder]) -> Result<u64, String> {
        let _mutation = tokio::time::timeout(MUTATION_LIMIT, self.mutation())
            .await
            .map_err(|_| {
                "Claude Manager is busy changing its MCP settings; try again".to_owned()
            })?;
        let (enabled, folders) = self
            .store
            .call(|store| Ok((store.mcp_enabled()?, store.list_folders()?)))
            .await
            .map_err(|_| "Claude Manager could not read its MCP settings".to_owned())?;
        if !enabled
            .iter()
            .any(|entry| entry.instance == instance && entry.server == devtools::ID)
        {
            return Err("this MCP server is turned off for this account".into());
        }
        let still_shared = roots.iter().all(|root| {
            folders
                .iter()
                .any(|record| record.instances.contains(&instance) && record.folder == *root)
        });
        if !still_shared {
            return Err("the account's shared folders changed; try again".into());
        }
        Ok(self.devtools.epoch(instance))
    }

    /// Writes a complete snapshot, serialized per account. The settings are read before taking
    /// the account's lock, since the keychain and host files can be slow; a read older than the
    /// last one written is dropped, and if settings change while Linux writes, they are read
    /// and written again so a stale write cannot be the last one. `scanned` is how Linux's
    /// registration files were at a scan just now: when they are as the last write of this
    /// same snapshot left them, Linux holds it already and nothing is run there.
    pub(crate) async fn sync_registration(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        scanned: Option<&str>,
    ) -> Result<(), String> {
        let mut changes = self.changes();
        loop {
            let revision = *changes.borrow_and_update();
            let read = bridge
                .registration_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            let loaded = self
                .load(true)
                .await
                .map_err(|_| "could not read the MCP settings".to_owned())?;
            let mut written = bridge.registration.lock().await;
            if *written > read {
                return Ok(());
            }
            if *changes.borrow() != revision {
                continue;
            }
            let instance = bridge.instance;
            let shared = shared_folders(&loaded.folders, instance);
            let ports = bridge.listen(listen_set(&loaded, instance)).await;
            let snapshot = tokio::task::spawn_blocking(move || {
                registration::snapshot(&loaded.catalog, instance, &shared, &ports)
            })
            .await
            .map_err(|_| "could not prepare MCP registration".to_owned())?;
            if *changes.borrow() != revision {
                continue;
            }
            let digest: [u8; 32] = Sha256::digest(snapshot.as_bytes()).into();
            let is_held = scanned.is_some_and(|files| {
                bridge
                    .applied()
                    .is_some_and(|applied| applied.snapshot == digest && applied.files == files)
            });
            if is_held {
                *written = read;
                return Ok(());
            }
            let registered = registration::apply(launcher, &snapshot).await;
            let registered = registered.inspect_err(|_| bridge.set_applied(None))?;
            bridge.set_applied(
                registered
                    .files
                    .filter(|files| vm_protocol::hex(files))
                    .map(|files| hub::Applied {
                        snapshot: digest,
                        files,
                    }),
            );
            *written = read;
            tracing::debug!(%instance, servers = registered.registered, conflicts = registered.conflicts, "synchronized persistent MCP settings");
            if *changes.borrow() == revision {
                return Ok(());
            }
        }
    }

    /// Writes the MCP configuration for a session of `bridge`'s account working in `cwd` (a
    /// path on this computer) into its Linux, and returns where it is there. `None` when
    /// there is nothing to configure or it could not be written; the session then starts
    /// without it.
    pub(crate) async fn session_config(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        cwd: &Path,
        name: &str,
        tools: SessionTools<'_>,
    ) -> Option<SessionMcp> {
        let task_tools = tools.task;
        let instance = bridge.instance;
        if let Err(error) = self.sync_registration(bridge, launcher, None).await {
            tracing::warn!(%instance, %error, "could not synchronize persistent MCP settings before a Claude session");
        }
        let loaded = match self.load(true).await {
            Ok(loaded) => loaded,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "cannot read the MCP settings; the session starts without MCP servers");
                return None;
            }
        };
        let shared = shared_folders(&loaded.folders, instance);
        let cwd_owned = cwd.to_owned();
        let Ok(project) = tokio::task::spawn_blocking(move || project_folder(&cwd_owned)).await
        else {
            tracing::warn!(%instance, "could not find the session's project folder; it starts without MCP servers");
            return None;
        };
        let place = Place {
            cwd,
            project: &project,
        };
        self.refresh_session_vm(bridge, launcher).await;
        let (Some(guest_cwd), Some(guest_project)) = (
            cm_instance::guest_path(cwd),
            cm_instance::guest_path(&project),
        ) else {
            tracing::warn!(%instance, "the session's folder has no Linux path; it starts without MCP servers");
            return None;
        };
        let native = match self
            .native_vm_names(instance, &guest_cwd, &guest_project)
            .await
        {
            Ok(native) => native,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "could not read the MCP servers set up in Linux; the session starts without MCP servers");
                return None;
            }
        };
        let effective: Vec<_> = loaded
            .catalog
            .effective(instance, place, &shared)
            .into_iter()
            .filter(|server| !native.contains(&server.name))
            .collect();
        let ports = if effective
            .iter()
            .any(|server| server.route == McpRoute::Forwarded)
        {
            bridge.listen(listen_set(&loaded, instance)).await
        } else {
            BTreeMap::new()
        };
        let is_ssh_offered = self.offers_ssh(instance).await;
        let mut entries = config::entries(&effective, &ports);
        if is_ssh_offered {
            entries.insert(
                crate::ssh_servers::SERVER_NAME.to_owned(),
                serde_json::json!({
                    "type": "stdio",
                    "command": MCP_BRIDGE,
                    "args": ["connect", crate::ssh_servers::SERVER_ID],
                }),
            );
        }
        if let Some(server) = tools.lead {
            entries.insert(
                crate::crew::LEAD_SERVER_NAME.to_owned(),
                serde_json::json!({
                    "type": "stdio",
                    "command": MCP_BRIDGE,
                    "args": ["connect", server],
                }),
            );
        }
        if let Some(server) = task_tools {
            entries.insert(
                crate::crew::TASK_SERVER_NAME.to_owned(),
                serde_json::json!({
                    "type": "stdio",
                    "command": MCP_BRIDGE,
                    "args": ["connect", server],
                }),
            );
        }
        let text = config::render_entries(entries)?;
        let mut allowed = allowed_rules(&effective, is_ssh_offered, task_tools.is_some());
        if tools.lead.is_some() {
            allowed.push(crate::crew::LEAD_ALLOW_RULE);
        }
        match write_config(launcher, name, &text).await {
            Ok(path) => {
                tracing::info!(%instance, servers = effective.len(), "registered MCP servers for a session");
                Some(SessionMcp { path, allowed })
            }
            Err(error) => {
                tracing::warn!(%instance, %error, "could not register MCP servers for a session");
                None
            }
        }
    }
}

/// The per-run built-in servers a session gets besides its account's own.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SessionTools<'a> {
    /// A task's own `task` server (`builtin:task/<task>/<token>`).
    pub(crate) task: Option<&'a str>,
    /// A goal's `crew` server (`builtin:crew/lead/<goal>/<token>`).
    pub(crate) lead: Option<&'a str>,
}

impl McpHost {
    /// Whether a session gets the `ssh` server: the account may use some SSH server.
    async fn offers_ssh(&self, instance: InstanceId) -> bool {
        match self.ssh.get() {
            Some(servers) => servers.admits(instance).await,
            None => false,
        }
    }
}

/// The permission rules a session's Claude Code gets with `--allowedTools` for `servers`
/// and the per-session built-ins it is offered. Opting into a built-in server grants only
/// that server's tools.
fn allowed_rules(
    servers: &[&Server],
    is_ssh_offered: bool,
    has_task_tools: bool,
) -> Vec<&'static str> {
    let mut allowed: Vec<&'static str> = servers
        .iter()
        .filter_map(|server| builtin::permission_rule(&server.id))
        .collect();
    if is_ssh_offered {
        allowed.push(crate::ssh_servers::ALLOW_RULE);
    }
    if has_task_tools {
        allowed.push(crate::crew::TASK_ALLOW_RULE);
    }
    allowed
}

fn valid_guest_cwd(cwd: &str) -> bool {
    cwd == "/"
        || cwd.strip_prefix('/').is_some_and(|rest| {
            rest.split('/').all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && !part.chars().any(char::is_control)
            })
        })
}

fn claude_json(home: &Path, environment: &Environment) -> PathBuf {
    environment
        .get("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.to_owned())
        .join(".claude.json")
}

fn shared_folders(folders: &[FolderRecord], instance: InstanceId) -> Vec<PathBuf> {
    folders
        .iter()
        .filter(|record| record.instances.contains(&instance))
        .map(|record| PathBuf::from(&record.folder.path))
        .collect()
}

fn listen_set(loaded: &Loaded, instance: InstanceId) -> Vec<ListenFor> {
    let shared = shared_folders(&loaded.folders, instance);
    loaded
        .catalog
        .offered(instance, None, &shared)
        .into_iter()
        .filter(|server| server.route == McpRoute::Forwarded)
        .filter_map(|server| match &server.plan {
            Some(Plan::Remote { url, .. }) => Some(ListenFor {
                server: server.id.clone(),
                port: url.port_or_known_default().unwrap_or(0),
            }),
            _ => None,
        })
        .take(MAX_FORWARDED)
        .collect()
}

/// Why `server` cannot be reached, as Claude Code inside Linux shows it.
fn discovery_late() -> ApiError {
    tracing::warn!("reading the MCP configuration files took too long");
    ApiError::new(
        cm_proto::ErrorCode::Busy,
        "the MCP configuration files could not be read in time",
    )
}

fn refusal(catalog: &Catalog, instance: InstanceId, server: &str) -> String {
    match catalog.get(server) {
        None => "the host has no MCP server with this id".into(),
        Some(_) if !catalog.is_enabled(server, instance) => {
            "this MCP server is turned off for this account".into()
        }
        Some(found) if found.problem.is_some() => format!(
            "this MCP server cannot be used: {}",
            found.problem.as_deref().unwrap_or_default()
        ),
        Some(_) => "this MCP server is not offered here".into(),
    }
}

/// The folder Claude Code keys its local scope by: the nearest one with `.git` (a folder, or
/// a file in worktrees), or `cwd` itself. Blocking.
fn project_folder(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|folder| std::fs::symlink_metadata(folder.join(".git")).is_ok())
        .unwrap_or(cwd)
        .to_owned()
}

/// How `server`'s program starts: in its project folder (or the home folder), with the
/// login environment plus its own variables, the command found through that `PATH`.
/// Blocking.
fn launch(server: &Server, home: &Path, environment: &Environment) -> Result<Launch, String> {
    let Some(Plan::Run { command, args, env }) = &server.plan else {
        return Err("this MCP server is not run on the host".into());
    };
    let cwd = match &server.scope {
        Scope::Local(folder) | Scope::Project(folder) if folder.is_dir() => folder.clone(),
        _ => home.to_owned(),
    };
    let mut variables: Vec<(String, String)> = environment
        .iter()
        .filter(|(name, _)| !env.keys().any(|own| same_variable(own, name)))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    variables.extend(
        env.iter()
            .map(|(name, value)| (name.clone(), value.expose().to_owned())),
    );
    let path = variables
        .iter()
        .find(|(name, _)| same_variable(name, "PATH"))
        .map(|(_, value)| value.as_str());
    #[cfg(windows)]
    let program = {
        let extensions = variables
            .iter()
            .find(|(name, _)| same_variable(name, "PATHEXT"))
            .map(|(_, value)| value.as_str());
        command::resolve_windows(
            command,
            &cwd.to_string_lossy(),
            path,
            extensions,
            |candidate| Path::new(candidate).is_file(),
        )
        .map(PathBuf::from)
    };
    #[cfg(not(windows))]
    let program = command::resolve_unix(command, &cwd, path, command::is_runnable);
    let program = program.ok_or_else(|| format!("{command} is not installed on the host"))?;
    Ok(Launch {
        program,
        args: args.clone(),
        env: variables,
        cwd,
        server: server.id.clone(),
        is_host_control: false,
    })
}

fn same_variable(first: &str, second: &str) -> bool {
    if cfg!(windows) {
        first.eq_ignore_ascii_case(second)
    } else {
        first == second
    }
}

/// Stores `text` in Linux with `cm-mcp write-config` and returns the file's path there.
async fn write_config(launcher: &dyn Launcher, name: &str, text: &str) -> Result<String, String> {
    let argv = vec![
        MCP_BRIDGE.to_owned(),
        "write-config".to_owned(),
        name.to_owned(),
    ];
    let GuestPipe { input, mut output } = launcher.launch(argv).await?;
    let writing = async {
        input
            .send(ToGuest::Data(Bytes::copy_from_slice(text.as_bytes())))
            .await
            .map_err(|_| "the program ended early".to_owned())?;
        input
            .send(ToGuest::Eof)
            .await
            .map_err(|_| "the program ended early".to_owned())?;
        let mut said = Vec::new();
        while let Some(chunk) = output.recv().await {
            if said.len() + chunk.len() > MAX_CONFIG_PATH {
                return Err("the program said too much".to_owned());
            }
            said.extend_from_slice(&chunk);
        }
        Ok(said)
    };
    let said = tokio::time::timeout(WRITE_CONFIG_LIMIT, writing)
        .await
        .map_err(|_| "writing took too long".to_owned())??;
    let path = String::from_utf8(said).map_err(|_| "the path is not text".to_owned())?;
    let path = path.trim_end_matches('\n');
    let is_valid = path.starts_with('/') && !path.chars().any(char::is_control);
    if is_valid {
        Ok(path.to_owned())
    } else {
        Err("the program did not say where it wrote the file".into())
    }
}
