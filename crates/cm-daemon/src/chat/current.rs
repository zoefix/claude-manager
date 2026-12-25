//! Where a live conversation stands now, for this computer's own remote control of it: the
//! second check of a phone's command and what its pushes say. In process only; no IPC method
//! gives it, and nothing here is redacted, so a caller that sends any of it on says what.

use cm_chat::conversation::WaitingMessage;
use cm_model::Provider;
use cm_proto::ApiError;
use cm_proto::chat::{
    CardAsk, CardState, CardWords, ChatControls, ChatImage, ChatItem, ChatOpened, ChatRef,
    ChatStatus, ItemBody, OpenChat, PermissionModeId, QueuedMessage, Timestamp,
};

use super::last_line::last_line;
use super::service::{ChatService, Found, gone};

/// A conversation as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatNow {
    /// The conversation it is now: after a `/clear` or a fork's naming, the one that goes on.
    pub chat: ChatRef,
    pub provider: Provider,
    pub title: String,
    /// The folder it works in, as Linux names it.
    pub folder: String,
    pub status: ChatStatus,
    pub mode: Option<PermissionModeId>,
    pub model: Option<String>,
    /// The modes and models it offers, and any switch under way.
    pub controls: ChatControls,
    /// Cards waiting for an answer, in the order they came.
    pub cards: Vec<WaitingCard>,
    /// The cards among its newest items that no longer wait, by their items' ids.
    pub settled: Vec<String>,
    /// The queue, oldest first, each message whole.
    pub queued: Vec<QueuedWhole>,
    /// The last line of the agent's newest words that says anything, plain.
    pub last_line: Option<String>,
    /// Whether any viewer watches it now.
    pub is_watched: bool,
}

/// A card waiting for an answer, by its item's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingCard {
    pub card: String,
    pub ask: CardAsk,
    /// What of that is in the computer's own words, by codes.
    pub words: Vec<CardWords>,
    /// When it came.
    pub since: Timestamp,
}

/// A queued message by its entry's id, its text whole.
#[derive(Clone, PartialEq, Eq)]
pub struct QueuedWhole {
    pub id: String,
    pub text: String,
    pub images: Vec<ChatImage>,
}

impl std::fmt::Debug for QueuedWhole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedWhole")
            .field("id", &self.id)
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl ChatService {
    /// Why `chat`'s program could not start, when that is its engine's sign-in, which waits for
    /// the person (`crate::engines`).
    pub(crate) fn engine_refusal(&self, chat: &ChatRef) -> Option<ApiError> {
        let Found::Live(live) = self.find(&self.resolve(chat)) else {
            return None;
        };
        live.host
            .terminal_failure()
            .filter(|error| crate::engines::choice::is_refusal(error.code))
    }

    /// Why one of `chat`'s programs could not start, or broke.
    pub(crate) fn failure(&self, chat: &ChatRef) -> Option<ApiError> {
        let Found::Live(live) = self.find(&self.resolve(chat)) else {
            return None;
        };
        let bridge = || live.host.bridge_failure();
        live.host.terminal_failure().or_else(bridge)
    }

    /// Where the live conversation `chat` stands now.
    pub(crate) async fn current(&self, chat: &ChatRef) -> Result<ChatNow, ApiError> {
        let chat = self.resolve(chat);
        let live = self.live(&chat)?;
        let request = OpenChat {
            chat,
            epoch: None,
            after: None,
        };
        let opened = live.runner.open(request).await.map_err(gone)?;
        let ChatOpened::Snapshot(snapshot) = opened.opened else {
            return Err(ApiError::internal("the conversation gave no snapshot"));
        };
        let waiting = live.runner.waiting().await.map_err(gone)?;
        let is_watched = self
            .watchers
            .unwatched_since(&snapshot.chat, tokio::time::Instant::now())
            .is_none();
        Ok(ChatNow {
            cards: waiting_cards(&snapshot.items),
            settled: settled_cards(&snapshot.items),
            queued: whole(&snapshot.queue, waiting),
            last_line: last_line(&snapshot.items),
            mode: snapshot.controls.mode,
            model: snapshot.controls.model.clone(),
            controls: snapshot.controls,
            title: snapshot.title,
            folder: snapshot.cwd,
            chat: snapshot.chat,
            provider: live.host.provider,
            status: snapshot.status,
            is_watched,
        })
    }
}

