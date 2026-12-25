//! What a conversation leaves at work in the account's Codex. The server goes on with it though
//! every relay broke, and once the conversation is let go nobody sees that any more. So a last
//! runner takes it up for as long as it takes to stop that, in a host of its own: the one the
//! conversation had may have ended, and opens nothing then.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use super::runner::CodexRunner;
use super::spawn::spawn;
use crate::chat::handle::RunnerStart;
use crate::chat::recovery::Recovery;
use crate::chat::runner::Generation;
use crate::chat::runner::config::{LaunchStart, RunnerConfig};

/// How long that may take, the way to the server included. The window that let the conversation
/// go does not wait for all of it.
const ASIDE_WAIT: Duration = Duration::from_secs(30);

impl CodexRunner {
    /// Whether the server may go on with what the conversation ran, while no relay of it is there:
    /// not where it was never given a message, nor once its account stops.
    pub(super) fn may_run_on(&self) -> bool {
        let waiting = self.conversation.waiting();
        let is_begun = self.conversation.has_run() || waiting.iter().any(|one| one.is_handed);
        is_begun && !self.is_stand_in && !self.is_account_told && self.host.is_steady()
    }

    /// Stops what the server goes on with, if it does, of a conversation that is let go for good.
    pub(super) async fn stop_what_is_left(&mut self) {
        let may_run = if self.conversation.is_ended() {
            self.leaves_running
        } else {
            self.may_run_on()
        };
        self.leaves_running = false;
        // With its Linux the server is gone too, and what it ran.
        if !may_run || self.gives_way || !self.accounts.is_up(self.host.instance) {
            return;
        }
        self.open_at = None;
        self.opening = None;
        self.relay.give_up();
        let session = self.known_as.session.clone();
        let is_unheard = !self.conversation.has_run();
        let named = is_unheard.then(|| session.clone());
        let mut config = RunnerConfig::new(LaunchStart::Resume { session }, self.runs_on());
        config.named = named;
        config.owned.clone_from(&self.config.owned);
        let recovery = Arc::new(Recovery::new(config.recovery));
        let host = self.host.aside();
        tracing::info!(host = %self.host.id, aside = %host.id, "stopping what a conversation with Codex left running");
        let start = RunnerStart {
            host: Arc::clone(&host),
            opener: Arc::clone(&self.opener),
            config,
        };
        let until = Some(Instant::now() + ASIDE_WAIT);
        let (accounts, servers) = (Arc::clone(&self.accounts), Arc::clone(&self.servers));
        match spawn(start, accounts, servers, recovery, None, None, until) {
            Ok(Generation { inbox, task, .. }) => {
                let _ = task.await;
                drop(inbox);
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not stop what a conversation with Codex left running");
            }
        }
        host.remove_aside().await;
    }
}
