//! A phone's hold on one conversation it opened: the chat service's pushes as a phone is given
//! them (nothing only the desktop gets; a conversation that runs nowhere says so, and whether it
//! can go on), and while nothing runs it, whether it can go on said again when that changes
//! ([`super::resumable`]).

use std::sync::Arc;

use async_trait::async_trait;
use cm_chat_proto::{Capability, ChatRef};
use tokio::sync::watch;

use super::chats::{ChatFeed, ChatPush};
use super::not_running;
use super::resumable::Standing;
use crate::chat::{ChatService, ViewerPush, Watch};

/// A phone's hold on one conversation: the service's pushes, but for what only the desktop gets;
/// and while nothing runs it, whether it can go on, said again when that changes
/// ([`super::resumable`]).
pub(super) struct WatchFeed {
    watch: Watch,
    service: Arc<ChatService>,
    chat: ChatRef,
    /// What the phone was given as it opened the conversation.
    granted: Vec<Capability>,
    standing: Standing,
    /// `None` once nothing counts any more (the daemon is stopping): the chat tick alone looks
    /// again.
    conditions: Option<watch::Receiver<u64>>,
    every: tokio::time::Interval,
}

impl WatchFeed {
    pub(super) fn new(
        watch: Watch,
        service: Arc<ChatService>,
        chat: ChatRef,
        granted: Vec<Capability>,
        standing: Standing,
        conditions: watch::Receiver<u64>,
    ) -> Self {
        let tick = service.tick();
        let mut every = tokio::time::interval_at(tokio::time::Instant::now() + tick, tick);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Self {
            watch,
            service,
            chat,
            granted,
            standing,
            conditions: Some(conditions),
            every,
        }
    }

    /// What the service pushed, as a phone is given it; `None` for what only the desktop gets.
    async fn shown(&mut self, push: ViewerPush) -> Option<ChatPush> {
        Some(match push {
            ViewerPush::Opened(mut opened) => {
                not_running::say_on(&self.service, &self.chat, &self.granted, &mut opened).await;
                self.standing.opened(&self.chat, None, &opened);
                ChatPush::Opened(opened)
            }
            ViewerPush::Events(mut batch) => {
                let events = &mut batch.events;
                not_running::say_in(&self.service, &self.chat, &self.granted, events).await;
                self.standing.heard(&self.chat, &batch);
                ChatPush::Events(batch)
            }
            ViewerPush::Followed { chat } => {
                self.chat = chat.clone();
                self.standing.forget();
                ChatPush::Followed { chat }
            }
            ViewerPush::Lagged { next } => ChatPush::Lagged { next },
            ViewerPush::Desktop(_) | ViewerPush::AppRequest(_) => return None,
        })
    }

    /// The status said again, when whether the conversation can go on changed.
    async fn looked_again(&mut self) -> Option<ChatPush> {
        let about = self.standing.waiting()?.clone();
        let now = not_running::resume_block(&self.service, &about).await;
        self.standing.again(&self.chat, now).map(ChatPush::Events)
    }
}

#[async_trait]
impl ChatFeed for WatchFeed {
    async fn next(&mut self) -> Option<ChatPush> {
        loop {
            let waits = self.standing.waiting().is_some();
            let counts = waits && self.conditions.is_some();
            tokio::select! {
                push = self.watch.next() => {
                    if let Some(shown) = self.shown(push?).await {
                        return Some(shown);
                    }
                }
                changed = changed(self.conditions.as_mut()), if counts => {
                    if !changed {
                        self.conditions = None;
                        continue;
                    }
                    if let Some(again) = self.looked_again().await {
                        return Some(again);
                    }
                }
                _ = self.every.tick(), if waits => {
                    if let Some(again) = self.looked_again().await {
                        return Some(again);
                    }
                }
            }
        }
    }
}

/// Whether the count moved; false once it never will.
async fn changed(conditions: Option<&mut watch::Receiver<u64>>) -> bool {
    match conditions {
        Some(conditions) => conditions.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}
