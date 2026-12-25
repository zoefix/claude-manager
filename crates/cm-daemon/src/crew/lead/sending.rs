//! What goes into a goal's conversation: the daemon's own words, and the person's with their
//! pictures, each under a key its queue names until Claude Code took it.

use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::limits::MAX_KEY_CHARS;
use cm_proto::{ApiError, ErrorCode};
use jiff::Timestamp;
use tokio::time::Instant;

use super::pending::{Waiting, What};
use super::plan::Plan;
use super::{Leads, pictures};
use crate::chat::Live;
use crate::crew::lead_port::LeadGoal;
use crate::crew::words;
use crate::daemon::Daemon;

/// What the daemon put into the conversation, waiting to see that it went in.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    /// The key of its `send`, which the conversation's queue names until it went in.
    pub(super) key: String,
    pub(super) text: String,
    pub(super) what: Sending,
    /// When the person sent it; for the daemon's own, now.
    pub(super) at: Timestamp,
    /// Its pictures did not attach, for the first time then.
    pub(super) failed_at: Option<Instant>,
}

impl Sent {
    pub(super) fn new(key: String, text: String, what: Sending) -> Self {
        Self {
            key,
            text,
            what,
            at: Timestamp::now(),
            failed_at: None,
        }
    }

    /// What of the goal's own it is; none for news.
    pub(super) fn kept(&self) -> Option<&What> {
        match &self.what {
            Sending::Kept(what) => Some(what),
            Sending::News(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sending {
    /// What is kept for the goal until it went in.
    Kept(What),
    /// News of the goal's tasks.
    News(Vec<u64>),
}

/// Keys of the daemon's own messages, which a change of leads does not carry as the person's.
pub(super) const LEAD_KEY: &str = "lead-";
pub(super) const NEWS_KEY: &str = "news-";
/// Of a key's random part, before the person's own.
const KEY_CHARS: usize = 12;

pub(super) fn key(prefix: &str) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

/// A key for `what`, which ends with the person's own where that has room, so that whoever sent
/// the message knows it in the conversation's queue.
fn key_of(what: &What) -> String {
    let own = match what {
        What::Line => return key(LEAD_KEY),
        What::First => super::waiting::FIRST,
        What::Said(own) => own,
    };
    let made = uuid::Uuid::new_v4().simple().to_string();
    let named = format!("{LEAD_KEY}{}-{own}", &made[..KEY_CHARS]);
    if named.len() <= MAX_KEY_CHARS {
        named
    } else {
        format!("{LEAD_KEY}{made}")
    }
}

impl Leads {
    /// What waited goes into the queue of the conversation with `lead`, in order; what does not go
    /// in now waits.
    pub(super) async fn send_first(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        lead: Provider,
        live: &Arc<Live>,
        plan: Plan,
    ) -> Vec<Sent> {
        let mut sent = Vec::new();
        for waiting in plan.pending.waiting(plan.first, false) {
            match self.put_in(daemon, &goal.id, lead, live, waiting).await {
                Ok(put) => sent.push(put),
                Err(error) => {
                    tracing::warn!(goal = goal.id, code = %error.code, "a goal's conversation did not take a waiting message; it waits");
                    break;
                }
            }
        }
        sent
    }

    /// Puts `waiting` into `live`'s queue. Its words go also where a picture cannot, and say so.
    pub(super) async fn put_in(
        &self,
        daemon: &Daemon,
        goal: &str,
        lead: Provider,
        live: &Live,
        waiting: Waiting,
    ) -> Result<Sent, ApiError> {
        let (folder, id) = (self.folder.clone(), goal.to_owned());
        let ids = waiting.pictures.ids.clone();
        let count = ids.len();
        let read = tokio::task::spawn_blocking(move || {
            ids.iter()
                .filter_map(|picture| pictures::read(&folder, &id, picture))
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let instance = live.chat().instance;
        let images: Vec<String> = read
            .into_iter()
            .filter_map(|bytes| daemon.chat.images.hold(instance, bytes).ok())
            .collect();
        let key = key_of(&waiting.what);
        let has_pictures = !images.is_empty();
        let mut words = words::takeable(&waiting.words(count - images.len()), lead, has_pictures);
        let put = daemon
            .chat
            .send_images_as_daemon(live, key.clone(), words.clone(), images)
            .await;
        match put {
            Err(error) if has_pictures && error.code != ErrorCode::Busy => {
                tracing::info!(goal, code = %error.code, "a goal's conversation did not take a message's pictures; its words go alone");
                words = words::takeable(&waiting.words(count), lead, false);
                daemon
                    .chat
                    .send_as_daemon(live, key.clone(), words.clone())
                    .await?;
            }
            put => {
                put?;
            }
        }
        Ok(Sent {
            at: waiting.at.unwrap_or_else(Timestamp::now),
            ..Sent::new(key, words, Sending::Kept(waiting.what))
        })
    }
}
