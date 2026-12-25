//! Conversations the daemon runs itself (`docs/daemon-chat/stage2.md`): the chat service that
//! the local `chat.*` methods and, later, the phones' remote API call, over the runners that
//! run each chat host's conversation: one runner per host owns the engine's conversation and
//! opens the host's bridge and `claude` itself, reached through a [`handle::RunnerHandle`].
//!
//! [`ChatService`] is the in-process interface: opening a conversation as a viewer, the list and
//! the history, images and files for messages, starting, commands, the desktop's own state and
//! questions for the bridge, and a broadcast of what changed. It knows nothing of IPC:
//! [`handlers`] and [`stream`] are the local protocol's side of it.

mod answered;
mod archive;
mod ask;
pub(crate) mod by_provider;
pub(crate) mod claims;
pub(crate) mod codex;
mod commands;
pub(crate) mod current;
mod desktop;
mod earlier_texts;
mod effects;
pub(crate) mod engines;
mod feed;
mod files;
mod follow;
mod glance;
mod guest;
pub(crate) mod handle;
pub(crate) mod handlers;
mod hidden;
mod history;
mod images;
mod kept_messages;
mod keys;
pub(crate) mod known_controls;
mod known_recall;
mod last_line;
pub(crate) mod launch;
pub(crate) mod limit_over;
mod linux_record;
mod list;
mod monitor;
mod opening;
mod owners;
mod paging;
pub(crate) mod persist;
mod phone_acts;
mod phone_branch;
pub(crate) mod phone_fit;
mod phone_hosts;
pub(crate) use phone_hosts::is_from_phone;
mod phone_ids;
mod phone_reads;
pub(crate) use phone_reads::DesktopChanges;
mod phone_terminal;
pub(crate) mod plugin_chats;
pub(crate) mod plugin_tier;
pub(crate) use phone_terminal::TerminalHost;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod probe;
mod prompt_history;
mod provider;
mod queue;
mod record_lookup;
pub(crate) mod record_size;
pub(crate) mod recovery;
mod refusals;
mod resume;
mod runner;
pub(crate) mod runners;
mod running_tasks;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod scripted;
mod service;
pub(crate) mod session_owner;
mod start;
pub(crate) mod stream;
mod sub_sessions;
mod supervisor;
mod take_up;
mod team_chats;
mod viewers;
mod worktree;
mod worktree_paths;
mod worktree_start;

pub(crate) use archive::{Archive, DaemonArchive};
#[cfg(all(test, feature = "fake", unix))]
pub(crate) use archive::{Location, RecentPage, RecordPlace};
pub(crate) use glance::Glance;
pub(crate) use hidden::Left;
#[cfg(all(test, feature = "fake", unix))]
pub(crate) use owners::Sharing;
#[cfg(test)]
pub(crate) use phone_acts::open_at;
pub(crate) use phone_acts::phone_worktree;
pub(crate) use phone_branch::{BranchWay, Branched, BranchedDraft, PhoneBranch};
pub(crate) use queue::ChatPush as ViewerPush;
pub use record_lookup::Records;
pub(crate) use record_lookup::{
    KeptRecord, Sight, has_record_here, records_in, records_of, says_gone, sight,
};
pub(crate) use runners::WorktreeLaunch;
pub(crate) use service::{ChatChange, ChatService, Live, Surroundings, Watch};
pub(crate) use take_up::{ModeFor, PhoneTakeUp, TakenUp};
pub(crate) use team_chats::{OwnedStart, TeamStart};
pub(crate) use viewers::Viewer;
pub(crate) use worktree_paths::guest_folder;

use cm_proto::ApiError;

/// `invalid_request` with the contract's `reason: unsupported`.
pub(crate) fn unsupported() -> ApiError {
    ApiError::invalid_request("the daemon does not run this conversation")
        .with_param("reason", "unsupported")
}

/// Tells clients what changed, and looks the service over now and then, for as long as the
/// daemon runs.
pub(crate) fn follow(
    service: &std::sync::Arc<ChatService>,
    events: crate::events::EventBus,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let task_events = events.clone();
    let mut changes = service.subscribe();
    let stop = shutdown.clone();
    tokio::spawn(async move {
        loop {
            let change = tokio::select! {
                () = stop.cancelled() => return,
                change = changes.recv() => change,
            };
            match change {
                Ok(ChatChange::Listed(entry)) => events.publish(cm_proto::Event::ChatListChanged(
                    Box::new(cm_proto::chat::ChatListChanged { entry: *entry }),
                )),
                Ok(ChatChange::Gone(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "list changes were dropped");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let mut tasks = service.subscribe_tasks();
    let stop = shutdown.clone();
    let lagged = std::sync::Arc::downgrade(service);
    tokio::spawn(async move {
        let mut told = running_tasks::Told::default();
        loop {
            let change = tokio::select! {
                () = stop.cancelled() => return,
                change = tasks.recv() => change,
            };
            match change {
                Ok(change) => {
                    told.saw(&change);
                    task_events.publish(cm_proto::Event::ChatTasks(Box::new(change)));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    // The app keeps what it was told: every list again, as it is now.
                    tracing::warn!(
                        skipped,
                        "running task changes were dropped; telling them all again"
                    );
                    let Some(service) = lagged.upgrade() else {
                        return;
                    };
                    for change in told.resync(service.all_running_tasks()) {
                        task_events.publish(cm_proto::Event::ChatTasks(Box::new(change)));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let service = std::sync::Arc::downgrade(service);
    tokio::spawn(async move {
        loop {
            let Some(every) = service.upgrade().map(|service| service.tick()) else {
                return;
            };
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
            let Some(service) = service.upgrade() else {
                return;
            };
            service.sweep(tokio::time::Instant::now());
        }
    });
}

#[cfg(all(test, feature = "fake", unix))]
mod provider_start_tests;
