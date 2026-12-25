pub(crate) mod cleanup;
mod diagnostic;
mod files;
pub(crate) mod leftovers;
mod refusal;
mod space;
mod vocabulary;
mod worker;

pub use leftovers::clear_worker_leftovers;
pub use refusal::export_found_damaged_disk;
pub use space::export_space_needed;

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// The isolated worker's two long passes over the Linux files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportPhase {
    /// Copying the files into fresh file systems.
    Copy,
    /// Comparing every copied file with its original.
    Check,
}

/// Told how far the worker got: the pass, then bytes done of the pass's total.
pub type ExportProgress = Arc<dyn Fn(ExportPhase, u64, u64) + Send + Sync>;

/// What the worker read in the stopped Linux before it copies anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFound<'a> {
    /// Who Claude Code is signed in as (the address, if any), in each of its places.
    ClaudeSignIn(Option<&'a str>),
    /// How many folders of `codex --worktree` hold files, which the copy leaves out; never 0.
    CodexWorktrees(u32),
}

/// Asked of each thing found whether the copy may be made; nothing is copied before it answers.
pub type ExportGate<'a> = &'a (dyn Fn(ExportFound<'_>) -> bool + Send + Sync);

#[derive(Debug)]
pub struct ExportedDisk {
    pub path: PathBuf,
    pub report: serde_json::Value,
    /// The Claude address the copied Linux is signed in with, as the worker read it.
    pub claude_email: Option<String>,
}

#[derive(Deserialize)]
struct Proof {
    schema: u32,
    complete: bool,
    #[serde(rename = "sourceReadOnly")]
    source_read_only: bool,
    #[serde(rename = "historyExcluded")]
    history_excluded: bool,
    #[serde(rename = "freshFilesystems")]
    fresh_filesystems: bool,
    #[serde(rename = "partitionIdentityPreserved")]
    partition_identity_preserved: bool,
    #[serde(rename = "journalReplayed", default)]
    journal_replayed: bool,
}

pub(crate) async fn run(
    inner: Arc<Inner>,
    workspace: PathBuf,
    cancel: &CancellationToken,
    progress: Option<ExportProgress>,
    gate: ExportGate<'_>,
) -> Result<ExportedDisk> {
    let _lifecycle = inner.lifecycle.lock().await;
    if !inner.state.borrow().is_startable() || inner.machine.lock().is_some() {
        return diagnostic::at(
            "source-state",
            Err(InstanceError::Busy(
                "stop Linux before exporting its environment",
            )),
        );
    }
    let copy_inner = Arc::clone(&inner);
    let plan = tokio::task::spawn_blocking(move || files::prepare(&copy_inner, workspace))
        .await
        .map_err(InstanceError::join("preparing the isolated export worker"))?;
    let mut plan = diagnostic::at("prepare-worker", plan)?;
    let copied = diagnostic::at(
        "copy-worker",
        worker::copy(&inner, &plan, cancel, progress, gate).await,
    )
    // Asked before the worker's disk is removed, which would hide a disk that filled up.
    .map_err(|error| match error {
        InstanceError::CopyRestricted
        | InstanceError::CodexWorktreesLeftOut(_)
        | InstanceError::CodexSignInInKeyring => error,
        error if cancel.is_cancelled() || export_found_damaged_disk(&error) => error,
        error => plan.room.after_failure(error),
    });
    plan.worker.finish().await;
    let (output, claude_email) = copied?;
    let proof: Proof =
        serde_json::from_slice(&output).map_err(|_| failed("invalid disk exclusion proof"))?;
    if proof.schema != 1
        || !proof.complete
        || !proof.source_read_only
        || !proof.history_excluded
        || !proof.fresh_filesystems
        || !proof.partition_identity_preserved
    {
        return Err(failed("incomplete disk exclusion proof"));
    }
    plan.source.verify()?;
    plan.verify_output()?;
    if proof.journal_replayed {
        tracing::info!(
            "Linux had not closed its disk; the copy was read with the journal replayed into a private view"
        );
    }
    let metadata = std::fs::symlink_metadata(&plan.output)
        .map_err(InstanceError::io("checking the exported disk"))?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() != plan.source.size
    {
        return Err(failed("unexpected exported disk"));
    }
    let report =
        serde_json::from_slice(&output).map_err(|_| failed("invalid disk exclusion report"))?;
    Ok(ExportedDisk {
        path: plan.output.clone(),
        report,
        claude_email,
    })
}

fn failed(detail: &'static str) -> InstanceError {
    tracing::warn!(reason = detail, "account environment export refused");
    InstanceError::GuestCommand {
        action: "excluding conversations from the exported disk",
        detail: detail.to_owned(),
    }
}
