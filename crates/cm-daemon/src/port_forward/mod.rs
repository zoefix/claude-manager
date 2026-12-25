//! Explicit inbound TCP forwarding over the account's existing SSH management channel.

pub(crate) mod archive;
mod handlers;
mod interfaces;
mod listener;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_proto::{ApiError, PortForward, PortForwardState, PortInterface};
use cm_store::PortForwardRecord;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::daemon::Daemon;

pub(crate) use handlers::{add, list, remove, update};

pub(crate) async fn interfaces() -> Result<Vec<PortInterface>, ApiError> {
    tokio::task::spawn_blocking(interfaces::list)
        .await
        .map_err(|_| ApiError::internal("cannot inspect network interfaces"))?
        .map_err(|_| ApiError::internal("cannot inspect network interfaces"))
}

#[derive(Debug, Clone)]
struct Status {
    state: PortForwardState,
    error: Option<String>,
}

type SharedStatus = Arc<Mutex<Status>>;

struct Worker {
    record: PortForwardRecord,
    cancel: CancellationToken,
    task: JoinHandle<()>,
    status: SharedStatus,
}

pub(crate) struct PortForwards {
    workers: tokio::sync::Mutex<BTreeMap<String, Worker>>,
    pub(crate) mutations: tokio::sync::Mutex<()>,
    connections: Arc<Semaphore>,
    /// Wakes the loop that keeps the listeners current, which rests while there are no rules.
    added: Arc<Notify>,
}

impl PortForwards {
    pub(crate) fn new() -> Self {
        Self {
            connections: Arc::new(Semaphore::new(128)),
            workers: tokio::sync::Mutex::default(),
            mutations: tokio::sync::Mutex::default(),
            added: Arc::new(Notify::new()),
        }
    }

    /// Rules may have been saved: the loop that keeps the listeners current looks again.
    pub(crate) fn rules_added(&self) {
        self.added.notify_one();
    }

    /// Starts and stops listeners to match the saved rules; whether there are any.
    async fn sync(&self, daemon: &Arc<Daemon>) -> Result<bool, ApiError> {
        let records = daemon.store.call(|store| store.port_forwards()).await?;
        let has_rules = !records.is_empty();
        let mut workers = self.workers.lock().await;
        let removed: Vec<_> = workers
            .iter()
            .filter(|(id, worker)| {
                worker.task.is_finished()
                    || !records
                        .iter()
                        .any(|record| &record.id == *id && record == &worker.record)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in removed {
            if let Some(worker) = workers.remove(&id) {
                stop(worker).await;
            }
        }
        for record in records {
            if workers.contains_key(&record.id) {
                continue;
            }
            let Some(handle) = daemon.instances.get(record.instance) else {
                continue;
            };
            let cancel = daemon.shutdown.child_token();
            let status = Arc::new(Mutex::new(Status {
                state: PortForwardState::Stopped,
                error: None,
            }));
            let task = tokio::spawn(listener::run(
                record.clone(),
                handle,
                Arc::clone(&status),
                cancel.clone(),
                Arc::clone(&self.connections),
            ));
            workers.insert(
                record.id.clone(),
                Worker {
                    record,
                    cancel,
                    task,
                    status,
                },
            );
        }
        Ok(has_rules)
    }

    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn listener_rules(&self) -> Vec<String> {
        self.workers.lock().await.keys().cloned().collect()
    }

    async fn status(&self, record: &PortForwardRecord) -> Status {
        let workers = self.workers.lock().await;
        workers.get(&record.id).map_or_else(
            || Status {
                state: if record.enabled {
                    PortForwardState::Stopped
                } else {
                    PortForwardState::Disabled
                },
                error: None,
            },
            |worker| {
                worker
                    .status
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
            },
        )
    }

    async fn listening(&self, id: &str) -> bool {
        self.workers.lock().await.get(id).is_some_and(|worker| {
            worker
                .status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .state
                == PortForwardState::Listening
        })
    }

    pub(crate) async fn shutdown(&self) {
        let workers = std::mem::take(&mut *self.workers.lock().await);
        for worker in workers.values() {
            worker.cancel.cancel();
        }
        futures::future::join_all(workers.into_values().map(stop)).await;
    }
}

async fn stop(worker: Worker) {
    worker.cancel.cancel();
    let mut task = worker.task;
    if tokio::time::timeout(Duration::from_secs(2), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
}

fn set_status(status: &SharedStatus, state: PortForwardState, error: Option<&str>) {
    *status
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Status {
        state,
        error: error.map(str::to_owned),
    };
}

async fn view(daemon: &Daemon, record: &PortForwardRecord) -> Result<PortForward, ApiError> {
    let id = record.instance;
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id.to_string()))?;
    let status = daemon.ports.status(record).await;
    Ok(PortForward {
        id: record.id.clone(),
        instance_id: record.instance,
        account_name: instance.name.to_string(),
        account_command: instance.command(),
        bind_address: record.bind_address.clone(),
        host_port: record.host_port,
        guest_port: record.guest_port,
        enabled: record.enabled,
        state: status.state,
        error: status.error,
    })
}

/// Every second while there are rules, listeners that ended start again and rules of accounts
/// that appeared get theirs; without rules it waits for one to be saved.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            if daemon.shutdown.is_cancelled() {
                return;
            }
            let has_rules = daemon.ports.sync(&daemon).await.unwrap_or_else(|error| {
                tracing::warn!(code = %error.code, "cannot refresh TCP forwarding rules");
                true
            });
            let shutdown = daemon.shutdown.clone();
            let added = Arc::clone(&daemon.ports.added);
            drop(daemon);
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(Duration::from_secs(1)), if has_rules => {},
                () = added.notified(), if !has_rules => {},
            }
        }
    });
}

impl Drop for PortForwards {
    fn drop(&mut self) {
        for worker in self.workers.get_mut().values() {
            worker.cancel.cancel();
            worker.task.abort();
        }
    }
}
