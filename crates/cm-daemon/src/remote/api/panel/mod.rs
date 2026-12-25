//! What the computer's app shows beside a conversation, as a phone reads it (`remote.md`,
//! 第二期契約): `chat.panel` whole, `chat.watchPanel`'s changes, `chat.panelRefresh`. The panel is
//! made field by field from the desktop's own ([`made`]); what the phone was last given is kept
//! here, so that the watch tells it only what differs from that, and a read of the whole starts
//! the count over. One look at a time, a read's or the watch's.

mod fit;
mod made;
mod parts;
mod route;
mod watch;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_chat_proto::desktop::DesktopRefresh;
use cm_chat_proto::{Capability, ChatRef};
use cm_model::Provider;
use cm_remote::Message;
use cm_remote::api::{
    ApiError, ApiResponse, ChatPanel, Done, GetChatPanel, Method, PanelChanges, PanelPart,
    PanelRefreshPart, RefreshChatPanel, Streams, WatchChatPanel,
};
use tokio::sync::{Notify, mpsc};
use tokio::task::AbortHandle;

use super::chats::Chats;
use super::errors::to_phone;
use super::events::message_len;
use super::gate;
use super::session::{Given, Session, allowed_now, given_now};
use super::shown::Sight;
use super::whose::knows_codex;
use super::work::Job;
use crate::remote::service::Answer;

use made::panel_of;

/// What the phone holds of a panel, as far as this computer knows.
#[derive(Default)]
struct Held {
    /// Counts every panel and every change the phone was given.
    revision: u64,
    watched: Option<ChatRef>,
    /// The panel it was last given whole, with the changes given since.
    panel: Option<ChatPanel>,
}

/// One session's panels: what its reads and its watch share.
pub(super) struct Panels {
    chats: Arc<dyn Chats>,
    given: Given,
    held: Mutex<Held>,
    /// One look at a time.
    turn: tokio::sync::Mutex<()>,
    /// The watch looks again: another conversation, or a read of the whole.
    told: Notify,
}

impl Panels {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sight(&self) -> Sight {
        if given_now(&self.given).has(Capability::FullItems) {
            Sight::Full
        } else {
            Sight::Lines
        }
    }

    /// `chat`'s panel as it stands, as this phone gets it.
    async fn read(&self, chat: &ChatRef) -> ChatPanel {
        let desktop = self.chats.desktop(chat).await;
        let provider = match desktop {
            Some(_) => self.chats.provider_of(chat).await,
            // An empty panel, whoever it was with.
            None => Provider::Claude,
        };
        let panel = panel_of(chat.clone(), provider, desktop, self.sight());
        if knows_codex(&given_now(&self.given)) {
            return panel;
        }
        ChatPanel {
            modes: panel.modes.without_codex(),
            ..panel
        }
    }

    fn watched(&self) -> Option<ChatRef> {
        self.held().watched.clone()
    }

    /// What the phone holds of `chat`'s panel while it watches it.
    fn held_of(&self, chat: &ChatRef) -> Option<ChatPanel> {
        let held = self.held();
        if held.watched.as_ref() != Some(chat) {
            return None;
        }
        held.panel.clone().filter(|panel| panel.chat == *chat)
    }

    /// The phone is given `panel` whole: what the watch tells it from now on is against this,
    /// unless it watches another conversation.
    fn gave(&self, mut panel: ChatPanel) -> ChatPanel {
        let mut held = self.held();
        held.revision += 1;
        panel.revision = held.revision;
        if held
            .watched
            .as_ref()
            .is_none_or(|watched| *watched == panel.chat)
        {
            held.panel = Some(panel.clone());
        }
        panel
    }

    /// The phone is told `parts` of `chat`'s panel, which bring it to `now`; none once it no
    /// longer watches it.
    fn told_phone(
        &self,
        chat: &ChatRef,
        parts: Vec<PanelPart>,
        now: ChatPanel,
    ) -> Option<PanelChanges> {
        let mut held = self.held();
        let Held {
            revision, panel, ..
        } = &mut *held;
        let panel = panel.as_mut().filter(|panel| panel.chat == *chat)?;
        *revision += 1;
        let changes = PanelChanges {
            chat: chat.clone(),
            revision: *revision,
            parts,
        };
        // A reload: whatever the phone held, it reads the whole again.
        if !panel.apply(changes.clone()) {
            *panel = now;
            panel.revision = *revision;
        }
        Some(changes)
    }
}

