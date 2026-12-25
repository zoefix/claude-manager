//! What the runtime of an account keeps about its Codex: whether it is to have one, how far the
//! installation is, and whose turn it is to change something about it in Linux.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::{Mutex, MutexGuard, watch};

use super::{CodexInstall, VERSION};
use crate::error::{InstanceError, Result};

pub(crate) struct Codex {
    is_wanted: watch::Sender<bool>,
    install: watch::Sender<CodexInstall>,
    /// The boot (`Machine::generation`) that `install` is about.
    boot: AtomicU64,
    /// Goes up whenever somebody wants it looked at again now.
    asked: watch::Sender<u64>,
    /// Goes up when what a running service started with may be out of date.
    outdated: watch::Sender<u64>,
    /// Held by whoever changes it in Linux.
    turn: Arc<Mutex<()>>,
    /// Held while a release comes in, which does not need `turn` as long as another is in use.
    delivery: Arc<Mutex<()>>,
}

impl Codex {
    pub(crate) fn new(is_wanted: bool) -> Self {
        Self {
            is_wanted: watch::Sender::new(is_wanted),
            install: watch::Sender::new(CodexInstall::Waiting),
            boot: AtomicU64::new(0),
            asked: watch::Sender::new(0),
            outdated: watch::Sender::new(0),
            turn: Arc::default(),
            delivery: Arc::default(),
        }
    }

    pub(crate) fn install(&self) -> watch::Receiver<CodexInstall> {
        self.install.subscribe()
    }

    /// Whether the release this app goes with is the one in use, as far as is known here.
    pub(super) fn is_up_to_date(&self) -> bool {
        matches!(&*self.install.borrow(), CodexInstall::Ready { version } if version == VERSION)
    }

    pub(crate) fn want(&self) {
        // First: whoever starts because it is wanted now need not look twice.
        self.ask_again();
        self.is_wanted.send_replace(true);
    }

    /// Linux's language may be another one now, which a running service does not hear of.
    pub(crate) fn environment_changed(&self) {
        self.outdated.send_modify(|count| *count += 1);
    }

    /// A new release waits beside the one in use.
    pub(super) fn has_delivery(&self) {
        self.outdated.send_modify(|count| *count += 1);
    }

    pub(super) fn give_up(&self) {
        self.is_wanted.send_replace(false);
    }

    pub(super) fn ask_again(&self) {
        self.asked.send_modify(|count| *count += 1);
    }

    pub(super) fn wanted(&self) -> watch::Receiver<bool> {
        self.is_wanted.subscribe()
    }

    pub(super) fn asked(&self) -> watch::Receiver<u64> {
        self.asked.subscribe()
    }

    pub(super) fn outdated(&self) -> watch::Receiver<u64> {
        self.outdated.subscribe()
    }

    /// How far it is in the boot `generation`; a boot that is over has no say any more. A
    /// failure is always news: whoever asked for another try has to hear that it ended as the
    /// last one did.
    pub(super) fn publish(&self, generation: u64, install: CodexInstall) {
        self.install.send_if_modified(|current| {
            let latest = self.boot.fetch_max(generation, Ordering::AcqRel);
            let is_failure = matches!(install, CodexInstall::Failed { .. });
            let is_news = generation >= latest && (is_failure || *current != install);
            if is_news {
                *current = install;
            }
            is_news
        });
    }

    pub(super) async fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().await
    }

    /// Whoever holds this knows that no release comes in meanwhile.
    pub(super) fn delivery(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.delivery)
    }

    /// `work` once nobody else changes it, and to its end even when whoever asked gives up: a
    /// script that still runs in Linux would meet the next one.
    pub(super) async fn in_turn<T>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
    {
        let turn = Arc::clone(&self.turn);
        tokio::spawn(async move {
            let _turn = turn.lock_owned().await;
            work.await
        })
        .await
        .map_err(InstanceError::join("looking after Codex"))?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_boot_that_is_over_has_no_say() {
        let codex = Codex::new(true);
        let ready = CodexInstall::Ready {
            version: "1.2.3".into(),
        };
        codex.publish(1, CodexInstall::Installing { percent: Some(3) });
        codex.publish(2, ready.clone());
        codex.publish(1, CodexInstall::Waiting);
        assert_eq!(*codex.install().borrow(), ready);
        codex.publish(2, CodexInstall::Waiting);
        assert_eq!(*codex.install().borrow(), CodexInstall::Waiting);
    }

    #[test]
    fn a_failure_is_told_even_when_it_is_the_same_again() {
        let codex = Codex::new(true);
        let failed = CodexInstall::Failed {
            detail: "offline".into(),
        };
        codex.publish(1, failed.clone());
        let mut install = codex.install();
        assert!(!install.has_changed().unwrap());
        codex.publish(1, failed);
        assert!(install.has_changed().unwrap());

        codex.publish(1, CodexInstall::Waiting);
        install.borrow_and_update();
        codex.publish(1, CodexInstall::Waiting);
        assert!(!install.has_changed().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn work_goes_on_without_whoever_asked_and_keeps_others_waiting() {
        let codex = Arc::new(Codex::new(true));
        let is_done = Arc::new(AtomicBool::new(false));
        let gives_up = {
            let codex = Arc::clone(&codex);
            let is_done = Arc::clone(&is_done);
            tokio::spawn(async move {
                let work = async move {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    is_done.store(true, Ordering::Release);
                    Ok(())
                };
                codex.in_turn(work).await
            })
        };
        tokio::time::sleep(Duration::from_secs(1)).await;
        gives_up.abort();
        let was_done = codex
            .in_turn(async move { Ok(is_done.load(Ordering::Acquire)) })
            .await;
        assert!(was_done.unwrap());
    }
}
