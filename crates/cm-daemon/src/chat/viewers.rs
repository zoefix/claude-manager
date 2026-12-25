//! Who watches a conversation (stage2.md, 檢視者與卡片): a desktop window's place (a tab, or
//! the list's preview) or a phone, with what its `chat.hello` gave it. A desktop place has the
//! same id every time it watches, so that a card's `answered` tells the window it came from.
//! While a viewer watches a conversation it is counted there, and on the conversation's host
//! for the idle rule.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cm_proto::chat::{Capability, ChatOpened, ChatRef, StreamRedaction, ViewerKind, ViewerRef};
use cm_proto::{ApiError, ViewerPlace};
use tokio::time::Instant;

use super::queue::{ChatPush, Outbox, Pushes};
use crate::chat_host::{ChatViewerSeat, Host};

static NEXT_STREAM: AtomicU64 = AtomicU64::new(1);

/// The daemon's own id among the viewers.
const DAEMON: &str = "daemon";

/// A new number for a connection or a stream, unique in this daemon.
pub(crate) fn next_number() -> u64 {
    NEXT_STREAM.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewerOrigin {
    /// A window of this computer's app: on its request connection, and on a `chat.watch` stream
    /// once it watches.
    Desktop {
        connection: u64,
        stream: Option<u64>,
    },
    /// A paired phone, by its id.
    Phone { phone: String },
    /// A plugin, by its own calls: it starts and drives only the conversations it opened, which
    /// the engine treats as a phone's (`crate::chat::plugin_chats`).
    Plugin { plugin: Arc<cm_proto::PluginActor> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Viewer {
    pub(crate) id: String,
    pub(crate) origin: ViewerOrigin,
    /// What the daemon's `chat.hello` answer gave it.
    pub(crate) capabilities: Vec<Capability>,
    /// A phone's name as it was paired.
    pub(crate) name: Option<String>,
}

fn place_name(place: ViewerPlace) -> &'static str {
    match place {
        ViewerPlace::Tab => "tab",
        ViewerPlace::Preview => "preview",
    }
}

impl Viewer {
    /// The window place `window`, `place` watching on stream connection `stream`.
    pub(crate) fn window(
        window: &str,
        place: ViewerPlace,
        stream: u64,
        capabilities: Vec<Capability>,
    ) -> Self {
        Self {
            id: format!("{window}:{}", place_name(place)),
            origin: ViewerOrigin::Desktop {
                connection: stream,
                stream: Some(stream),
            },
            capabilities,
            name: None,
        }
    }

    /// The desktop as a request connection names it: the window place a command says it came
    /// from, which only a desktop's own id may be.
    pub(crate) fn desktop(
        connection: u64,
        named: Option<&str>,
        capabilities: Vec<Capability>,
    ) -> Result<Self, ApiError> {
        let id = match named {
            Some(named) if is_window_place(named) => named.to_owned(),
            Some(_) => return Err(ApiError::invalid_request("viewer is not a window's place")),
            None => "desktop".to_owned(),
        };
        Ok(Self {
            id,
            origin: ViewerOrigin::Desktop {
                connection,
                stream: None,
            },
            capabilities,
            name: None,
        })
    }

    /// The daemon itself, sending a conversation it runs its messages (`crate::crew::lead`,
    /// `crate::crew::engine`): nothing a viewer of the app could not send.
    pub(crate) fn daemon() -> Self {
        Self {
            id: DAEMON.to_owned(),
            origin: ViewerOrigin::Desktop {
                connection: 0,
                stream: None,
            },
            capabilities: vec![Capability::Queue, Capability::Images],
            name: None,
        }
    }

    pub(crate) fn phone(phone: &str, name: Option<String>, capabilities: Vec<Capability>) -> Self {
        Self {
            id: format!("phone-{phone}"),
            origin: ViewerOrigin::Phone {
                phone: phone.to_owned(),
            },
            capabilities,
            name,
        }
    }

    /// A plugin, with what its connection was given.
    pub(crate) fn plugin(
        plugin: Arc<cm_proto::PluginActor>,
        capabilities: Vec<Capability>,
    ) -> Self {
        Self {
            id: format!("plugin-{}", plugin.id),
            name: Some(plugin.name.clone()),
            origin: ViewerOrigin::Plugin { plugin },
            capabilities,
        }
    }

    pub(crate) fn kind(&self) -> ViewerKind {
        match self.origin {
            ViewerOrigin::Desktop { .. } => ViewerKind::Desktop,
            ViewerOrigin::Phone { .. } | ViewerOrigin::Plugin { .. } => ViewerKind::Phone,
        }
    }

    /// The plugin this viewer is, if it is one.
    pub(crate) fn as_plugin(&self) -> Option<&Arc<cm_proto::PluginActor>> {
        match &self.origin {
            ViewerOrigin::Plugin { plugin } => Some(plugin),
            _ => None,
        }
    }

    pub(crate) fn is_desktop(&self) -> bool {
        self.kind() == ViewerKind::Desktop
    }

    /// A person's phone, which goes on calling a conversation what it opened it by.
    pub(super) fn is_phone(&self) -> bool {
        matches!(self.origin, ViewerOrigin::Phone { .. })
    }

    /// The person, in a window or on a phone: not a plugin, nor the daemon itself.
    pub(crate) fn is_person(&self) -> bool {
        self.as_plugin().is_none() && self.id != DAEMON
    }

    pub(crate) fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub(crate) fn reference(&self) -> ViewerRef {
        ViewerRef {
            id: self.id.clone(),
            name: self.name.clone(),
        }
    }
}

fn is_window_place(id: &str) -> bool {
    id.rsplit_once(':')
        .is_some_and(|(window, place)| !window.is_empty() && matches!(place, "tab" | "preview"))
}

/// How many viewers each conversation has, how many of them are the app's windows, and since
/// when one has none.
#[derive(Default)]
pub(crate) struct Watchers {
    counts: Mutex<HashMap<ChatRef, Count>>,
}

#[derive(Debug, Clone, Copy)]
struct Count {
    viewers: usize,
    desktops: usize,
    /// When the last one left.
    since: Instant,
}

impl Watchers {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ChatRef, Count>> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Since when `chat` has had no viewer; `None` while it has one. One never watched counts
    /// from `fallback`.
    pub(crate) fn unwatched_since(&self, chat: &ChatRef, fallback: Instant) -> Option<Instant> {
        match self.lock().get(chat) {
            Some(count) if count.viewers > 0 => None,
            Some(count) => Some(count.since),
            None => Some(fallback),
        }
    }

    /// Whether a window of this computer's app watches `chat` now.
    pub(crate) fn is_on_desktop(&self, chat: &ChatRef) -> bool {
        self.lock()
            .get(chat)
            .is_some_and(|count| count.desktops > 0)
    }

    pub(crate) fn forget(&self, chat: &ChatRef) {
        self.lock().remove(chat);
    }

    fn add(&self, chat: &ChatRef, is_desktop: bool) {
        let mut counts = self.lock();
        let count = counts.entry(chat.clone()).or_insert(Count {
            viewers: 0,
            desktops: 0,
            since: Instant::now(),
        });
        count.viewers += 1;
        count.desktops += usize::from(is_desktop);
    }

    fn remove(&self, chat: &ChatRef, is_desktop: bool) {
        if let Some(count) = self.lock().get_mut(chat) {
            count.viewers = count.viewers.saturating_sub(1);
            count.desktops = count.desktops.saturating_sub(usize::from(is_desktop));
            if count.viewers == 0 {
                count.since = Instant::now();
            }
        }
    }
}

/// One viewer counted on one conversation, and on its host while that is live; both go when
/// it is dropped.
pub(crate) struct Watching {
    watchers: Weak<Watchers>,
    chat: ChatRef,
    is_desktop: bool,
    _seat: Option<ChatViewerSeat>,
}

impl Watching {
    pub(crate) fn new(
        watchers: &Arc<Watchers>,
        chat: ChatRef,
        host: Option<&Arc<Host>>,
        kind: ViewerKind,
    ) -> Self {
        let is_desktop = kind == ViewerKind::Desktop;
        watchers.add(&chat, is_desktop);
        Self {
            watchers: Arc::downgrade(watchers),
            chat,
            is_desktop,
            _seat: host.map(Host::chat_viewer),
        }
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(watchers) = self.watchers.upgrade() {
            watchers.remove(&self.chat, self.is_desktop);
        }
    }
}

/// A viewer's hold on a conversation: what it was given on opening, then its pushes, each
/// without what that viewer is not given (`cm_chat_proto::StreamRedaction`). Dropping it is the
/// viewer leaving.
pub(crate) struct Watch {
    pub(crate) viewer: String,
    pub(crate) opened: ChatOpened,
    pushes: Pushes,
    redaction: StreamRedaction,
    /// Keeps a conversation that pushes nothing open until the viewer leaves.
    _hold: Option<Outbox>,
}

impl Watch {
    pub(crate) fn new(
        viewer: &Viewer,
        mut opened: ChatOpened,
        pushes: Pushes,
        hold: Option<Outbox>,
    ) -> Self {
        let mut redaction = StreamRedaction::new(&viewer.capabilities);
        redaction.opened(&mut opened);
        Self {
            viewer: viewer.id.clone(),
            opened,
            pushes,
            redaction,
            _hold: hold,
        }
    }

    /// The next push; `None` once the conversation ended for this viewer.
    pub(crate) async fn next(&mut self) -> Option<ChatPush> {
        let mut push = self.pushes.next().await?;
        match &mut push {
            ChatPush::Opened(opened) => self.redaction.opened(opened),
            ChatPush::Events(batch) => self.redaction.batch(batch),
            _ => {}
        }
        Some(push)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_place_is_the_same_viewer_every_time() {
        let one = Viewer::window("main", ViewerPlace::Tab, 1, Vec::new());
        let again = Viewer::window("main", ViewerPlace::Tab, 9, Vec::new());
        assert_eq!(one.id, again.id);
        assert_eq!(one.id, "main:tab");
        let preview = Viewer::window("main", ViewerPlace::Preview, 1, Vec::new());
        assert_ne!(one.id, preview.id);
        assert!(Viewer::desktop(1, Some("main:preview"), Vec::new()).is_ok());
        assert!(Viewer::desktop(1, Some("phone-x"), Vec::new()).is_err());
        assert!(Viewer::desktop(1, Some(":tab"), Vec::new()).is_err());
    }

    #[test]
    fn a_window_and_a_phone_are_the_person_a_plugin_and_the_daemon_are_not() {
        let plugin = Arc::new(cm_proto::PluginActor {
            id: "p1".to_owned(),
            slug: "tidy".to_owned(),
            name: "Tidy".to_owned(),
        });
        assert!(Viewer::window("main", ViewerPlace::Tab, 1, Vec::new()).is_person());
        assert!(Viewer::phone("1", None, Vec::new()).is_person());
        assert!(!Viewer::plugin(plugin, Vec::new()).is_person());
        assert!(!Viewer::daemon().is_person());
    }

    #[tokio::test]
    async fn tells_a_window_watching_from_a_phone_watching() {
        let watchers = Arc::new(Watchers::default());
        let chat = ChatRef {
            instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
            session: "33333333-2222-4333-8444-555555555555".into(),
        };
        let phone = Watching::new(&watchers, chat.clone(), None, ViewerKind::Phone);
        assert!(!watchers.is_on_desktop(&chat));
        let window = Watching::new(&watchers, chat.clone(), None, ViewerKind::Desktop);
        assert!(watchers.is_on_desktop(&chat));
        drop(window);
        assert!(!watchers.is_on_desktop(&chat));
        assert!(watchers.unwatched_since(&chat, Instant::now()).is_none());
        drop(phone);
        assert!(watchers.unwatched_since(&chat, Instant::now()).is_some());
    }
}
