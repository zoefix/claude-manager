//! Notifications to the paired phones (remote.md, 通知): when to push ([`policy`]), how often
//! ([`pace`]), what they say ([`words`], [`allow`]), the tag that ties a notification to its
//! conversation ([`collapse`]) and the server's push call ([`send`]). The subsystem's task
//! drives it (`actor/push.rs`); everything here is plain state.

pub(crate) mod allow;
pub(crate) mod collapse;
pub(crate) mod crew;
pub(crate) mod crew_alerts;
pub(crate) mod crew_decisions;
pub(crate) mod crew_follow;
pub(crate) mod crew_news;
pub(crate) mod crew_said;
pub(crate) mod crew_words;
pub(crate) mod desk;
pub(crate) mod pace;
pub(crate) mod policy;
pub(crate) mod quota_words;
pub(crate) mod send;
pub(crate) mod words;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatRef};

use crate::remote::secrets::PhoneId;

/// A push key older than this is replaced in the phone's next session.
pub(crate) const PUSH_KEY_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Whether the person at the computer is looking at a conversation (decision 3B: the app
/// shows it, and the keyboard or mouse moved within two minutes), which holds back news of a
/// turn but not a conversation that needs them; the daemon's is [`desk::AtDesk`].
pub(crate) trait Desk: Send + Sync {
    fn is_watching(&self, chat: &ChatRef) -> bool;
}

/// Nobody is at the desk, so nothing is held back.
#[cfg(test)]
pub(crate) struct Away;

#[cfg(test)]
impl Desk for Away {
    fn is_watching(&self, _chat: &ChatRef) -> bool {
        false
    }
}

/// What a notification will be about once it may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    NeedsYou,
    Finished,
    Failed,
    Withdraw,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    pub(crate) chat: ChatRef,
    pub(crate) trigger: Trigger,
}

/// A notification of 協作: to be told, or taken down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CrewPending {
    pub(crate) subject: crew::Subject,
    pub(crate) is_withdrawal: bool,
}

/// What waits for a phone's turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    Chat(Pending),
    Crew(CrewPending),
}

/// The notifications' state in the subsystem's task.
#[derive(Default)]
pub(crate) struct Pushes {
    pub(crate) policy: policy::Policy,
    pub(crate) crew: crew::CrewPolicy,
    pub(crate) throttle: pace::Throttle<String, Held>,
    /// The open conversations' entries, for their titles.
    pub(crate) entries: HashMap<ChatRef, ChatListEntry>,
    /// The phones each collapse tag's notification went to, so a withdrawal reaches them only.
    pub(crate) delivered: HashMap<String, HashSet<PhoneId>>,
    /// Refusals since the last report, by the server's code.
    pub(crate) refused: HashMap<&'static str, u32>,
}

impl Pushes {
    pub(crate) fn next_deadline(&self) -> Option<tokio::time::Instant> {
        [
            self.policy.next_deadline(),
            self.crew.next_deadline(),
            self.throttle.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.throttle.forget(phone);
        for phones in self.delivered.values_mut() {
            phones.remove(&phone);
        }
        self.delivered.retain(|_, phones| !phones.is_empty());
    }
}
