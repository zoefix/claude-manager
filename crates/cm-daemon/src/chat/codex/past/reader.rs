//! Where the past of a conversation with Codex is read: the official history, over the account's
//! own line, while its Linux runs, else what the daemon kept of it. The engine reads both alike
//! ([`Past`]), so that a page of the one goes on where a page of the other ended.

use std::sync::Arc;

use cm_chat::codex::past::{Ask, Past};
use cm_model::InstanceId;
use cm_proto::chat::{KeptCopy, Timestamp};
use cm_proto::{ApiError, ErrorCode};
use cm_store::CodexThreadRecord;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::time::{Instant, timeout_at};

use crate::chat::archive::CodexSource;
use crate::chat::history::of_account;
use crate::codex::kept;
use crate::errors::internal;

/// What was read last of one conversation's past, for the page that is asked for next.
pub(in crate::chat) struct Held {
    past: Past,
    /// What the copy says that it is from; `None` for the official history.
    copy: Option<CopyFacts>,
}

impl Held {
    pub(in crate::chat) fn approx_bytes(&self) -> usize {
        self.past.approx_bytes()
    }
}

/// What a copy says of its conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CopyFacts {
    pub(super) kept: KeptCopy,
    /// The folder it is in, as Linux names it.
    pub(super) cwd: String,
    /// What it was called by then.
    pub(super) title: Option<String>,
}

/// What was found, and where.
pub(super) struct Answer<T> {
    pub(super) found: T,
    /// The copy it is from, and what kept it from the official history.
    pub(super) copy: Option<(CopyFacts, ApiError)>,
    /// As the account's Codex listed the conversation last.
    pub(super) listed: Option<CodexThreadRecord>,
}

impl<T> Answer<T> {
    fn copy(&self) -> Option<&CopyFacts> {
        self.copy.as_ref().map(|(copy, _)| copy)
    }

    /// What the list calls the conversation; a copy may be from before it was named.
    pub(super) fn title(&self) -> String {
        let listed = self.listed.as_ref();
        let listed = listed.and_then(|row| row.title.as_ref().or(row.preview.as_ref()));
        let kept = || self.copy().and_then(|copy| copy.title.as_ref());
        listed.or_else(kept).cloned().unwrap_or_default()
    }

    /// The folder it is in, as this computer names it.
    pub(super) fn cwd(&self) -> String {
        let listed = self.listed.as_ref().map(|row| &row.cwd);
        let kept = || self.copy().map(|copy| &copy.cwd);
        let cwd = listed.or_else(kept).cloned().unwrap_or_default();
        cm_model::windows_host_path(&cwd).unwrap_or(cwd)
    }
}

/// Reads in one conversation's past, on a thread that may block.
pub(super) struct Reader {
    pub(super) source: CodexSource,
    pub(super) account: InstanceId,
    pub(super) thread: String,
    /// Somebody has it open, or had until it ended: it stays as they opened it.
    pub(super) is_open: bool,
    pub(super) runtime: Handle,
    /// When the copy is read instead, where there is one.
    pub(super) patient_until: Instant,
}

impl Reader {
    /// What `read` finds in the official history, or else in the copy, going on with what is
    /// `held` of either. Fails for what kept it from the official history, where there is no
    /// copy.
    pub(super) fn read<T>(
        self,
        held: &mut Option<Held>,
        read: impl Fn(&mut Past, &mut Ask<'_, ApiError>) -> Result<T, ApiError>,
    ) -> Result<Answer<T>, ApiError> {
        let standing = kept::standing(&self.source.folder, &self.thread);
        let limit = standing.map(|_| self.patient_until);
        let why = match self.read_official(held, limit, &read) {
            Ok(found) => {
                return Ok(Answer {
                    found,
                    copy: None,
                    listed: self.source.listed,
                });
            }
            Err(why) => of_account(self.account, why),
        };
        let copy = standing.and_then(|copy| self.copy(held, copy.until));
        let Some((past, facts)) = copy else {
            return Err(why);
        };
        let found = read(past, &mut |_, _| Err(why.clone()))?;
        Ok(Answer {
            found,
            copy: Some((facts, why)),
            listed: self.source.listed,
        })
    }

    fn read_official<T>(
        &self,
        held: &mut Option<Held>,
        limit: Option<Instant>,
        read: impl Fn(&mut Past, &mut Ask<'_, ApiError>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if !self.source.accounts.is_up(self.account) {
            return Err(ApiError::new(
                ErrorCode::InstanceNotRunning,
                "the account's Linux does not run",
            ));
        }
        let mut past = match held.take_if(|held| held.copy.is_none()) {
            Some(held) => held.past,
            None => Past::new(&self.thread),
        };
        past.may_open(!self.is_open);
        let mut ask = |method: &str, params: Value| self.ask(limit, method, params);
        let found = read(&mut past, &mut ask)?;
        *held = Some(Held { past, copy: None });
        Ok(found)
    }

    /// Asks the account's Codex one thing, for no longer than until `limit`.
    fn ask(&self, limit: Option<Instant>, method: &str, params: Value) -> Result<Value, ApiError> {
        let accounts = Arc::clone(&self.source.accounts);
        let (account, method) = (self.account, method.to_owned());
        // By itself: others may wait for the line that opens for it, whoever gives up meanwhile.
        let asked = self
            .runtime
            .spawn(async move { accounts.call(account, &method, params).await });
        let answer = self.runtime.block_on(async {
            match limit {
                Some(limit) => timeout_at(limit, asked).await.ok(),
                None => Some(asked.await),
            }
        });
        let Some(answer) = answer else {
            return Err(ApiError::new(
                ErrorCode::GuestUnreachable,
                "Codex did not answer in time",
            ));
        };
        answer.map_err(|error| internal("asking Codex stopped", &error))?
    }

    /// What was kept until `until`, read anew only where another is held.
    fn copy<'a>(
        &self,
        held: &'a mut Option<Held>,
        until: Timestamp,
    ) -> Option<(&'a mut Past, CopyFacts)> {
        let is_held = held
            .as_ref()
            .and_then(|held| held.copy.as_ref())
            .is_some_and(|copy| copy.kept.until == until);
        if !is_held {
            let kept = kept::read(&self.source.folder, &self.thread)?;
            *held = Some(Held {
                past: Past::kept(&self.thread, kept.turns, kept.is_cut),
                copy: Some(CopyFacts {
                    kept: KeptCopy {
                        until: kept.until,
                        is_cut: kept.is_cut,
                    },
                    cwd: kept.cwd,
                    title: kept.title,
                }),
            });
        }
        let Held { past, copy } = held.as_mut()?;
        Some((past, copy.clone()?))
    }
}