/// The queue as viewers see it, each message with its whole text. One the engine no longer
/// holds whole keeps what viewers see.
fn whole(queue: &[QueuedMessage], mut waiting: Vec<WaitingMessage>) -> Vec<QueuedWhole> {
    queue
        .iter()
        .map(|queued| {
            let held = waiting
                .iter()
                .position(|message| message.key == queued.key)
                .map(|at| waiting.remove(at));
            match held {
                Some(message) => QueuedWhole {
                    id: queued.id.clone(),
                    text: message.text,
                    images: message.images,
                },
                None => QueuedWhole {
                    id: queued.id.clone(),
                    text: queued.text.clone(),
                    images: queued.images.clone(),
                },
            }
        })
        .collect()
}

pub(super) fn waiting_cards(items: &[ChatItem]) -> Vec<WaitingCard> {
    let mut cards: Vec<WaitingCard> = items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Card(card) if card.state == CardState::Pending => Some(WaitingCard {
                card: item.id.clone(),
                ask: card.ask.clone(),
                words: card.words.clone(),
                since: item.at,
            }),
            _ => None,
        })
        .collect();
    cards.sort_by_key(|card| card.since);
    cards
}

fn settled_cards(items: &[ChatItem]) -> Vec<String> {
    items
        .iter()
        .filter(
            |item| matches!(&item.body, ItemBody::Card(card) if card.state != CardState::Pending),
        )
        .map(|item| item.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::limits::{MAX_LINE_CHARS, cut_chars};

    use super::*;

    fn item(id: &str, at: &str, body: ItemBody) -> ChatItem {
        ChatItem {
            id: id.into(),
            order: 1,
            at: at.parse().unwrap(),
            fallback: None,
            body,
        }
    }

    fn assistant(text: &str) -> ItemBody {
        ItemBody::Assistant {
            text: text.into(),
            text_total: None,
            is_streaming: false,
        }
    }

    fn card(state: CardState) -> ItemBody {
        ItemBody::Card(Box::new(cm_proto::chat::Card {
            ask: CardAsk::Question {
                questions: Vec::new(),
                is_in_passing: false,
            },
            state,
            words: Vec::new(),
        }))
    }

    #[test]
    fn reads_the_waiting_cards_and_the_last_line_said() {
        let items = [
            item(
                "a1",
                "2026-11-21T08:00:00Z",
                assistant("First.\n\nThen the end.  \n"),
            ),
            item("c2", "2026-11-21T08:02:00Z", card(CardState::Pending)),
            item("c1", "2026-11-21T08:01:00Z", card(CardState::Pending)),
            item("c0", "2026-11-21T08:00:30Z", card(CardState::Cancelled)),
            item("a2", "2026-11-21T08:03:00Z", assistant("   ")),
        ];
        let found = waiting_cards(&items);
        let cards: Vec<&str> = found.iter().map(|card| card.card.as_str()).collect();
        assert_eq!(cards, ["c1", "c2"], "oldest first, waiting only");
        assert_eq!(settled_cards(&items), ["c0"]);
        assert_eq!(last_line(&items).as_deref(), Some("Then the end."));
        let long = "x".repeat(MAX_LINE_CHARS + 50);
        let cut = last_line(&[item("a", "2026-11-21T08:00:00Z", assistant(&long))]).unwrap();
        assert_eq!(cut.chars().count(), cm_proto::chat::limits::MAX_LINE_CHARS);
        assert_eq!(last_line(&[]), None);
    }

    #[test]
    fn a_waiting_card_keeps_what_it_says_by_codes() {
        let words = vec![CardWords {
            code: Some("codex_card_connects".into()),
            params: std::collections::BTreeMap::new(),
            text: "Codex 要连到 example.com。".into(),
            place: None,
        }];
        let mut asked = card(CardState::Pending);
        if let ItemBody::Card(card) = &mut asked {
            card.words.clone_from(&words);
        }
        let found = waiting_cards(&[item("c1", "2026-11-21T08:00:00Z", asked)]);
        assert_eq!(found[0].words, words);
    }

    #[test]
    fn the_queue_comes_whole_by_key() {
        let shown = |id: &str, key: &str, text: &str| QueuedMessage {
            stage: None,
            id: id.into(),
            key: key.into(),
            text: text.into(),
            images: Vec::new(),
            is_failed: false,
        };
        let long = "長".repeat(5000);
        let queue = [
            shown("q1", "k1", cut_chars(&long, 2000)),
            shown("q2", "k2", "short"),
        ];
        let held = vec![WaitingMessage {
            key: "k1".into(),
            text: long.clone(),
            images: Vec::new(),
            is_held: false,
        }];
        let queued = whole(&queue, held);
        assert_eq!(queued[0].id, "q1");
        assert_eq!(queued[0].text, long, "the whole text, not the preview");
        assert_eq!(
            queued[1].text, "short",
            "what viewers see when nothing more is held"
        );
        assert!(!format!("{:?}", queued[0]).contains('長'));
    }
}
