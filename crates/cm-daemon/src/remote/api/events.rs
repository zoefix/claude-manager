//! What a session sends without being asked: the conversations it opened, and the computer's
//! stream once it watches it. Each opened conversation's feed and the computer's changes are
//! followed in tasks of the session's, which hand what they hear to the session and wake the
//! subsystem; the session numbers it through the dispatcher's streams.

use std::sync::Arc;

use cm_chat_proto::{ChatEventBatch, ChatListChanged, ChatListEntry, ChatOpened, ChatRef};
use cm_remote::api::{ComputerEvent, Streams};
use cm_remote::{Message, RequestId};
use tokio::sync::{broadcast, mpsc};

use super::Shared;
use super::chats::{ChatChange, ChatFeed, ChatPush};
use super::session::Session;
use super::whose::{Ears, Hearing};
use super::work::Work;
use crate::remote::secrets::PhoneId;
use crate::remote::service::{Finished, PhoneSession, Wake};

/// What the feeds of the opened conversations heard; `None` once one ended.
pub(crate) struct Pushes {
    sender: mpsc::UnboundedSender<(ChatRef, Option<ChatPush>)>,
    receiver: mpsc::UnboundedReceiver<(ChatRef, Option<ChatPush>)>,
}

impl Pushes {
    pub(crate) fn new() -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        Self { sender, receiver }
    }
}

/// The computer's stream: accounts, open conversations' entries, recent conversations. An
/// entry goes by the title its row in the account's list has, and goes out again when that
/// title changes.
pub(crate) struct ComputerFeed {
    receiver: mpsc::UnboundedReceiver<ComputerEvent>,
}

