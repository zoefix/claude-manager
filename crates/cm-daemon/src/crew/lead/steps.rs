//! What the core asks of the goals' conversations ([`LeadSteps`]).

use std::time::Duration;

use cm_proto::{ApiError, TeamMemberRef};
use futures::FutureExt;
use futures::future::BoxFuture;
use tokio::sync::oneshot;

use super::pending::{self, Anew, Queued, Said};
use super::pick::Lead;
use super::run::Command;
use super::{By, Leads, goal_not_found, lock};
use super::{files, notes};
use crate::crew::goals::pilot_of;
use crate::crew::lead_port::{LeadGoal, LeadHandover, LeadSteps};
use crate::crew::words;
use crate::team::live::images::Image;

/// How long starting and opening a goal wait for a lead to be chosen.
const SETTLE_WAIT: Duration = Duration::from_secs(20);
const END_WAIT: Duration = Duration::from_secs(30);
/// Keys of the person's messages remembered at once.
const MAX_SAID: usize = 512;
const INTERRUPT_WAIT: Duration = Duration::from_secs(5);

fn full() -> ApiError {
    ApiError::invalid_request("too much waits for the goal's pilot")
        .with_param("reason", "queue_full")
}

impl Leads {
    fn known(&self, goal: &str) -> Result<LeadGoal, ApiError> {
        self.core.goal(goal).ok_or_else(|| goal_not_found(goal))
    }

    /// Keeps the person's message before anything else: whatever becomes of the lead, it goes in
    /// once. False when it was kept before, by its key, which counts only once it is kept.
    async fn keep_said(
        &self,
        goal: &str,
        key: String,
        text: String,
        images: Vec<Image>,
    ) -> Result<bool, ApiError> {
        let _writing = self.writing.lock().await;
        let said = (goal.to_owned(), key.clone());
        if lock(&self.said).contains(&said) {
            return Ok(false);
        }
        let (folder, id) = (self.folder.clone(), goal.to_owned());
        let failed = "could not keep the message";
        let kept = tokio::task::spawn_blocking(move || {
            pending::say(&folder, &id, Queued::new(key, text), &images)
        })
        .await
        .map_err(|error| crate::errors::internal(failed, &error))?
        .map_err(|error| crate::errors::internal(failed, &error))?;
        if kept == Said::Full {
            return Err(full());
        }
        let mut known = lock(&self.said);
        known.push_back(said);
        while known.len() > MAX_SAID {
            known.pop_front();
        }
        Ok(kept == Said::Kept)
    }

    /// Opened, a goal that waits for its conversation's record has it tried again.
    fn try_record_again(&self, goal: &str) {
        if let Some(slot) = self.slot(goal) {
            slot.ask_for_record();
        }
    }

    /// Makes sure the goal's task runs, and waits until it decided who runs it.
    async fn settle(&self, goal: &LeadGoal) {
        self.settle_for(goal, By::Person).await;
    }

    async fn settle_for(&self, goal: &LeadGoal, by: By) {
        let (reply, settled) = oneshot::channel();
        self.ensure_slot(goal, Some(reply), by);
        let _ = tokio::time::timeout(SETTLE_WAIT, settled).await;
    }

    /// News waits for `goal`, which nothing runs: it is taken up for it.
    pub(super) async fn wake(&self, goal: &LeadGoal) {
        if goal.is_archived || self.core.is_paused() {
            return;
        }
        if self.guard.is_held(&goal.id) {
            self.tell_news_waits(&goal.id).await;
            return;
        }
        let Some(news) = self.core.news_now(&goal.id, false) else {
            return;
        };
        let now = tokio::time::Instant::now();
        if !news.wakes || !self.guard.wakes(&goal.id, &news.ids, now) {
            return;
        }
        tracing::info!(
            goal = goal.id,
            news = news.ids.len(),
            "news of a goal's tasks wakes its conversation"
        );
        self.ensure_slot(goal, None, By::Itself);
    }
}

impl LeadSteps for Leads {
    // Nothing here asks the core back: it may be in the middle of what it says.
    fn news(&self, goal: &str) {
        match self.slot(goal) {
            Some(slot) => {
                slot.send(Command::News);
            }
            None => self.look.notify_one(),
        }
    }

