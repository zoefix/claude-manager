//! Persistent Claude Code registration, preserving host scopes and guest-owned settings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::MCP_REGISTRATION;
use cm_model::InstanceId;
use serde::Deserialize;
use serde_json::{Map, json};
use zeroize::Zeroizing;

use super::catalog::{Catalog, Place, Server, is_within};
use super::discovery::Scope;
use super::pipe::{GuestPipe, Launcher, ToGuest};
use super::{config, project_folder};

const WRITE_LIMIT: Duration = Duration::from_secs(10);
const MAX_REPLY: usize = 1024;

pub(super) fn snapshot(
    catalog: &Catalog,
    instance: InstanceId,
    shared: &[PathBuf],
    ports: &BTreeMap<String, u16>,
) -> Zeroizing<String> {
    let globals = config::entries(&catalog.globals(instance), ports);
    let mut projects = Map::new();
    for folder in folders(catalog, instance, shared) {
        let Some(guest) = cm_instance::guest_path(folder) else {
            continue;
        };
        let entries = config::entries(&servers_of(catalog, instance, shared, folder), ports);
        if !entries.is_empty() {
            projects.insert(guest, json!({"mcpServers": entries}));
        }
    }
    Zeroizing::new(json!({"version": 1, "mcpServers": globals, "projects": projects}).to_string())
}

/// The folders with servers of their own.
fn folders<'a>(
    catalog: &'a Catalog,
    instance: InstanceId,
    shared: &[PathBuf],
) -> BTreeSet<&'a PathBuf> {
    catalog
        .offered(instance, None, shared)
        .into_iter()
        .filter_map(|server| match &server.scope {
            Scope::Local(folder) | Scope::Project(folder) => Some(folder),
            Scope::User | Scope::Manual | Scope::BuiltIn => None,
        })
        .collect()
}

/// What is registered for `folder`. Blocking.
fn servers_of<'a>(
    catalog: &'a Catalog,
    instance: InstanceId,
    shared: &[PathBuf],
    folder: &Path,
) -> Vec<&'a Server> {
    let project = project_folder(folder);
    let place = Place {
        cwd: folder,
        project: &project,
    };
    catalog
        .effective(instance, place, shared)
        .into_iter()
        .filter(|server| matches!(server.scope, Scope::Local(_) | Scope::Project(_)))
        .collect()
}

/// The names of what is, or will be, registered for each folder `cwd` is in, by its Linux path.
/// The `.mcp.json` Linux finds there is the one they are read from. Blocking.
pub(super) fn offered_above(
    catalog: &Catalog,
    instance: InstanceId,
    shared: &[PathBuf],
    cwd: &Path,
) -> BTreeMap<String, BTreeSet<String>> {
    folders(catalog, instance, shared)
        .into_iter()
        .filter(|folder| is_within(cwd, folder))
        .filter_map(|folder| {
            let names = servers_of(catalog, instance, shared, folder)
                .into_iter()
                .map(|server| server.name.clone())
                .collect();
            Some((cm_instance::guest_path(folder)?, names))
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registered {
    pub(super) registered: u32,
    pub(super) conflicts: u32,
    /// How the files it read were left: unchanged, the same registration has nothing to do.
    #[serde(default)]
    pub(super) files: Option<String>,
}

pub(super) async fn apply(launcher: &dyn Launcher, snapshot: &str) -> Result<Registered, String> {
    let applying = async {
        let GuestPipe { input, mut output } =
            launcher.launch(vec![MCP_REGISTRATION.to_owned()]).await?;
        input
            .send(ToGuest::Data(Bytes::copy_from_slice(snapshot.as_bytes())))
            .await
            .map_err(|_| "the MCP registration program ended early")?;
        input
            .send(ToGuest::Eof)
            .await
            .map_err(|_| "the MCP registration program ended early")?;
        drop(input);
        let mut reply = Vec::new();
        while let Some(chunk) = output.recv().await {
            if reply.len() + chunk.len() > MAX_REPLY {
                return Err("the MCP registration program said too much".to_owned());
            }
            reply.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&reply)
            .map_err(|_| "the MCP registration program did not confirm its result".to_owned())
    };
    tokio::time::timeout(WRITE_LIMIT, applying)
        .await
        .map_err(|_| "MCP registration took too long".to_owned())?
}
