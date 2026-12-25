//! The runners of conversations with Codex, OpenAI's (`docs/codex.md`). The service reaches one
//! as it reaches Claude's: the same handle, supervisor and messages, with another task behind
//! them. Nothing runs in its host but the relay (`apps/desktop/guest/codex`), a small program
//! that carries the messages of the official server in the account's Linux both ways. The engine
//! ([`cm_chat::codex`]) makes the conversation of them, and the runner does what it asks.
//!
//! The server keeps a turn running whether anybody is connected or not; a command left in the
//! background it ends a minute after the last one has gone. So a relay that breaks is opened again
//! and takes the conversation up where it is; one the person ends has its turn and its commands
//! stopped first, though no relay of it may be left ([`left`]).

mod apply;
mod ask;
mod breakage;
mod first_look;
mod images;
mod in_worktrees;
mod inbox;
mod left;
mod lifecycle;
mod lines;
mod old_images;
mod past;
pub(crate) mod program;
mod recent;
mod runner;
mod settings;
mod spawn;
#[cfg(test)]
mod tests;
mod worktree;

use std::sync::Arc;

use cm_proto::ApiError;

pub(super) use self::breakage::refusal;
pub(crate) use self::first_look::{FIRST_LOOK, NEXT_LOOK, opened};
pub(crate) use self::old_images::OldImages;
pub(super) use self::past::Held;
use super::handle::{RoleOpener, RunnerHandle, RunnerStart};
use super::runners::{Runner, RunnerConfig, Starter};
use super::supervisor::Spawn;
use crate::chat_host::Host;
use crate::codex::CodexAccounts;
use crate::mcp::codex::ConversationServers;

/// Starts conversations with Codex, each in an account whose own is ready.
pub(crate) struct CodexStarter {
    opener: Arc<dyn RoleOpener>,
    accounts: Arc<dyn CodexAccounts>,
    servers: Arc<dyn ConversationServers>,
}

impl CodexStarter {
    pub(crate) fn new(
        opener: Arc<dyn RoleOpener>,
        accounts: Arc<dyn CodexAccounts>,
        servers: Arc<dyn ConversationServers>,
    ) -> Self {
        Self {
            opener,
            accounts,
            servers,
        }
    }

    fn spawn(&self) -> Spawn {
        let (accounts, servers) = (Arc::clone(&self.accounts), Arc::clone(&self.servers));
        Arc::new(move |start, recovery, hold, status| {
            let (accounts, servers) = (Arc::clone(&accounts), Arc::clone(&servers));
            spawn::spawn(start, accounts, servers, recovery, hold, status, None)
        })
    }
}

impl Starter for CodexStarter {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        let start = RunnerStart {
            host,
            opener: Arc::clone(&self.opener),
            config,
        };
        Ok(Arc::new(RunnerHandle::start_with(start, self.spawn())?))
    }
}