    fn start<'a>(
        &'a self,
        goal: &'a str,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        async move {
            let goal = self.known(goal)?;
            let (folder, id) = (self.folder.clone(), goal.id.clone());
            let failed = "could not keep the first message";
            let is_kept = {
                let _writing = self.writing.lock().await;
                tokio::task::spawn_blocking(move || pending::begin(&folder, &id, &text, &pictures))
                    .await
                    .map_err(|error| crate::errors::internal(failed, &error))?
                    .map_err(|error| crate::errors::internal(failed, &error))?
            };
            if !is_kept {
                return Err(full());
            }
            tracing::info!(project = goal.project, goal = goal.id, "a goal starts");
            self.settle(&goal).await;
            Ok(())
        }
        .boxed()
    }

    fn open<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        async move {
            let goal = self.known(goal)?;
            // An archived goal is only read.
            if !goal.is_archived {
                for lead in self.core.leads(&goal.project).iter().filter_map(Lead::of) {
                    self.book.forget_unavailable(&lead.worker());
                }
                self.let_news(&goal.id).await;
                self.try_record_again(&goal.id);
                self.settle(&goal).await;
            }
            Ok(())
        }
        .boxed()
    }

    fn open_for_plugin<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        async move {
            let goal = self.known(goal)?;
            if goal.is_archived {
                return Ok(());
            }
            if self.guard.is_held(&goal.id) {
                return Err(crate::crew::asker::only_the_persons(
                    "opens a goal they stopped again: its news waits for them",
                ));
            }
            for lead in self.core.leads(&goal.project).iter().filter_map(Lead::of) {
                self.book.forget_unavailable(&lead.worker());
            }
            self.try_record_again(&goal.id);
            self.settle_for(&goal, By::Itself).await;
            Ok(())
        }
        .boxed()
    }

    fn open_anew<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        async move {
            let known = self.known(goal)?;
            // A goal with no conversation yet has nothing to leave.
            if !known.is_archived && known.session.is_some() {
                self.change_pending(&known.id, |pending| pending.anew = Some(Anew::Asked))
                    .await;
                if let Some(slot) = self.slot(&known.id) {
                    slot.send(Command::Anew);
                }
            }
            self.open(goal).await
        }
        .boxed()
    }

    fn say<'a>(
        &'a self,
        goal: &'a str,
        key: String,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        async move {
            let goal = self.known(goal)?;
            if goal.is_archived {
                return Err(ApiError::invalid_request("the goal is archived")
                    .with_param("reason", "archived"));
            }
            let is_empty = text.trim().is_empty() && pictures.is_empty();
            if is_empty || text.len() > cm_proto::MAX_GOAL_TEXT_BYTES {
                return Err(ApiError::invalid_request(
                    "the message is empty or too long",
                ));
            }
            let cards = self.core.leads(&goal.project);
            let lead = pilot_of(&cards, goal.lead.as_ref(), goal.wanted.as_deref());
            words::no_command(&text, lead)?;
            if !self.keep_said(&goal.id, key, text, pictures).await? {
                return Ok(());
            }
            self.let_news(&goal.id).await;
            let is_run = self
                .slot(&goal.id)
                .is_some_and(|slot| slot.running().is_some());
            if !is_run {
                self.tell_waiting(&goal.id, &[]).await;
            }
            self.ensure_slot(&goal, None, By::Person);
            Ok(())
        }
        .boxed()
    }

    fn acted(&self, goal: &str) {
        let Some(leads) = self.me.upgrade() else {
            return;
        };
        let goal = goal.to_owned();
        tokio::spawn(async move {
            leads.let_news(&goal).await;
            leads.news(&goal);
        });
    }

    fn interrupt<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()> {
        async move {
            self.hold_news(goal).await;
            let Some(slot) = self.slot(goal) else {
                return;
            };
            let (reply, interrupted) = oneshot::channel();
            if slot.send(Command::Interrupt(reply)) {
                let _ = tokio::time::timeout(INTERRUPT_WAIT, interrupted).await;
            }
        }
        .boxed()
    }

    fn archive(&self, goal: &str) {
        if let Some(slot) = self.slot(goal) {
            slot.send(Command::Archive);
        }
    }

    fn end<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()> {
        async move {
            if let Some(slot) = self.slot(goal) {
                let (reply, ended) = oneshot::channel();
                if slot.send(Command::End(reply)) {
                    let _ = tokio::time::timeout(END_WAIT, ended).await;
                }
                let _ = tokio::time::timeout(END_WAIT, slot.done.cancelled()).await;
            }
            // Its conversations stay with the account that ran them last and show again.
            self.guard.reset(goal);
            self.guard.release(goal);
            lock(&self.told_news).remove(goal);
            if let Some(daemon) = self.daemon.upgrade() {
                self.owned.forget(&daemon, goal);
            }
            let (folder, id) = (self.folder.clone(), goal.to_owned());
            let _ = tokio::task::spawn_blocking(move || files::forget_all(&folder, &id)).await;
        }
        .boxed()
    }

    fn recheck(&self) {
        self.recheck_all();
        self.look.notify_one();
    }

    fn try_again(&self, worker: &TeamMemberRef) {
        self.book.forget_unavailable(worker);
        self.recheck();
    }

    fn leading(&self, worker: &TeamMemberRef) -> Vec<String> {
        self.led_by(worker)
    }

    fn handover<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, LeadHandover> {
        async move {
            let planned = self.slot(goal).and_then(|slot| lock(&slot.planned).clone());
            let (folder, id) = (self.folder.clone(), goal.to_owned());
            let notes = tokio::task::spawn_blocking(move || notes::read(&folder, &id))
                .await
                .unwrap_or_default();
            LeadHandover { notes, planned }
        }
        .boxed()
    }
}
