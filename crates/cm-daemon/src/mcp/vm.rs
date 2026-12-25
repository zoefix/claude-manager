//! Per-account native MCP metadata and controls. Configurations and secret values stay in VM.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, ErrorCode, McpRoute, McpServer, McpSource, McpVmScope, provider};
use cm_store::VmMcpCatalog;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::vm_protocol::{self, Entry, Failure, Reply, Request};
use super::{AccountBridge, Launcher, McpHost, shared_folders};

#[cfg(test)]
#[path = "vm_tests.rs"]
mod tests;

/// How long a session waits for Linux to say which servers of its own it has.
pub(super) const SESSION_LIMIT: Duration = Duration::from_secs(5);

/// Where a session works, by Linux paths.
pub(super) struct SessionPlace<'a> {
    pub(super) cwd: &'a str,
    /// The folder whose local scope it has.
    pub(super) project: &'a str,
    /// The names this computer has for a folder itself: in its `.mcp.json` they are not Linux's.
    pub(super) offered: &'a BTreeMap<String, BTreeSet<String>>,
}

impl SessionPlace<'_> {
    /// Its folder and those that one is in.
    fn folders(&self) -> Vec<String> {
        let mut folders = Vec::new();
        let mut folder = self.cwd;
        while let Some((above, name)) = folder.rsplit_once('/')
            && !name.is_empty()
        {
            folders.push(folder.to_owned());
            folder = above;
        }
        folders
    }

    fn applies(&self, entry: &Entry) -> bool {
        match entry.scope {
            McpVmScope::User => true,
            McpVmScope::Local => entry.path.as_deref() == Some(self.project),
            McpVmScope::Project => entry.path.as_deref().is_some_and(|path| {
                path == "/"
                    || self.cwd == path
                    || self
                        .cwd
                        .strip_prefix(path)
                        .is_some_and(|tail| tail.starts_with('/'))
            }),
        }
    }

    /// Whether `entry` keeps its name here, turned off or not.
    fn takes(&self, entry: &Entry) -> bool {
        let is_offered = entry.scope == McpVmScope::Project
            && entry
                .path
                .as_ref()
                .and_then(|path| self.offered.get(path))
                .is_some_and(|names| names.contains(&entry.name));
        self.applies(entry) && !is_offered
    }
}

#[derive(Default)]
pub(super) struct Accounts {
    live: Mutex<BTreeMap<InstanceId, Live>>,
    next: AtomicU64,
}

#[derive(Clone)]
struct Live {
    bridge: Arc<AccountBridge>,
    launcher: Arc<dyn Launcher>,
    cancel: CancellationToken,
    generation: u64,
}

pub(super) struct Binding {
    host: Weak<McpHost>,
    instance: InstanceId,
    generation: u64,
}

impl Drop for Binding {
    fn drop(&mut self) {
        if let Some(host) = self.host.upgrade() {
            let mut live = host
                .vm
                .live
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if live
                .get(&self.instance)
                .is_some_and(|entry| entry.generation == self.generation)
                && let Some(removed) = live.remove(&self.instance)
            {
                removed.cancel.cancel();
            }
        }
    }
}

