//! Gathering what a report could carry: the daemon's own summaries, then this computer's logs
//! and crash reports, each cleaned into a folder of its own. Nothing leaves the computer here.

use std::path::Path;

use cm_model::redact::{LOG_LINE_CHARS, REPORT_LINE_CHARS, Scrubber};
use cm_proto::{ApiError, FeedbackItemKind};
use serde_json::{Value, json};

use super::collect::{self, Account};
use super::stage::{self, Cleaners, Staged};
use super::{desktop_frames, known, system};
use crate::daemon::Daemon;

/// Collects, cleans and copies everything into `dir/files`, with `summary` (and the latest
/// 桌面版 smoothness lines) as `diagnostics.txt`. On failure nothing is left in `dir`.
pub(super) async fn gather(
    daemon: &Daemon,
    summary: String,
    dir: &Path,
) -> Result<Vec<Staged>, ApiError> {
    let known = known::gather(daemon).await;
    let instances = super::accounts(daemon).await?;
    let (checks, disks) = tokio::join!(
        crate::doctor::run(daemon),
        system::disks(daemon, &instances)
    );
    let mut checks = checks.unwrap_or_default();
    for check in &mut checks {
        // What people call their accounts stays out, as in `system.json`.
        check.params.remove("accounts");
    }
    let os = tokio::task::spawn_blocking(cm_platform::os_version)
        .await
        .unwrap_or_default();
    let mut system = system::describe(daemon, &instances, &disks, &os);
    if let Some(setup) = system::windows_setup().await {
        system["windowsSetup"] = setup;
    }
    // Warn-only seed checks of 0.1.47 (docs/vm.md): how often each found a difference.
    let seed_checks = cm_vm::seed::cloud_init_findings();
    if !seed_checks.is_empty() {
        system["seedCloudInitWarnings"] = seed_checks
            .into_iter()
            .map(|(check, count)| json!({ "check": check, "count": count }))
            .collect();
    }
    let files = daemon.open_files.report().await;
    let accounts: Vec<Account> = instances
        .iter()
        .zip(disks)
        .map(|(instance, disk)| Account {
            id: instance.id,
            command: instance.command(),
            linux: disk.folder,
        })
        .collect();
    let paths = daemon.paths.clone();
    let home = daemon.shortcuts.home().to_owned();
    let staged = {
        let dir = dir.to_owned();
        tokio::task::spawn_blocking(move || {
            let cleaners = Cleaners {
                logs: Scrubber::new(&known, LOG_LINE_CHARS),
                reports: Scrubber::new(&known, REPORT_LINE_CHARS),
            };
            let now = std::time::SystemTime::now();
            let summary = desktop_frames::with_recent(summary, paths.log_dir(), now);
            let mut generated = vec![
                ("diagnostics.txt", FeedbackItemKind::Summary, summary),
                ("system.json", FeedbackItemKind::System, pretty(&system)),
            ];
            if let Some(files) = files {
                generated.push((
                    "system-files.json",
                    FeedbackItemKind::SystemFiles,
                    pretty(&files),
                ));
            }
            generated.push((
                "doctor.json",
                FeedbackItemKind::Doctor,
                pretty(&json!(checks)),
            ));
            let sources = collect::sources(&paths, &home, &accounts, now);
            stage_all(&dir, &cleaners, generated, &sources)
        })
        .await
        .map_err(|_| ApiError::internal("gathering the report's files did not finish"))?
    };
    if staged.is_err() {
        super::remove_dir_later(dir.to_owned()).await;
    }
    staged
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default() + "\n"
}

/// Makes `dir` (and its parent) private to this user. Blocking.
pub(super) fn make_dir(dir: &Path) -> Result<(), ApiError> {
    // The drafts' own folder first: on Windows only the last level is made private.
    if let Some(root) = dir.parent() {
        cm_platform::create_private_dir(root)
            .map_err(|_| ApiError::internal("the report's folder could not be made"))?;
    }
    cm_platform::create_private_dir(dir)
        .map_err(|_| ApiError::internal("the report's folder could not be made"))
}

/// Blocking.
fn stage_all(
    dir: &Path,
    cleaners: &Cleaners,
    generated: Vec<(&str, FeedbackItemKind, String)>,
    sources: &[collect::Source],
) -> Result<Vec<Staged>, ApiError> {
    make_dir(dir)?;
    let files = dir.join("files");
    let mut staged = Vec::new();
    for (name, kind, text) in generated {
        if text.trim().is_empty() {
            continue;
        }
        let item = stage::generated(&files, name, kind, &text, &cleaners.logs)
            .map_err(|_| ApiError::internal("the report's files could not be written"))?;
        staged.push(item);
    }
    for source in sources {
        match stage::source(&files, source, cleaners) {
            Ok(Some(item)) => staged.push(item),
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(%error, kind = ?source.kind, "a file was left out of a report");
            }
        }
    }
    Ok(staged)
}
