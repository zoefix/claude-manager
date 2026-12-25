//! The accounts whose sign-in to Codex ended. One that nobody signed in to yet has no card.

use std::collections::HashMap;
use std::mem::{Discriminant, discriminant};
use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{CodexSignIn, CodexStatus, DeskNoticeEnd};
use jiff::Timestamp;

use crate::desk_notices::NoticeWindow;
use crate::desk_notices::card::Owner;
use crate::desk_notices::chats::{sign_in, sign_in_id};

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    /// How the sign-in of each account with Codex was last told, and not whose it is.
    told: HashMap<InstanceId, Discriminant<CodexSignIn>>,
}

impl Follower {
    pub(super) fn new(window: Arc<NoticeWindow>) -> Self {
        Self {
            window,
            told: HashMap::new(),
        }
    }

    /// `codex` is none for an account without Codex, as for one that is gone.
    pub(super) fn status(&mut self, id: InstanceId, codex: Option<&CodexStatus>) {
        let Some(codex) = codex else {
            if self.told.remove(&id).is_some() {
                self.over(id);
            }
            return;
        };
        let last = self
            .told
            .entry(id)
            .or_insert(discriminant(&CodexSignIn::Unread));
        // Nothing is said of it: it stands as it was told before.
        if matches!(codex.sign_in, CodexSignIn::Unread | CodexSignIn::Unknown) {
            return;
        }
        let now = discriminant(&codex.sign_in);
        if std::mem::replace(last, now) == now {
            return;
        }
        let owner = Owner::AccountCodex(id);
        match codex.sign_in {
            CodexSignIn::Ended { .. } => {
                let card = sign_in(id, Provider::Codex, Timestamp::now(), None);
                self.window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
            }
            CodexSignIn::SignedIn { .. } => self.over(id),
            _ => self.window.clear(&owner, DeskNoticeEnd::Over),
        }
    }

    /// Whoever said that the account has to sign in to Codex, it does not any more.
    fn over(&self, id: InstanceId) {
        let card = sign_in_id(id, Provider::Codex);
        self.window.change(|stack, _| stack.over(&card));
    }
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