impl ComputerFeed {
    pub(super) fn start(
        shared: &Arc<Shared>,
        phone: PhoneId,
        ears: Ears,
        work: &mut Work,
        wake: Wake,
    ) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut chats = shared.chats.subscribe();
        let mut machine = shared.machine.changes();
        let titles = Arc::clone(shared.lists.titles());
        let mut renamed = titles.renamed();
        let shared = Arc::clone(shared);
        let mut hearing = Hearing::new(ears);
        work.spawn(async move {
            let listed = |mut entry: ChatListEntry| {
                titles.name(&mut entry, shared.language(phone));
                ComputerEvent::ChatListChanged(ChatListChanged { entry })
            };
            loop {
                let events = tokio::select! {
                    change = chats.recv() => match change {
                        Ok(ChatChange::Listed(entry)) => vec![listed(*entry)],
                        Ok(ChatChange::Gone(_)) => continue,
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            vec![ComputerEvent::RecentChanged]
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    change = machine.recv() => match change {
                        Ok(event) => vec![event],
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            vec![ComputerEvent::RecentChanged]
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    change = renamed.recv() => match change {
                        Ok(renamed) => shared
                            .chats
                            .live(renamed.account)
                            .into_iter()
                            .filter(|entry| renamed.sessions.contains(&entry.chat.session))
                            .map(listed)
                            .collect(),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            vec![ComputerEvent::RecentChanged]
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                };
                for event in events {
                    let Some(event) = hearing.hears(event) else {
                        continue;
                    };
                    if sender.send(event).is_err() {
                        return;
                    }
                }
                wake.wake();
            }
        });
        Self { receiver }
    }
}

impl Session {
    fn follow(&mut self, chat: ChatRef, epoch: String, mut feed: Box<dyn ChatFeed>) {
        if let Some((_, earlier)) = self.feeds.remove(&chat) {
            earlier.abort();
        }
        let sender = self.pushes.sender.clone();
        let wake = self.wake.clone();
        let followed = chat.clone();
        let task = self.work.spawn(async move {
            loop {
                let push = feed.next().await;
                let is_over = push.is_none();
                if sender.send((followed.clone(), push)).is_err() {
                    return;
                }
                wake.wake();
                if is_over {
                    return;
                }
            }
        });
        self.feeds.insert(chat, (epoch, task));
    }

    /// The batch to send for `push`, if any; the feed stops after a lag or a `/clear`. Each
    /// batch goes by the name the phone opened the conversation under: asked for under an
    /// account that does not hold it here, the service's batches name the one that does.
    fn batch_of(&mut self, chat: &ChatRef, push: Option<ChatPush>) -> Option<ChatEventBatch> {
        let epoch = self.feeds.get(chat).map(|(epoch, _)| epoch.clone())?;
        match push {
            Some(ChatPush::Events(mut batch)) => {
                if let Some((kept, _)) = self.feeds.get_mut(chat) {
                    kept.clone_from(&batch.epoch);
                }
                batch.chat = chat.clone();
                Some(batch)
            }
            Some(ChatPush::Opened(ChatOpened::Events { events, next, .. })) => {
                Some(ChatEventBatch {
                    chat: chat.clone(),
                    epoch,
                    events,
                    next,
                })
            }
            Some(ChatPush::Opened(_)) => None,
            // The phone opens it again from `next`, as after any gap.
            Some(ChatPush::Lagged { next }) => {
                self.stop_following(chat);
                Some(ChatEventBatch {
                    chat: chat.clone(),
                    epoch,
                    events: Vec::new(),
                    next,
                })
            }
            // The log ended with `cleared`, which names the conversation that goes on.
            Some(ChatPush::Followed { .. }) | None => {
                self.stop_following(chat);
                None
            }
        }
    }

    fn stop_following(&mut self, chat: &ChatRef) {
        if let Some((_, task)) = self.feeds.remove(chat) {
            task.abort();
        }
    }
}

impl PhoneSession for Session {
    fn allow(&mut self, capabilities: &cm_remote::api::PhoneCapabilities) {
        *self
            .allowed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = capabilities.clone();
    }

    fn defer(&mut self, id: RequestId) -> bool {
        match self.take_deferred() {
            Some(job) => {
                self.run(id, job);
                true
            }
            None => false,
        }
    }

    fn take_finished(&mut self) -> Vec<Finished> {
        self.finished_work()
    }

    fn attach(&mut self, chat: ChatRef, epoch: String, feed: Box<dyn ChatFeed>) {
        self.follow(chat, epoch, feed);
    }

    fn refused(&mut self, request: &cm_remote::Request) {
        self.audit_refusal(request);
    }

    fn take_events(&mut self, streams: &mut Streams, queued_bytes: usize) -> Vec<Message> {
        let mut messages = Vec::new();
        if let Some(computer) = &mut self.computer {
            while let Ok(event) = computer.receiver.try_recv() {
                match streams.computer_event(&event) {
                    Ok(Some(message)) => messages.push(message),
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "a computer event did not fit"),
                }
            }
        }
        for event in self.take_accounts_events(streams.is_watching_accounts()) {
            match streams.accounts_event(&event) {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "an account's overview did not fit"),
            }
        }
        messages.extend(self.take_crew_events(streams, queued_bytes));
        let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
        messages.extend(self.take_list_events(streams, queued));
        let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
        messages.extend(self.take_panel_events(streams, queued));
        let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
        messages.extend(self.take_terminal_events(streams, queued));
        while let Ok((chat, push)) = self.pushes.receiver.try_recv() {
            let Some(batch) = self.batch_of(&chat, push) else {
                continue;
            };
            let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
            match streams.chat_events(&batch, queued) {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => self.stop_following(&chat),
                Err(error) => tracing::warn!(%error, "a conversation's events did not fit"),
            }
        }
        messages
    }

    fn release(&mut self, chats: Vec<ChatRef>) {
        for chat in chats {
            self.stop_following(&chat);
        }
    }

    fn attach_terminal(&mut self, ready: super::terminal::Ready) {
        Session::attach_terminal(self, ready);
    }

    fn close_terminals(&mut self, terminals: Vec<String>) {
        Session::close_terminals(self, terminals);
    }

    fn is_forgotten(&self) -> bool {
        self.forgotten()
    }
}

pub(super) fn message_len(message: &Message) -> usize {
    match message {
        Message::Event(event) => event.body.len(),
        _ => 0,
    }
}
