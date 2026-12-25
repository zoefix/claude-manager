//! Each account's Codex, OpenAI's, beside Claude in the same Linux: what the rest of the daemon
//! asks of it. Its conversations are the chat service's (`crate::chat`), which knows it only as
//! [`CodexAccounts`].
//!
//! - `accounts` has an entry for each, and follows which there are;
//! - `known` is what is known of one, which its status shows, and `seen` what of it the database
//!   keeps for while Linux is off;
//! - `ready` brings an account to where a conversation with it can begin;
//! - `line` is one account's own way to Codex's server, over a relay (`link`); `keeper` opens
//!   and ends it as it is needed (`needs`);
//! - `look` asks who is signed in, for the quota and for the models; `reading` reads the answers;
//! - `threads` reads which conversations it has, for the lists; `kept` has a copy of each, to be
//!   read while Linux is off; `pictures` are those of their old messages;
//! - `titles` tells it what the person calls them, and `removal` deletes them, with what reviews in
//!   them left (`reviews`);
//! - `sign_in` signs an account in and out;
//! - `change` gives an account Codex, and takes it out again;
//! - `nameless` takes out what is the person's before any of it goes elsewhere.

mod accounts;
mod change;
mod keeper;
pub(crate) mod kept;
mod known;
mod line;
mod link;
mod look;
mod nameless;
mod needs;
#[cfg(any(test, all(feature = "fake", unix)))]
pub(crate) mod official;
mod pictures;
mod reading;
mod ready;
mod removal;
mod reviews;
mod seen;
mod sign_in;
mod threads;
mod titles;

use std::sync::Arc;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::{
    ApiError, CodexModels, CodexQuota, CodexSetup, CodexSignIn, CodexStatus, ErrorCode,
};
use serde_json::Value;
use tokio::sync::broadcast;

pub(crate) use self::accounts::{Accounts, follow};
pub(crate) use self::change::{add, remove};
pub(crate) use self::line::busy_elsewhere;
pub(crate) use self::nameless::make_nameless;
pub(crate) use self::pictures::{PictureOf, Pieces};
pub(crate) use self::removal::Removed;
pub(crate) use self::seen::save_left_behind;
pub(crate) use self::threads::first_words;

