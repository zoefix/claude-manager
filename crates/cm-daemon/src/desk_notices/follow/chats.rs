//! The person's conversations, followed for their cards. The list says that something waits or
//! ended; what it is gets read where the conversation stands, one read of each at a time.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cm_chat_proto::{ChatListEntry, ChatRef, ConversationState};
use cm_proto::DeskNoticeEnd;
use jiff::Timestamp;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::chat::{ChatChange, Glance};
use crate::desk_notices::NoticeWindow;
use crate::desk_notices::card::Owner;
use crate::desk_notices::chats::{self, InTerminal, card_id, source_of};
use crate::desk_notices::stack::Gone;
use crate::remote::list::names::Renamed;
use crate::remote::push::policy::{Happened, Policy, needs};

/// Where the conversations are read.
pub(super) trait Source: Send + Sync + 'static {
    /// The person's live conversations.
    fn live(&self) -> Vec<ChatListEntry>;
    /// How one stands now; none when it is not live.
    fn glance(&self, chat: &ChatRef) -> impl Future<Output = Option<Glance>> + Send;
    /// What the app's lists call it.
    fn title(&self, entry: &ChatListEntry) -> impl Future<Output = String> + Send;
}

pub(super) struct Heard {
    pub(super) chats: Receiver<ChatChange>,
    pub(super) cards: Receiver<ChatRef>,
    pub(super) renamed: Receiver<Renamed>,
}

