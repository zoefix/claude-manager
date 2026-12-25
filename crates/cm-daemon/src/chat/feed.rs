//! One viewer's feed of a live conversation: the rest of what it opened with, then every event
//! in batches, the desktop's own state and Claude's requests of the app (desktop viewers only),
//! and after a `/clear` or a fork's naming the conversation that goes on, on the same feed. A
//! runner that is rebuilt (`chat/supervisor.rs`) goes on on the same feed too, from the new
//! runner's snapshot: its log has another `epoch`, and Claude's requests of the app the old one
//! had are withdrawn. It ends when the viewer leaves, falls behind (`lagged`), or the
//! conversation's last runner ends.
//!
//! A phone goes on calling a conversation what it opened it by, since nothing tells it of another
//! id: its feed goes on without a word when Codex names the conversation, or names it again, and
//! when Claude Code names a copy (`phone_ids.rs`).

use std::collections::HashMap;
use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::limits::batch_limit;
use cm_proto::chat::{Capability, ChatAppRequest, ChatOpened, ChatRef, OpenChat};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::time::Instant;

use super::codex;
use super::desktop::DesktopFeed;
use super::opening;
use super::queue::{BATCH_EVERY, Batcher, ChatPush, Outbox};
use super::runners::{Opened, RunnerEvent};
use super::service::{ChatService, Live};
use super::viewers::{Viewer, Watching};

pub(super) struct Feed {
    service: Arc<ChatService>,
    viewer: Viewer,
    live: Arc<Live>,
    chat: ChatRef,
    /// The page it opened with said more follow.
    more_after: Option<u64>,
    batcher: Batcher,
    events: broadcast::Receiver<RunnerEvent>,
    outbox: Outbox,
    watching: Watching,
    desktop: DesktopFeed,
    flush_at: Option<Instant>,
    /// Claude's requests of the app this viewer was given and that were not withdrawn, so that
    /// none reaches it twice.
    requests: HashMap<String, ChatAppRequest>,
}

/// Where a log stands after what a viewer opened with.
fn position(opened: &ChatOpened, request: &OpenChat) -> (String, u64, Option<u64>) {
    match opened {
        ChatOpened::Snapshot(snapshot) => (snapshot.epoch.clone(), snapshot.next, None),
        ChatOpened::Events {
            next, has_later, ..
        } => (
            request.epoch.clone().unwrap_or_default(),
            *next,
            has_later.then_some(*next),
        ),
        ChatOpened::Unknown => (String::new(), 1, None),
    }
}

impl Feed {
    pub(super) fn new(
        service: &Arc<ChatService>,
        viewer: Viewer,
        live: Arc<Live>,
        opened: Opened,
        request: &OpenChat,
        outbox: Outbox,
    ) -> Self {
        let (epoch, next, more_after) = position(&opened.opened, request);
        let chat = opened.chat;
        let limit = batch_limit(viewer.kind());
        let wants_desktop = viewer.is_desktop()
            && (viewer.has(Capability::DesktopControls) || viewer.has(Capability::Tasks));
        Self {
            service: Arc::clone(service),
            watching: Watching::new(
                &service.watchers,
                chat.clone(),
                Some(&live.host),
                viewer.kind(),
            ),
            batcher: Batcher::new(chat.clone(), epoch, next, limit),
            desktop: DesktopFeed::new(wants_desktop),
            viewer,
            live,
            chat,
            more_after,
            events: opened.events,
            outbox,
            flush_at: None,
            requests: HashMap::new(),
        }
    }

    /// None does any more: the daemon's sub-session rules answer every request
    /// (`super::sub_sessions`), and a start is a card in the conversation.
    fn wants_app_requests(&self) -> bool {
        false
    }

    /// A desktop that starts watching gets every request not yet answered, once.
    async fn opened_here(&mut self) {
        self.desktop.changed(Instant::now());
        if self.wants_app_requests()
            && let Ok(pending) = self.live.runner.app_requests().await
        {
            for request in pending {
                self.app_request(request);
            }
        }
    }