impl McpHost {
    pub(super) fn bind_vm(
        self: &Arc<Self>,
        bridge: Arc<AccountBridge>,
        launcher: Arc<dyn Launcher>,
        cancel: CancellationToken,
    ) -> Binding {
        let instance = bridge.instance;
        let generation = self.vm.next.fetch_add(1, Ordering::Relaxed);
        let previous = self
            .vm
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                instance,
                Live {
                    bridge,
                    launcher,
                    cancel,
                    generation,
                },
            );
        if let Some(previous) = previous {
            previous.cancel.cancel();
        }
        Binding {
            host: Arc::downgrade(self),
            instance,
            generation,
        }
    }

    fn live_vm(&self, instance: InstanceId) -> Option<Live> {
        self.vm
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&instance)
            .filter(|entry| !entry.cancel.is_cancelled())
            .cloned()
    }

    async fn vm_catalog(&self, instance: InstanceId) -> Result<Option<VmMcpCatalog>, ApiError> {
        let catalogs = self.store.call(|store| store.vm_mcp_catalogs()).await?;
        Ok(catalogs
            .into_iter()
            .find(|catalog| catalog.instance == instance))
    }

    async fn vm_cache(&self, instance: InstanceId) -> Result<Vec<Entry>, ApiError> {
        let catalog = self.vm_catalog(instance).await?;
        Ok(catalog.map_or_else(Vec::new, |catalog| cached(&catalog.snapshot)))
    }

    /// Those of the accounts that have Claude, whose own settings name them.
    pub(super) async fn vm_servers(&self) -> Result<Vec<McpServer>, ApiError> {
        let (catalogs, accounts) = self
            .store
            .call(|store| Ok((store.vm_mcp_catalogs()?, store.list_instances()?)))
            .await?;
        let without_claude: BTreeSet<InstanceId> = accounts
            .into_iter()
            .filter(|account| !account.has_claude)
            .map(|account| account.id)
            .collect();
        Ok(catalogs
            .into_iter()
            .filter(|catalog| !without_claude.contains(&catalog.instance))
            .flat_map(|catalog| {
                cached(&catalog.snapshot)
                    .into_iter()
                    .map(move |entry| view(catalog.instance, &entry))
            })
            .collect())
    }

    async fn vm_projects(
        &self,
        instance: InstanceId,
        known: &[Entry],
    ) -> Result<Vec<String>, ApiError> {
        let folders = self.store.call(|store| store.list_folders()).await?;
        let mut roots: BTreeSet<String> = shared_folders(&folders, instance)
            .iter()
            .filter_map(|folder| cm_instance::guest_path(folder))
            .collect();
        roots.extend(known.iter().filter_map(|entry| entry.path.clone()));
        Ok(roots.into_iter().take(512).collect())
    }

    async fn save_vm_reply(
        &self,
        instance: InstanceId,
        old: Vec<Entry>,
        reply: Reply,
        removed: Option<&str>,
    ) -> Result<Vec<Entry>, ApiError> {
        let seen: BTreeSet<_> = reply
            .entries
            .iter()
            .map(|entry| entry.key.clone())
            .collect();
        let retained = old
            .into_iter()
            .filter(|entry| !reply.complete && !seen.contains(&entry.key))
            .map(|mut entry| {
                entry.problem = Some(vm_protocol::STALE.to_owned());
                entry
            });
        let entries = reply.entries.into_iter().chain(retained);
        let (entries, snapshot) = packed(entries.filter(|entry| removed != Some(&entry.key)))?;
        let catalog = VmMcpCatalog {
            instance,
            snapshot,
            observed_at: Timestamp::now(),
        };
        self.store
            .call(move |store| store.save_vm_mcp_catalog(&catalog))
            .await?;
        Ok(entries)
    }

    /// Scans the VM's own MCP settings into the cache; how the registration's files in Linux
    /// were when it looked, if it said.
    pub(super) async fn refresh_vm(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, &'static str> {
        let _sync = tokio::select! {
            () = cancel.cancelled() => return Ok(None),
            guard = bridge.registration.lock() => guard,
        };
        let instance = bridge.instance;
        let known = self
            .vm_cache(instance)
            .await
            .map_err(|_| "could not read cached VM MCP metadata")?;
        let projects = self
            .vm_projects(instance, &known)
            .await
            .map_err(|_| "could not read shared project roots")?;
        let mut reply = vm_protocol::invoke(launcher, cancel, &Request::scan(&projects))
            .await
            .map_err(|_| "could not safely read the VM MCP configuration")?;
        let files = reply.files.take();
        self.save_vm_reply(instance, known, reply, None)
            .await
            .map_err(|_| "could not cache VM MCP metadata")?;
        Ok(files)
    }

    /// How the registration's files in Linux are, without scanning: what a pass asks while
    /// nobody looks at the MCP list.
    pub(super) async fn vm_files(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        cancel: &CancellationToken,
    ) -> Option<String> {
        let _sync = tokio::select! {
            () = cancel.cancelled() => return None,
            guard = bridge.registration.lock() => guard,
        };
        vm_protocol::files(launcher, cancel).await
    }

    pub(super) fn is_vm_watched(&self) -> bool {
        self.vm_watch.is_watched()
    }

    pub(super) fn vm_watch_started(&self) -> tokio::sync::watch::Receiver<u64> {
        self.vm_watch.started()
    }

    /// The names servers set up in Linux keep from a session at `place`: as Linux has them now,
    /// or, when it does not say in time, as it last had them. It looks at no more than the
    /// session's own scopes and waits for no scan or registration of the daemon's.
    pub(super) async fn session_vm_names(
        &self,
        bridge: &AccountBridge,
        launcher: &dyn Launcher,
        place: &SessionPlace<'_>,
    ) -> Result<BTreeSet<String>, ApiError> {
        let instance = bridge.instance;
        let known = self.vm_catalog(instance).await?;
        let mut entries = known
            .as_ref()
            .map_or_else(Vec::new, |catalog| cached(&catalog.snapshot));
        let (folders, cancel) = (place.folders(), CancellationToken::new());
        let request = Request::session(&folders, place.project);
        let asking = vm_protocol::invoke(launcher, &cancel, &request);
        match tokio::time::timeout(SESSION_LIMIT, asking)
            .await
            .unwrap_or(Err(Failure::TimedOut))
        {
            Ok(reply) => {
                if reply.complete {
                    entries.retain(|entry| !place.applies(entry));
                }
                let found = reply.entries.into_iter();
                entries.extend(found.filter(|entry| place.applies(entry)));
                if reply.complete {
                    self.keep_session_look(instance, known, entries.iter().cloned())
                        .await?;
                }
            }
            Err(failure) => {
                tracing::warn!(%instance, ?failure, "Linux did not say which MCP servers it has; a session goes by what it last said");
            }
        }
        Ok(entries
            .into_iter()
            .filter(|entry| place.takes(entry))
            .map(|entry| entry.name)
            .collect())
    }

    /// Keeps what a session's look found with the rest that is `known`, unless that changed
    /// meanwhile: a scan or the person knows better.
    async fn keep_session_look(
        &self,
        instance: InstanceId,
        known: Option<VmMcpCatalog>,
        entries: impl Iterator<Item = Entry>,
    ) -> Result<(), ApiError> {
        let (_, snapshot) = packed(entries)?;
        if known
            .as_ref()
            .is_some_and(|known| known.snapshot == snapshot)
        {
            return Ok(());
        }
        let catalog = VmMcpCatalog {
            instance,
            snapshot,
            observed_at: Timestamp::now(),
        };
        self.store
            .call(move |store| {
                let now = store
                    .vm_mcp_catalogs()?
                    .into_iter()
                    .find(|catalog| catalog.instance == instance);
                if now == known {
                    store.save_vm_mcp_catalog(&catalog)?;
                }
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub(super) async fn set_vm_enabled(
        &self,
        server: &str,
        instance: InstanceId,
        enabled: bool,
    ) -> Result<McpServer, ApiError> {
        let (owner, key) = identity(server)?;
        if owner != instance {
            return Err(ApiError::invalid_request(
                "a VM MCP server belongs only to its source account",
            ));
        }
        self.change_vm(owner, &key, Some(enabled))
            .await?
            .map(|entry| view(owner, &entry))
            .ok_or_else(|| ApiError::not_found("MCP server", server))
    }

    pub(super) async fn remove_vm(&self, server: &str) -> Result<(), ApiError> {
        let (owner, key) = identity(server)?;
        self.change_vm(owner, &key, None).await?;
        Ok(())
    }

    async fn change_vm(
        &self,
        owner: InstanceId,
        key: &str,
        enabled: Option<bool>,
    ) -> Result<Option<Entry>, ApiError> {
        let account = self
            .store
            .call(move |store| store.instance(owner))
            .await?
            .ok_or_else(|| ApiError::not_found("account", owner))?;
        provider::require(&account, Provider::Claude)?;
        let offline = || {
            ApiError::new(
                ErrorCode::InstanceNotRunning,
                "start the source account before changing its MCP settings",
            )
            .with_param("account", account.command())
        };
        let live = self.live_vm(owner).ok_or_else(offline)?;
        let _sync = tokio::select! {
            () = live.cancel.cancelled() => return Err(offline()),
            guard = live.bridge.registration.lock() => guard,
        };
        let known = self.vm_cache(owner).await?;
        let entry = known
            .iter()
            .find(|entry| entry.key == key)
            .ok_or_else(|| ApiError::not_found("MCP server", key))?;
        let projects = self.vm_projects(owner, &known).await?;
        let request = Request {
            version: 1,
            operation: if enabled.is_some() {
                "setEnabled"
            } else {
                "remove"
            },
            projects: &projects,
            target: Some(entry.target()),
            key: Some(&entry.key),
            fingerprint: Some(&entry.fingerprint),
            enabled,
            local: None,
        };
        let result = vm_protocol::invoke(live.launcher.as_ref(), &live.cancel, &request).await;
        let reply = match result {
            Ok(reply) if reply.applied => reply,
            Ok(_) => return Err(ApiError::internal("the VM did not confirm its MCP change")),
            Err(error) => {
                if !live.cancel.is_cancelled()
                    && let Ok(reply) = vm_protocol::invoke(
                        live.launcher.as_ref(),
                        &live.cancel,
                        &Request::scan(&projects),
                    )
                    .await
                {
                    self.save_vm_reply(owner, known, reply, None).await?;
                }
                return Err(match error {
                    Failure::Unavailable => offline(),
                    Failure::NotFound => ApiError::not_found("MCP server", key),
                    Failure::Changed => ApiError::new(
                        ErrorCode::Busy,
                        "the VM MCP settings changed; refresh and try again",
                    ),
                    _ => ApiError::new(
                        ErrorCode::Busy,
                        "the VM could not safely update its MCP settings",
                    ),
                });
            }
        };
        let entries = self
            .save_vm_reply(owner, known, reply, enabled.is_none().then_some(key))
            .await?;
        Ok(entries.into_iter().find(|entry| entry.key == key))
    }
}

/// `entries` as they are cached, as many as fit.
fn packed(entries: impl Iterator<Item = Entry>) -> Result<(Vec<Entry>, String), ApiError> {
    let mut kept = Vec::new();
    let mut budget = 4 * 1024 * 1024 - 2;
    for entry in entries {
        if kept.len() == vm_protocol::MAX_ENTRIES {
            break;
        }
        let bytes = serde_json::to_vec(&entry)
            .map_err(|_| ApiError::internal("could not cache VM MCP metadata"))?;
        if bytes.len() + 1 > budget {
            continue;
        }
        budget -= bytes.len() + 1;
        kept.push(entry);
    }
    kept.sort_by(|first, second| first.key.cmp(&second.key));
    let snapshot = serde_json::to_string(&kept)
        .map_err(|_| ApiError::internal("could not cache VM MCP metadata"))?;
    if snapshot.len() > 4 * 1024 * 1024 {
        return Err(ApiError::invalid_request(
            "VM MCP metadata exceeds its limit",
        ));
    }
    Ok((kept, snapshot))
}

fn cached(snapshot: &str) -> Vec<Entry> {
    let Ok(mut entries) = serde_json::from_str::<Vec<Entry>>(snapshot) else {
        return Vec::new();
    };
    if entries.len() > vm_protocol::MAX_ENTRIES
        || entries.iter_mut().any(|entry| entry.check().is_err())
    {
        return Vec::new();
    }
    entries
}

fn identity(server: &str) -> Result<(InstanceId, String), ApiError> {
    let (owner, key) = server
        .strip_prefix("vm:")
        .and_then(|rest| rest.split_once(':'))
        .ok_or_else(|| ApiError::invalid_request("invalid VM MCP server id"))?;
    let owner = owner
        .parse()
        .map_err(|_| ApiError::invalid_request("invalid VM MCP source account"))?;
    if !vm_protocol::hex(key) {
        return Err(ApiError::invalid_request("invalid VM MCP server key"));
    }
    Ok((owner, key.to_owned()))
}

fn view(instance: InstanceId, entry: &Entry) -> McpServer {
    McpServer {
        id: format!("vm:{instance}:{}", entry.key),
        name: entry.name.clone(),
        source: McpSource::Vm {
            instance,
            scope: entry.scope,
            path: entry.path.clone(),
        },
        transport: entry.transport.clone(),
        route: McpRoute::InVm,
        disabled_for: if entry.enabled {
            Vec::new()
        } else {
            vec![instance]
        },
        problem: entry.problem.clone(),
        is_stale: entry.is_stale(),
    }
}