#[async_trait]
#[allow(dead_code, reason = "conversations do not ask for all of it yet")]
pub(crate) trait CodexAccounts: Send + Sync {
    /// As last seen; never starts Linux.
    fn status(&self, account: InstanceId) -> Option<CodexStatus>;
    fn models(&self, account: InstanceId) -> CodexModels;
    /// Its quota as last read.
    fn quota(&self, _account: InstanceId) -> Option<CodexQuota> {
        None
    }
    /// Somebody needs to know its quota: it is read again now and then for a while, as long as
    /// Linux runs. Nobody waits for it.
    fn need_quota(&self, _account: InstanceId) {}
    /// Each account whose status, models or quota changed.
    fn changes(&self) -> broadcast::Receiver<InstanceId>;
    /// What a conversation waits for before its relay opens: Linux up, Codex installed, its
    /// service listening. Starts Linux as opening a session does; never waits for Claude Code.
    async fn ready(&self, account: InstanceId) -> Result<(), ApiError>;
    /// The same for a conversation that is about to open in `folder`, as Linux names it. Without
    /// that, one whose project has an MCP server by the name of the account's may not open.
    async fn ready_in(&self, account: InstanceId, _folder: &str) -> Result<(), ApiError> {
        self.ready(account).await
    }
    /// One official request over the account's own relay; `codex_server_failed` when none runs.
    async fn call(
        &self,
        account: InstanceId,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError>;
    /// A picture of an old message, in base64, which that relay reads out of Codex's own record;
    /// nothing where it finds none. Never starts Linux.
    async fn picture(
        &self,
        _account: InstanceId,
        _picture: PictureOf,
    ) -> Result<Option<String>, ApiError> {
        Ok(None)
    }
    /// The official notifications that relay hears.
    fn heard(&self, account: InstanceId) -> broadcast::Receiver<Arc<Value>>;
    /// A conversation was refused for its sign-in: have it read again soon. Waits for nothing;
    /// several calls make one reading; never starts Linux.
    fn doubt_sign_in(&self, _account: InstanceId) {}
    /// Conversation `thread` was found archived, or gone: have what the list says of it read
    /// again soon, in the same way.
    fn doubt_thread(&self, _account: InstanceId, _thread: &str) {}
    /// Codex opened conversation `thread` for one here, or made it: it is Codex's from now on,
    /// though the list has a new one only a moment later.
    fn note_thread(&self, _account: InstanceId, _thread: &str) {}
    /// Brings `thread` back into the list, from which it was taken off: Codex opens it again.
    /// Nothing for one that is in it.
    async fn bring_back(&self, _account: InstanceId, _thread: &str) -> Result<(), ApiError> {
        Ok(())
    }
    /// Whether its Linux runs now, neither starting nor stopping. Only looks.
    fn is_up(&self, account: InstanceId) -> bool;
}

/// How an account's Codex stands before anything was seen of it.
pub(crate) fn unseen() -> CodexStatus {
    CodexStatus {
        setup: CodexSetup::Waiting,
        version: None,
        sign_in: CodexSignIn::Unread,
        signing_in: None,
    }
}

/// Where no account has Codex: nothing was seen, nothing is ready, and nothing is ever heard.
#[cfg(test)]
pub(crate) struct NoCodex {
    changes: broadcast::Sender<InstanceId>,
    heard: broadcast::Sender<Arc<Value>>,
    /// The folders it was to be ready for all the same.
    pub(crate) wanted_in: std::sync::Mutex<Vec<String>>,
}

#[cfg(test)]
impl Default for NoCodex {
    fn default() -> Self {
        Self {
            changes: broadcast::channel(1).0,
            heard: broadcast::channel(1).0,
            wanted_in: Default::default(),
        }
    }
}

#[cfg(test)]
#[async_trait]
impl CodexAccounts for NoCodex {
    fn status(&self, _: InstanceId) -> Option<CodexStatus> {
        None
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        CodexModels {
            instance: account,
            models: Vec::new(),
            default_model: None,
            read_at: None,
        }
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        Err(not_installed())
    }

    async fn ready_in(&self, _: InstanceId, folder: &str) -> Result<(), ApiError> {
        let mut wanted = self
            .wanted_in
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        wanted.push(folder.to_owned());
        Err(not_installed())
    }

    async fn call(&self, _: InstanceId, _: &str, _: Value) -> Result<Value, ApiError> {
        Err(ApiError::new(
            ErrorCode::CodexServerFailed,
            "no Codex runs in this account",
        ))
    }

    fn heard(&self, _: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        self.heard.subscribe()
    }

    fn is_up(&self, _: InstanceId) -> bool {
        false
    }
}

/// The account's Codex is not set up yet, or setting it up failed.
pub(crate) fn not_installed() -> ApiError {
    ApiError::new(
        ErrorCode::CodexNotInstalled,
        "Codex is not installed in this account",
    )
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::TryRecvError;

    use super::*;

    #[tokio::test]
    async fn where_there_is_none_nothing_is_ready_and_nothing_is_heard() {
        let (none, account) = (NoCodex::default(), InstanceId::generate());
        assert_eq!(none.status(account), None);
        assert!(!none.is_up(account));
        let models = none.models(account);
        assert_eq!((models.instance, models.models.len()), (account, 0));
        let error = none.ready(account).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::CodexNotInstalled);
        let called = none.call(account, "model/list", Value::Null).await;
        assert_eq!(called.unwrap_err().code, ErrorCode::CodexServerFailed);
        // Open, so that who follows them waits instead of ending.
        assert_eq!(none.changes().try_recv(), Err(TryRecvError::Empty));
        assert_eq!(none.heard(account).try_recv(), Err(TryRecvError::Empty));
    }
}