    fn app_request(&mut self, request: ChatAppRequest) {
        if request.is_withdrawn {
            self.requests.remove(&request.id);
        } else if self
            .requests
            .insert(request.id.clone(), request.clone())
            .is_some()
        {
            return;
        }
        self.outbox.send(ChatPush::AppRequest(request));
    }

    /// The `claude` that asked them is gone: every request it left is withdrawn.
    fn withdraw_requests(&mut self) {
        for (_, mut request) in std::mem::take(&mut self.requests) {
            request.is_withdrawn = true;
            self.outbox.send(ChatPush::AppRequest(request));
        }
    }

    pub(super) async fn run(mut self) {
        if !self.rest_of_page().await {
            return;
        }
        self.opened_here().await;
        let runner = Arc::clone(&self.live.runner);
        loop {
            let flush_at = self.flush_at;
            let desktop_at = self.desktop.due();
            let keep_on = tokio::select! {
                () = self.outbox.closed() => false,
                () = runner.finished() => {
                    self.last_words().await;
                    false
                }
                received = self.events.recv() => self.heard(received).await,
                () = sleep_or_never(flush_at) => {
                    self.flush();
                    true
                }
                () = sleep_or_never(desktop_at) => {
                    self.desktop.push(&self.live, &self.outbox).await;
                    true
                }
            };
            if !keep_on || self.outbox.is_closed() {
                return;
            }
            if self.outbox.is_behind() {
                self.lagged();
                return;
            }
        }
    }

    /// The conversation's last runner is gone. What it told may still be unread, its end above
    /// all: that goes out before the feed ends.
    async fn last_words(&mut self) {
        loop {
            let received = match self.events.try_recv() {
                Ok(event) => Ok(event),
                Err(TryRecvError::Lagged(missed)) => Err(RecvError::Lagged(missed)),
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            };
            if !self.heard(received).await {
                return;
            }
        }
        self.flush();
    }

    /// The pages after one that said more follow, each with its own subscription.
    async fn rest_of_page(&mut self) -> bool {
        while let Some(next) = self.more_after.take() {
            let request = OpenChat {
                chat: self.chat.clone(),
                epoch: Some(self.batcher.epoch().to_owned()),
                after: Some(next.saturating_sub(1)),
            };
            let Ok(opened) = self.live.runner.open(request.clone()).await else {
                return false;
            };
            match &opened.opened {
                ChatOpened::Events {
                    events,
                    next,
                    has_later,
                } => {
                    if self.batcher.push(events).is_err() {
                        self.lagged();
                        return false;
                    }
                    self.flush();
                    self.more_after = has_later.then_some(*next);
                }
                other => {
                    let (epoch, next, _) = position(other, &request);
                    let limit = batch_limit(self.viewer.kind());
                    self.batcher = Batcher::new(opened.chat.clone(), epoch, next, limit);
                    self.outbox.send(ChatPush::Opened(other.clone()));
                }
            }
            self.events = opened.events;
        }
        true
    }

    async fn heard(&mut self, received: Result<RunnerEvent, RecvError>) -> bool {
        match received {
            Ok(RunnerEvent::Events { chat, events }) => {
                if chat != self.chat {
                    return true;
                }
                if self.batcher.push(&events).is_err() {
                    self.lagged();
                    return false;
                }
                if self.flush_at.is_none() && !self.batcher.is_empty() {
                    self.flush_at = Some(Instant::now() + BATCH_EVERY);
                }
                true
            }
            Ok(RunnerEvent::Succeeded { previous, next }) if previous.chat() == &self.chat => {
                self.follow(next).await
            }
            Ok(RunnerEvent::Succeeded { .. }) => true,
            Ok(RunnerEvent::Named { stand_in, chat }) if stand_in == self.chat => {
                if self.viewer.is_phone() {
                    self.batcher.rename(chat.clone());
                    self.watch_as(chat);
                    return true;
                }
                self.follow(chat).await
            }
            Ok(RunnerEvent::Named { .. }) => true,
            Ok(RunnerEvent::DesktopChanged) => {
                self.desktop.changed(Instant::now());
                true
            }
            Ok(RunnerEvent::AppRequest(request)) => {
                if self.wants_app_requests() {
                    self.app_request(request);
                }
                true
            }
            Err(RecvError::Lagged(_)) => {
                self.lagged();
                false
            }
            Err(RecvError::Closed) => {
                self.flush();
                self.rebuilt().await
            }
        }
    }

