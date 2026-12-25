//! What the goals follow for as long as the daemon runs: at start, goals an earlier daemon ran
//! are idle (their programs ended with it) and goals that waited for a lead wait again; then
//! the accounts' sign-ins, and from time to time every run and every idle goal's news.

use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{ClaudeEngine, Event, InstanceState, StatusChanged, TeamMemberRef};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::pending::{self, Stood};
use super::run::{Command, idle, starting};
use super::{By, Leads, files, pictures};
use crate::codex::CodexAccounts;
use crate::crew::engine::account_codex;
use crate::daemon::Daemon;

impl Leads {
    /// Before anything else: what an earlier daemon's runs left is cleared, the goals the person
    /// stopped are held, and the goals' conversations are hidden.
    pub(super) async fn prepare(&self, daemon: &Arc<Daemon>) {
        for host in daemon.chat_hosts.team_hosts().await {
            daemon.chat_hosts.remove(&host).await;
        }
        let Some(loaded) = files::Loaded::of(&*self.core) else {
            tracing::warn!("the goals could not be read; what their conversations kept stays");
            self.owned.reload(daemon, &self.folder, None).await;
            return;
        };
        let (folder, old) = (self.folder.clone(), daemon.paths.data_dir().join("leads"));
        let loaded = tokio::task::spawn_blocking(move || {
            files::take_over(&old, &folder, &loaded.ids());
            files::keep_only(&folder, &loaded);
            for goal in pictures::goals(&folder) {
                pending::sweep(&folder, &goal);
            }
            let mut held = loaded.ids();
            held.retain(|goal| pending::read(&folder, goal).is_held);
            (loaded, held)
        })
        .await;
        if let Ok((loaded, held)) = loaded {
            // Later the person may have opened one, which would stop it again.
            for goal in &held {
                self.guard.hold(goal);
            }
            let goals = loaded.into_goals();
            self.owned.reload(daemon, &self.folder, Some(goals)).await;
        }
    }

    pub(super) fn follow(self: &Arc<Self>, daemon: &Arc<Daemon>) {
        let leads = Arc::clone(self);
        let shutdown = daemon.shutdown.child_token();
        let mut events = daemon.events.subscribe();
        let codex = Arc::clone(&daemon.codex);
        let mut codex_changes = codex.changes();
        tokio::spawn(async move {
            leads.go_on().await;
            // Looked over every tick however busy the events are.
            let mut ticked = Instant::now();
            loop {
                let tick = leads.timing().tick;
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => match event {
                        Ok(Event::InstanceStatus(change)) => leads.account_changed(&change),
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => leads.recheck_all(),
                        Err(RecvError::Closed) => return,
                    },
                    changed = codex_changes.recv() => match changed {
                        Ok(account) => leads.codex_changed(&*codex, account),
                        Err(RecvError::Lagged(_)) => leads.recheck_all(),
                        Err(RecvError::Closed) => return,
                    },
                    () = leads.look.notified() => leads.look_for_news().await,
                    () = tokio::time::sleep_until(ticked + tick) => {
                        ticked = Instant::now();
                        leads.recheck_all();
                        leads.look_for_news().await;
                    }
                }
            }
        });
    }

    fn account_changed(&self, change: &StatusChanged) {
        let status = &change.status;
        for choice in ClaudeEngine::ALL {
            let standing = crate::engines::standing::standing(
                status,
                cm_model::ClaudeEngineSetting::Auto,
                Some(choice),
            );
            let is_known = status.engines.is_some() || status.is_claude_code_signed_in();
            if is_known && standing.problem.is_none() {
                let key = (change.instance, Provider::Claude, standing.is_second);
                self.book.forget_signed_out(key);
            }
        }
        if status.state == InstanceState::Running {
            for goal in self.core.goals() {
                let account = goal.lead.as_ref().and_then(TeamMemberRef::account);
                if account == Some(change.instance) {
                    self.guard.unpark(&goal.id);
                }
            }
            self.look.notify_one();
        }
        self.recheck_all();
    }

    fn codex_changed(&self, codex: &dyn CodexAccounts, account: InstanceId) {
        if account_codex::known_problem(codex.status(account).as_ref()).is_none() {
            self.book
                .forget_signed_out((account, Provider::Codex, false));
        }
        self.recheck_all();
    }

    /// Goes on from how an earlier daemon left the goals.
    async fn go_on(&self) {
        for goal in self.core.goals() {
            let (folder, id) = (self.folder.clone(), goal.id.clone());
            let (has_first, kept) = tokio::task::spawn_blocking(move || {
                (
                    files::first(&folder, &id).is_some(),
                    pending::read(&folder, &id),
                )
            })
            .await
            .unwrap_or_default();
            self.tell_news_waits(&goal.id).await;
            if has_first || !kept.queued.is_empty() {
                self.tell_waiting(&goal.id, &[]).await;
            }
            // Opened meanwhile: its task says how it stands.
            if self.slot(&goal.id).is_some() {
                continue;
            }
            let waits = kept.stood == Some(Stood::Waiting)
                || (has_first && kept.stood != Some(Stood::Running));
            if waits && !goal.is_archived {
                // Without a reason a goal that waits says that the person stopped it.
                if !self.guard.is_held(&goal.id) {
                    self.update(&goal.id, starting()).await;
                }
                self.ensure_slot(&goal, None, By::Itself);
            } else if kept.stood.is_some() {
                self.change_pending(&goal.id, |pending| pending.stood = None)
                    .await;
                self.update(&goal.id, idle()).await;
            }
        }
        self.look_for_news().await;
    }

    pub(super) fn recheck_all(&self) {
        for slot in self.slots().values() {
            slot.send(Command::Recheck);
        }
    }

    /// Wakes the goals nothing runs whose news waits.
    async fn look_for_news(&self) {
        if self.core.is_paused() {
            return;
        }
        for goal in self.core.goals() {
            if self.slot(&goal.id).is_none() {
                self.wake(&goal).await;
            }
        }
    }
}
