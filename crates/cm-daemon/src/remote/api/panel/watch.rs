//! `chat.watchPanel`'s task: it follows the watched conversation's panel and, at most once a
//! second ([`PANEL_EVENT_INTERVAL`]), tells the phone the parts that differ from what it holds,
//! within one event; parts left over go out a second later. Until the phone read the panel of
//! the conversation it watches there is nothing to tell it against, and nothing is told.

use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_remote::api::PanelChanges;
use cm_remote::api::limits::PANEL_EVENT_INTERVAL;
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep_until};

use super::Panels;
use super::parts::{changed, one_event};
use crate::remote::api::ChatChange;
use crate::remote::api::chats::DesktopFeed;
use crate::remote::api::work::Work;
use crate::remote::service::Wake;

/// What woke the watch.
enum Woke {
    /// Something may have changed, or parts wait for the next event.
    Look,
    /// The conversation ended, went on elsewhere, or came to run: follow it anew.
    Again,
}

struct Watcher {
    panels: Arc<Panels>,
    sender: mpsc::UnboundedSender<PanelChanges>,
    wake: Wake,
    looked_at: Option<Instant>,
}

/// Starts the watch; its changes come out of the receiver.
pub(super) fn start(
    panels: Arc<Panels>,
    work: &mut Work,
    wake: Wake,
) -> (mpsc::UnboundedReceiver<PanelChanges>, AbortHandle) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let watcher = Watcher {
        panels,
        sender,
        wake,
        looked_at: None,
    };
    let task = work.spawn(watcher.run());
    (receiver, task)
}

impl Watcher {
    async fn run(mut self) {
        let mut listed = self.panels.chats.subscribe();
        loop {
            let Some(chat) = self.panels.watched() else {
                self.panels.told.notified().await;
                continue;
            };
            let mut feed = self.panels.chats.desktop_changes(&chat).await;
            let mut owes_look = true;
            loop {
                if owes_look {
                    self.pace().await;
                    if self.panels.watched().as_ref() != Some(&chat) {
                        break;
                    }
                    owes_look = self.look(&chat).await;
                }
                match self.wait(&mut feed, &mut listed, &chat, owes_look).await {
                    Woke::Look => owes_look = true,
                    Woke::Again => break,
                }
            }
        }
    }

    /// At most one look a second, so at most one event.
    async fn pace(&self) {
        if let Some(at) = self.looked_at {
            sleep_until(at + PANEL_EVENT_INTERVAL).await;
        }
    }

    async fn wait(
        &self,
        feed: &mut Option<Box<dyn DesktopFeed>>,
        listed: &mut broadcast::Receiver<ChatChange>,
        chat: &ChatRef,
        owes_look: bool,
    ) -> Woke {
        let is_live = feed.is_some();
        let changed = async {
            match feed {
                Some(feed) => feed.changed().await,
                None => std::future::pending().await,
            }
        };
        let due = self
            .looked_at
            .map_or_else(Instant::now, |at| at + PANEL_EVENT_INTERVAL);
        tokio::select! {
            () = self.panels.told.notified() => Woke::Look,
            is_changed = changed => if is_changed { Woke::Look } else { Woke::Again },
            () = comes_to_run(listed, chat), if !is_live => Woke::Again,
            () = sleep_until(due), if owes_look => Woke::Look,
        }
    }

    /// Tells the phone what of `chat`'s panel differs from what it holds; true when parts are
    /// left for the next event.
    async fn look(&mut self, chat: &ChatRef) -> bool {
        let panels = &self.panels;
        let _turn = panels.turn.lock().await;
        self.looked_at = Some(Instant::now());
        let Some(held) = panels.held_of(chat) else {
            return false;
        };
        let now = panels.read(chat).await;
        let parts = changed(&held, &now);
        if parts.is_empty() {
            return false;
        }
        let (parts, is_left) = one_event(chat, parts);
        let Some(changes) = panels.told_phone(chat, parts, now) else {
            return false;
        };
        if self.sender.send(changes).is_ok() {
            self.wake.wake();
        }
        is_left
    }
}

/// Once `chat` may have come to run, or which do is not known.
async fn comes_to_run(listed: &mut broadcast::Receiver<ChatChange>, chat: &ChatRef) {
    loop {
        match listed.recv().await {
            Ok(ChatChange::Listed(entry))
                if entry.chat.session.eq_ignore_ascii_case(&chat.session) =>
            {
                return;
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(_)) => return,
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}
