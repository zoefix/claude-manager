//! The MCP servers of conversations with Codex (`docs/codex.md`): the list Claude Code gets, as
//! Codex's own server takes it when it opens a conversation.
//!
//! What every conversation of an account gets stands in its Codex's settings too, for `codex` in
//! a terminal (`account.rs`); the rest of this is about the conversations of the app.
//!
//! That one server runs all of an account's conversations, so the programs of all their MCP
//! servers come from one process: only the token in a program's environment tells whose it is
//! ([`Conversations`]). And it keeps a conversation as it was first opened for as long as
//! anything of it runs, whatever it is given later. So a token stays with its conversation for
//! good, and what it stands for is looked up whenever it is used.

pub(crate) mod account;
mod conversations;
mod own;
mod servers;
mod spelling;
#[cfg(all(test, unix))]
mod tests;
mod theirs;

use std::path::Path;

use async_trait::async_trait;
use cm_model::InstanceId;
use serde_json::{Map, Value};

pub(crate) use self::conversations::{ConversationToken, Conversations};
pub(crate) use self::own::OwnRun;
pub(crate) use self::servers::Servers;
use crate::chat::runners::OwnServer;
use crate::mcp::session::NoTools;

/// A conversation with Codex that is about to be opened, or opened again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Opening<'a> {
    pub(crate) account: InstanceId,
    pub(crate) token: &'a ConversationToken,
    /// The folder it works in, on this computer.
    pub(crate) folder: &'a Path,
    /// The same, as Linux names it.
    pub(crate) cwd: &'a str,
    /// Codex's own id of one that is taken up; none of a new one and of a fork.
    pub(crate) thread: Option<&'a str>,
    /// Its relay broke under it: Codex's server most likely has it open still, as it was.
    pub(crate) is_rejoined: bool,
    /// The crew's tools of one the daemon runs itself, for the run it is in now. A later run
    /// has others, and the conversation goes on with those.
    pub(crate) own: Option<&'a OwnServer>,
}

/// What a conversation is opened with.
#[derive(Default)]
pub(crate) struct Given {
    /// What goes into the `config` it is opened with: `mcp_servers`, each with the
    /// conversation's token, and how long its first turn waits for them.
    pub(crate) settings: Map<String, Value>,
    /// The server has it open and it is to stay as it is: given anything, the server would open
    /// it afresh, and end the commands it left running.
    pub(crate) is_kept: bool,
    /// It has none of this computer's servers: they did not get ready in time.
    pub(crate) lacks_tools: bool,
}

/// Gives conversations with Codex their MCP servers.
#[async_trait]
pub(crate) trait ConversationServers: Send + Sync {
    /// The token of `account`'s conversation `session`, by Codex's id for it or the daemon's
    /// stand-in: the one it has, else `kept` from before the daemon started, else a new one.
    fn token(
        &self,
        account: InstanceId,
        session: &str,
        kept: Option<&ConversationToken>,
    ) -> ConversationToken;

    /// Codex's server named the conversation that went by `stand_in`.
    fn named(&self, account: InstanceId, stand_in: &str, session: &str);

    /// `token`'s conversation is open, with this computer's servers or without: it stays so for
    /// as long as Codex's server keeps it open.
    fn opened(&self, token: &ConversationToken, lacks_tools: bool);

    /// What it is opened with. Asked once the account's Codex is ready. A person's opens without
    /// what does not get ready in time, and says so; one of the crew's is not opened then.
    async fn servers(&self, opening: Opening<'_>) -> Result<Given, NoTools>;
}

/// Where nobody has any MCP servers.
#[cfg(test)]
pub(crate) struct NoServers;

#[cfg(test)]
#[async_trait]
impl ConversationServers for NoServers {
    fn token(
        &self,
        account: InstanceId,
        session: &str,
        kept: Option<&ConversationToken>,
    ) -> ConversationToken {
        Conversations::default().token(account, session, kept)
    }

    fn named(&self, _: InstanceId, _: &str, _: &str) {}

    fn opened(&self, _: &ConversationToken, _: bool) {}

    async fn servers(&self, _: Opening<'_>) -> Result<Given, NoTools> {
        Ok(Given::default())
    }
}