pub(super) async fn run<S: Source>(
    source: Arc<S>,
    window: Arc<NoticeWindow>,
    mut heard: Heard,
    shutdown: CancellationToken,
) {
    let mut follower = Follower::new(source, window);
    follower.look_at_all();
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            change = heard.chats.recv() => match change {
                Ok(ChatChange::Listed(entry)) => follower.listed(*entry),
                Ok(ChatChange::Gone(chat)) => follower.gone(&chat.session, Some(&chat)),
                Err(RecvError::Lagged(_)) => follower.look_at_all(),
                Err(RecvError::Closed) => return,
            },
            card = heard.cards.recv() => match card {
                Ok(chat) => follower.read_soon(&chat),
                Err(RecvError::Lagged(_)) => follower.look_at_all(),
                Err(RecvError::Closed) => return,
            },
            renamed = heard.renamed.recv() => match renamed {
                Ok(renamed) => follower.renamed(&renamed.sessions),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
            Some(read) = follower.reads.join_next() => {
                if let Ok(read) = read {
                    follower.apply(read);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Finished,
    Failed,
}

struct Known {
    chat: ChatRef,
    entry: Option<ChatListEntry>,
    terminal: Option<InTerminal>,
    /// An end to tell of once it was read, and when it came.
    end: Option<(End, Timestamp)>,
    is_reading: bool,
    /// Something changed since the read under way began.
    is_stale: bool,
}

struct Read {
    session: String,
    glance: Option<Glance>,
    title: String,
}

struct Follower<S> {
    source: Arc<S>,
    window: Arc<NoticeWindow>,
    policy: Policy,
    known: HashMap<String, Known>,
    /// Conversations with a card saying that a turn failed.
    failed: HashSet<String>,
    reads: JoinSet<Read>,
}

impl<S: Source> Follower<S> {
    fn new(source: Arc<S>, window: Arc<NoticeWindow>) -> Self {
        Self {
            source,
            window,
            policy: Policy::default(),
            known: HashMap::new(),
            failed: HashSet::new(),
            reads: JoinSet::new(),
        }
    }

    /// As the daemon starts, and after changes were missed.
    fn look_at_all(&mut self) {
        let live = self.source.live();
        let there: HashSet<&str> = live
            .iter()
            .map(|entry| entry.chat.session.as_str())
            .collect();
        let gone: Vec<(String, ChatRef)> = self
            .known
            .iter()
            .filter(|(session, _)| !there.contains(session.as_str()))
            .map(|(session, known)| (session.clone(), known.chat.clone()))
            .collect();
        for (session, chat) in gone {
            self.gone(&session, Some(&chat));
        }
        for entry in live {
            // Not everything that waits makes the list say so (`ChatNeed`).
            let is_at_work = entry.state == ConversationState::Replying;
            let chat = entry.chat.clone();
            self.listed(entry);
            if is_at_work {
                self.read_soon(&chat);
            }
        }
    }

    fn listed(&mut self, entry: ChatListEntry) {
        let chat = entry.chat.clone();
        let owner_of_end = Owner::ChatEnd(chat.session.clone());
        let happened = self.policy.observe(&entry, Instant::now());
        let is_seen = happened.contains(&Happened::Settled) && !entry.is_unseen;
        let goes_on = entry.state != ConversationState::Failed && self.failed.remove(&chat.session);
        if is_seen || goes_on {
            self.failed.remove(&chat.session);
            let why = if entry.state == ConversationState::Replying || !is_seen {
                DeskNoticeEnd::Over
            } else {
                DeskNoticeEnd::Seen
            };
            self.window.clear(&owner_of_end, why);
        }
        let at = Timestamp::now();
        let known = self.known(&chat);
        if is_seen {
            known.end = None;
        }
        for happened in happened {
            match happened {
                Happened::Finished => known.end = Some((End::Finished, at)),
                Happened::Failed => known.end = Some((End::Failed, at)),
                Happened::Settled => {}
            }
        }
        let is_wanted = needs(entry.state, entry.need.as_ref()) || known.end.is_some();
        known.entry = Some(entry);
        if is_wanted || self.window.has(&Owner::Chat(chat.session.clone())) {
            self.read_soon(&chat);
        }
    }

    fn known(&mut self, chat: &ChatRef) -> &mut Known {
        self.known
            .entry(chat.session.clone())
            .or_insert_with(|| Known {
                chat: chat.clone(),
                entry: None,
                terminal: None,
                end: None,
                is_reading: false,
                is_stale: false,
            })
    }

    /// It is not live any more. That it failed stays to be told.
    fn gone(&mut self, session: &str, chat: Option<&ChatRef>) {
        if let Some(chat) = chat {
            self.policy.gone(chat);
        }
        self.known.remove(session);
        self.window
            .clear(&Owner::Chat(session.to_owned()), DeskNoticeEnd::Over);
        if !self.failed.contains(session) {
            self.window
                .clear(&Owner::ChatEnd(session.to_owned()), DeskNoticeEnd::Over);
        }
    }

    fn renamed(&mut self, sessions: &HashSet<String>) {
        let shown: Vec<ChatRef> = self
            .known
            .iter()
            .filter(|(session, _)| sessions.contains(*session))
            .filter(|(session, _)| self.window.has(&Owner::Chat((*session).clone())))
            .map(|(_, known)| known.chat.clone())
            .collect();
        for chat in shown {
            self.read_soon(&chat);
        }
    }

    fn read_soon(&mut self, chat: &ChatRef) {
        let source = Arc::clone(&self.source);
        let known = self.known(chat);
        if known.is_reading {
            known.is_stale = true;
            return;
        }
        known.is_reading = true;
        let (chat, entry) = (known.chat.clone(), known.entry.clone());
        self.reads.spawn(async move {
            let glance = source.glance(&chat).await;
            let title = match &entry {
                Some(entry) => source.title(entry).await,
                None => String::new(),
            };
            Read {
                session: chat.session,
                glance,
                title,
            }
        });
    }

    fn apply(&mut self, read: Read) {
        let Read {
            session,
            glance,
            title,
        } = read;
        // Let go meanwhile.
        let Some(known) = self.known.get_mut(&session) else {
            return;
        };
        known.is_reading = false;
        let is_stale = std::mem::take(&mut known.is_stale);
        let end = known.end;
        let chat = known.chat.clone();
        let entry = known.entry.as_ref();
        let provider = entry.and_then(|entry| cm_proto::provider::known(entry.provider));
        // After a `/clear` the conversation that goes on is told of by itself.
        let glance = glance.filter(|glance| glance.chat.session == session);
        known.terminal = InTerminal::now(
            known.terminal.take(),
            glance
                .as_ref()
                .and_then(|glance| glance.status.need.as_ref()),
            Timestamp::now(),
        );
        let source = source_of(&chat, &title);
        let (cards, answered) = match &glance {
            Some(glance) => (
                chats::waiting(glance, &source, known.terminal.as_ref()),
                glance
                    .answered
                    .iter()
                    .map(|(card, refusal)| (card_id(&chat, card), *refusal))
                    .collect(),
            ),
            None => (Vec::new(), HashMap::new()),
        };
        let ended = end.and_then(|(end, at)| {
            let state = glance.as_ref().map(|glance| glance.status.state);
            match (end, &glance) {
                (End::Finished, Some(glance)) => {
                    let is_unseen = glance.status.is_unseen;
                    (state == Some(ConversationState::Idle) && is_unseen)
                        .then(|| chats::finished(glance, &source, at))
                }
                (End::Finished, None) => None,
                (End::Failed, _) => state
                    .is_none_or(|state| state == ConversationState::Failed)
                    .then(|| {
                        let failure = glance.as_ref().and_then(|glance| glance.failure.as_deref());
                        chats::failed(&chat, provider.unwrap_or_default(), failure, &source, at)
                    }),
            }
        });
        // Something read before the end does not know of it: the read that follows tells.
        if ended.is_some() || !is_stale {
            known.end = None;
        }
        if ended.is_some() && matches!(end, Some((End::Failed, _))) {
            self.failed.insert(session.clone());
        }
        let owner = Owner::Chat(session.clone());
        if ended.is_some() || !cards.is_empty() || self.window.has(&owner) {
            self.window.change(|stack, at| {
                let why = |id: &str| match answered.get(id) {
                    Some(refusal) => Gone {
                        why: DeskNoticeEnd::Answered,
                        refusal: *refusal,
                    },
                    None => DeskNoticeEnd::Over.into(),
                };
                stack.set(&owner, cards, why, at.now);
                if let Some(card) = ended {
                    let owner = Owner::ChatEnd(session);
                    stack.set(&owner, vec![card], |_| DeskNoticeEnd::Over, at.now);
                }
            });
        }
        if is_stale {
            self.read_soon(&chat);
        }
    }
}

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