    /// Whether the viewer goes on calling the conversation what it opened it by, where the
    /// rebuilt runner's goes by `chat`.
    fn keeps_its_id(&self, chat: &ChatRef) -> bool {
        self.viewer.is_phone()
            && match self.live.host.provider {
                // After a `/clear` it is another.
                Provider::Claude => self.live.id_now(&self.chat) == *chat,
                Provider::Codex => true,
            }
    }

    /// The conversation goes by `chat` from now on, and is watched as that.
    fn watch_as(&mut self, chat: ChatRef) {
        self.watching = Watching::new(
            &self.service.watchers,
            chat.clone(),
            Some(&self.live.host),
            self.viewer.kind(),
        );
        self.chat = chat;
    }

    /// The runner it followed ended: the one rebuilt after it goes on here, from its snapshot.
    /// False once none follows.
    async fn rebuilt(&mut self) -> bool {
        let request = OpenChat {
            chat: self.chat.clone(),
            epoch: Some(self.batcher.epoch().to_owned()),
            after: Some(self.batcher.next().saturating_sub(1)),
        };
        // Until then the viewer keeps what it has.
        let opened = opening::opened(&self.live, &request, codex::NEXT_LOOK).await;
        let Ok(mut opened) = opened else {
            return false;
        };
        self.service
            .lead_into_record(&self.live, &mut opened.opened)
            .await;
        let (epoch, seq, more_after) = position(&opened.opened, &request);
        let chat = opened.chat;
        tracing::debug!(viewer = %self.viewer.id, "a chat viewer goes on with a rebuilt runner");
        let is_told = chat != self.chat && !self.keeps_its_id(&chat);
        if is_told && !self.outbox.send(ChatPush::Followed { chat: chat.clone() }) {
            return false;
        }
        if !self.outbox.send(ChatPush::Opened(opened.opened)) {
            return false;
        }
        self.batcher = Batcher::new(chat.clone(), epoch, seq, batch_limit(self.viewer.kind()));
        if chat != self.chat {
            self.watch_as(chat);
        }
        self.events = opened.events;
        self.more_after = more_after;
        self.flush_at = None;
        if !self.rest_of_page().await {
            return false;
        }
        self.withdraw_requests();
        self.opened_here().await;
        true
    }

    /// `/clear`, or a fork named: the same feed goes on with the conversation `next`, from its
    /// snapshot.
    async fn follow(&mut self, next: ChatRef) -> bool {
        self.flush();
        if !self.outbox.send(ChatPush::Followed { chat: next.clone() }) {
            return false;
        }
        let request = OpenChat {
            chat: next,
            epoch: None,
            after: None,
        };
        let Ok(mut opened) = self.live.runner.open(request.clone()).await else {
            return false;
        };
        // A fork once named has its own record, which holds the past it was forked with.
        self.service
            .lead_into_record(&self.live, &mut opened.opened)
            .await;
        let (epoch, seq, more_after) = position(&opened.opened, &request);
        if !self.outbox.send(ChatPush::Opened(opened.opened)) {
            return false;
        }
        self.batcher = Batcher::new(
            opened.chat.clone(),
            epoch,
            seq,
            batch_limit(self.viewer.kind()),
        );
        self.watch_as(opened.chat);
        self.events = opened.events;
        self.more_after = more_after;
        self.flush_at = None;
        if !self.rest_of_page().await {
            return false;
        }
        self.desktop.changed(Instant::now());
        true
    }

    fn flush(&mut self) {
        self.flush_at = None;
        for batch in self.batcher.take() {
            if !self.outbox.send(ChatPush::Events(batch)) {
                return;
            }
        }
    }

    fn lagged(&mut self) {
        self.flush_at = None;
        let next = self.batcher.next();
        tracing::debug!(viewer = %self.viewer.id, "a chat viewer fell behind");
        self.outbox.send(ChatPush::Lagged { next });
    }
}

async fn sleep_or_never(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "feed_tests.rs"]
mod tests;