/// A session's `chat.watchPanel`, while it watches.
struct Watching {
    receiver: mpsc::UnboundedReceiver<PanelChanges>,
    task: AbortHandle,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
pub(crate) struct PanelSession {
    panels: Option<Arc<Panels>>,
    watching: Option<Watching>,
}

fn refreshed(part: PanelRefreshPart) -> DesktopRefresh {
    match part {
        PanelRefreshPart::Usage => DesktopRefresh::Usage,
        PanelRefreshPart::Context => DesktopRefresh::Context,
        PanelRefreshPart::Mcp => DesktopRefresh::Mcp,
        PanelRefreshPart::Commands => DesktopRefresh::Commands,
        PanelRefreshPart::Modes => DesktopRefresh::Modes,
    }
}

impl Session {
    fn panels(&mut self) -> Arc<Panels> {
        let chats = &self.shared.chats;
        let given = &self.given;
        Arc::clone(self.panel.panels.get_or_insert_with(|| {
            Arc::new(Panels {
                chats: Arc::clone(chats),
                given: Arc::clone(given),
                held: Mutex::default(),
                turn: tokio::sync::Mutex::new(()),
                told: Notify::new(),
            })
        }))
    }

    /// `chat.panel`: what the watch tells from now on is against this.
    pub(super) fn serve_panel(&mut self, get: GetChatPanel) -> Result<ApiResponse, ApiError> {
        let panels = self.panels();
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::ChatPanel)?;
            let panel = {
                let _turn = panels.turn.lock().await;
                panels.gave(panels.read(&get.chat).await)
            };
            panels.told.notify_one();
            Ok(Answer::ready(ApiResponse::ChatPanel(panel)))
        })))
    }

    /// `chat.panelRefresh`: the new part comes on the watch.
    pub(super) fn serve_refresh_panel(
        &mut self,
        refresh: RefreshChatPanel,
    ) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let viewer = self.viewer();
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::RefreshPanel)?;
            chats
                .refresh(&viewer, &refresh.chat, refreshed(refresh.part))
                .await
                .map_err(|error| to_phone(&error))?;
            Ok(Answer::ready(ApiResponse::RefreshPanel(Done {})))
        })))
    }

    /// `chat.watchPanel`: one watch a session; asked again, it follows the conversation asked.
    pub(super) fn serve_watch_panel(&mut self, request: &WatchChatPanel) -> Result<(), ApiError> {
        let panels = self.panels();
        panels.held().watched = Some(request.chat.clone());
        if self.panel.watching.is_none() {
            let (receiver, task) =
                watch::start(Arc::clone(&panels), &mut self.work, self.wake.clone());
            self.panel.watching = Some(Watching { receiver, task });
        }
        panels.told.notify_one();
        Ok(())
    }

    pub(super) fn serve_unwatch_panel(&mut self) {
        self.panel.watching = None;
        if let Some(panels) = &self.panel.panels {
            panels.held().watched = None;
        }
    }

    /// The watch's changes as they go out: `reload` instead while the phone lags.
    pub(super) fn take_panel_events(
        &mut self,
        streams: &mut Streams,
        queued_bytes: usize,
    ) -> Vec<Message> {
        // The dispatcher closed it, as without the switch to view.
        if !streams.is_watching_panel() {
            if self.panel.watching.is_some() {
                self.serve_unwatch_panel();
            }
            return Vec::new();
        }
        let Some(watching) = &mut self.panel.watching else {
            return Vec::new();
        };
        let mut messages: Vec<Message> = Vec::new();
        while let Ok(changes) = watching.receiver.try_recv() {
            let queued = queued_bytes + messages.iter().map(message_len).sum::<usize>();
            match streams.panel_event(&changes, queued) {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "a panel's changes did not fit"),
            }
        }
        messages
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
