//! The account and project folder the played conversations run in, made once the member is
//! signed in (the server hears of every new account first) and only when there is no account
//! yet: a restarted daemon finds them in its store. The proxy is never dialed; the simulated
//! runtime only needs the account to have one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{AddFolder, ApiError, NewInstance, NewProxy, ResourcesPatch};

use crate::daemon::Daemon;
use crate::errors::internal;
use crate::handlers::{folders, instances, proxies};

pub(super) const ACCOUNT: &str = "Work";
const PROXY: &str = "Fake proxy";
/// Inside the control folder, so that it goes with it.
pub(super) const PROJECT: &str = "project";
const AGAIN: Duration = Duration::from_secs(1);
const TRIES: u32 = 30;

/// Makes them in the background as soon as the member is signed in. `is_recorded`: the played
/// conversations leave Claude Code's records, which the account then reads here.
pub(super) fn follow(daemon: &Arc<Daemon>, folder: &Path, is_recorded: bool) {
    let folder = folder.to_owned();
    let stopping = daemon.closing.clone();
    let changes = daemon.auth.watch_changes();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut changes = changes;
        let mut failures = 0;
        loop {
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            if daemon.auth.is_signed_in() {
                match ensure(&daemon, &folder, is_recorded).await {
                    Ok(()) => return,
                    Err(error) => {
                        failures += 1;
                        tracing::warn!(code = %error.code, "could not make the played conversations' account yet");
                        if failures >= TRIES {
                            return;
                        }
                    }
                }
            }
            drop(daemon);
            let changed = async {
                match changes.as_mut() {
                    Some(changes) => {
                        let _ = changes.changed().await;
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = stopping.cancelled() => return,
                () = changed => {}
                () = tokio::time::sleep(AGAIN) => {}
            }
        }
    });
}

async fn ensure(daemon: &Daemon, folder: &Path, is_recorded: bool) -> Result<(), ApiError> {
    if !instances::list(daemon).await?.is_empty() {
        return Ok(());
    }
    let project = project(folder)?;
    let proxy = match proxies::list(daemon)
        .await?
        .into_iter()
        .find(|proxy| proxy.name.as_str() == PROXY)
    {
        Some(proxy) => proxy,
        None => {
            proxies::create(
                daemon,
                NewProxy {
                    name: PROXY.to_owned(),
                    host: "127.0.0.1".to_owned(),
                    port: 1080,
                    credentials: None,
                    link: None,
                    front: None,
                },
            )
            .await?
        }
    };
    let account = instances::create(
        daemon,
        NewInstance {
            name: ACCOUNT.to_owned(),
            proxy_id: Some(proxy.id),
            color: None,
            timezone: Some("Asia/Taipei".to_owned()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: true,
            sync_host_sessions: is_recorded,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        },
    )
    .await?;
    folders::add(
        daemon,
        AddFolder {
            path: project.to_string_lossy().into_owned(),
            instances: vec![account.instance.id.to_string()],
            replace: false,
        },
        folders::Sharer::Person,
    )
    .await?;
    tracing::info!("made the played conversations' account and project folder");
    Ok(())
}

fn project(folder: &Path) -> Result<PathBuf, ApiError> {
    let project = folder.join(PROJECT);
    std::fs::create_dir_all(&project)
        .map_err(|error| internal("could not make the project folder", &error))?;
    Ok(project)
}
