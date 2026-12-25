//! `conversations.status`: each account's conversation sync as the settings page shows it
//! (`docs/conversation-sync.md` 〈使用者看到的樣子〉). Every account gets an answer: one that
//! cannot be asked in time, or whose projects cannot be counted, says so instead of failing the
//! others.

use std::sync::Arc;
use std::time::Duration;

use cm_instance::{ConversationMount, ConversationStatus, MigrationReport, MountProblemKind};
use cm_model::InstanceId;
use cm_proto::{
    ApiError, ConversationSyncProblem, ConversationSyncState, ConversationSyncStatus, InstanceState,
};
use futures::future::BoxFuture;

use super::projects::ProjectCounts;
use crate::daemon::Daemon;

/// How long one account may take to say what its view is like, and its projects to be counted.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub(super) ask: Duration,
    pub(super) count: Duration,
}

const LIMITS: Limits = Limits {
    ask: Duration::from_secs(4),
    count: Duration::from_secs(3),
};

/// One account, as far as the daemon knows without asking its Linux.
pub(super) struct Asked {
    pub(super) id: InstanceId,
    /// On for every account and for this one.
    pub(super) is_wanted: bool,
    pub(super) is_running: bool,
    /// What its Linux says; `None` when it cannot say.
    pub(super) report: BoxFuture<'static, Option<ConversationStatus>>,
}

/// `conversations.status`, in the order the accounts are stored.
pub(crate) async fn status(daemon: &Daemon) -> Result<Vec<ConversationSyncStatus>, ApiError> {
    let instances = daemon.store.call(|store| store.list_instances()).await?;
    let is_on_for_all = daemon.preferences.borrow().conversation_sync;
    let accounts = instances
        .into_iter()
        .map(|instance| {
            let handle = daemon.instances.get(instance.id);
            let is_running = handle.as_ref().is_some_and(|handle| {
                handle.with_status(|status| matches!(status.state, InstanceState::Running))
            });
            let account = handle.as_ref().and_then(|handle| handle.account()).cloned();
            Asked {
                id: instance.id,
                is_wanted: is_on_for_all && instance.syncs_conversations(),
                is_running,
                report: Box::pin(async move {
                    match account {
                        Some(account) => account.conversation_status().await,
                        None => None,
                    }
                }),
            }
        })
        .collect();
    Ok(answer(accounts, &daemon.conversation_projects, LIMITS).await)
}

pub(super) async fn answer(
    accounts: Vec<Asked>,
    counts: &Arc<ProjectCounts>,
    limits: Limits,
) -> Vec<ConversationSyncStatus> {
    let ids: Vec<InstanceId> = accounts.iter().map(|account| account.id).collect();
    counts.keep_only(&ids);
    futures::future::join_all(
        accounts
            .into_iter()
            .map(|account| answer_one(account, counts, limits)),
    )
    .await
}

async fn answer_one(
    account: Asked,
    counts: &Arc<ProjectCounts>,
    limits: Limits,
) -> ConversationSyncStatus {
    let id = account.id;
    if !account.is_wanted {
        return quiet(id, ConversationSyncState::Off);
    }
    if !account.is_running {
        return quiet(id, ConversationSyncState::Stopped);
    }
    let report = tokio::time::timeout(limits.ask, account.report)
        .await
        .ok()
        .flatten();
    let Some(report) = report else {
        return quiet(id, ConversationSyncState::Syncing);
    };
    match report.mount {
        ConversationMount::Mounted(layout) => {
            let projects = counts.get(id, layout, limits.count).await;
            let (problem, error) = report
                .migration
                .as_ref()
                .and_then(migration_problem)
                .unzip();
            ConversationSyncStatus {
                instance: id,
                state: ConversationSyncState::Syncing,
                projects,
                error,
                problem,
            }
        }
        ConversationMount::Failed(problem) => {
            let (problem, error) = match problem.kind {
                MountProblemKind::FolderUnavailable => (
                    ConversationSyncProblem::FolderUnavailable,
                    format!(
                        "The conversation folder on this computer can't be used, so this account \
                         uses only its own conversations for now: {}",
                        problem.detail
                    ),
                ),
                MountProblemKind::NotMounted => (
                    ConversationSyncProblem::NotMounted,
                    format!(
                        "The sandbox could not mount the shared conversations, so this account uses \
                         only its own conversations for now: {}",
                        problem.detail
                    ),
                ),
            };
            ConversationSyncStatus {
                instance: id,
                state: ConversationSyncState::Failed,
                projects: None,
                error: Some(error),
                problem: Some(problem),
            }
        }
        // Being applied right now.
        ConversationMount::Pending | ConversationMount::Off => {
            quiet(id, ConversationSyncState::Syncing)
        }
    }
}

fn quiet(instance: InstanceId, state: ConversationSyncState) -> ConversationSyncStatus {
    ConversationSyncStatus {
        instance,
        state,
        projects: None,
        error: None,
        problem: None,
    }
}

/// What to say about a move of Linux's own conversations that did not finish.
fn migration_problem(report: &MigrationReport) -> Option<(ConversationSyncProblem, String)> {
    if report.complete {
        return None;
    }
    const AGAIN: &str = "Claude Manager tries again the next time the sandbox starts.";
    let text = match (&report.error, report.failed) {
        (Some(error), _) => format!(
            "The conversations this account kept in its own sandbox were not moved in ({error}). \
             {AGAIN}"
        ),
        (None, 0) => format!(
            "Not all of the conversations this account kept in its own sandbox were moved in yet. \
             {AGAIN}"
        ),
        (None, 1) => format!(
            "1 item of the conversations this account kept in its own sandbox could not be moved \
             in. {AGAIN}"
        ),
        (None, failed) => format!(
            "{failed} items of the conversations this account kept in its own sandbox could not be \
             moved in. {AGAIN}"
        ),
    };
    Some((ConversationSyncProblem::MigrationIncomplete, text))
}

#[cfg(test)]
mod tests;
