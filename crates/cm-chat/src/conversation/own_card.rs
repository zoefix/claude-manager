//! Cards of the daemon's own: what it asks the person about a conversation, and the agent knows
//! nothing of. The daemon puts one up, takes the answer itself and says how the card stands then.
//! Nothing of the agent's waits for it, and a turn's end leaves it as it is: only the end of the
//! conversation settles it, or a `/clear`. Of the agent's cards the daemon says this alone: that a
//! sub-session one asks for is being started (`translate::starting`).

use cm_chat_proto::desktop::DesktopCardInput;
use cm_chat_proto::limits::{bound_tool_input, encoded_len};
use cm_chat_proto::{Card, CardState, CardWords, ChatNeed, ItemBody};
use serde_json::{Value, json};

use super::items::{Entry, Items};
use super::{Conversation, new_item};
use crate::codex::CARD_WORDS;
use crate::translate::{is_starting, need_of};

/// How the item of each of them begins, as no item of an agent's does.
pub const OWN_CARD: &str = "own-";

/// A card of the daemon's own, as it stands now; or an agent's start card, being carried out.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnCard {
    /// Its item's, from [`OWN_CARD`] on for one of the daemon's own.
    pub id: String,
    pub card: Card,
}

impl OwnCard {
    /// Its row among `items`, new or as it is to stand now. None for one that stands so already,
    /// for one that is not there and waits no more, and for a start card that waits no longer.
    pub(crate) fn among(self, items: &Items) -> Option<Entry> {
        let is_waiting = self.card.state == CardState::Pending;
        let starts = is_starting(&self.card);
        let mut entry = Entry::new(new_item(self.id, ItemBody::Card(Box::new(self.card))));
        entry.is_own = true;
        let is_told = match items.get(&entry.item.id) {
            Some(there) if there.is_own => there.item.body != entry.item.body,
            Some(there) => there.is_waiting_card() && starts,
            None => is_waiting,
        };
        is_told.then_some(entry)
    }
}

/// What a card says by codes, as the desktop reads it beside the card.
fn told(words: &[CardWords]) -> Value {
    let line = |line: &CardWords| {
        let mut told = json!({ "text": line.text });
        if let Some(code) = &line.code {
            told["code"] = json!(code);
            told["params"] = json!(line.params);
        }
        told
    };
    words.iter().map(line).collect()
}

impl Items {
    fn own_cards(&self) -> impl Iterator<Item = (&Entry, &Card)> {
        let own = self.iter().filter(|entry| entry.is_own);
        own.filter_map(|entry| match &entry.item.body {
            ItemBody::Card(card) => Some((entry, &**card)),
            _ => None,
        })
    }

    /// Those that wait for the person.
    pub(crate) fn own_waiting(&self) -> Vec<OwnCard> {
        let waiting = self
            .own_cards()
            .filter(|(entry, _)| entry.is_waiting_card());
        waiting
            .map(|(entry, card)| OwnCard {
                id: entry.item.id.clone(),
                card: card.clone(),
            })
            .collect()
    }

    /// What the daemon itself needs the person for.
    pub(crate) fn own_need(&self) -> Option<ChatNeed> {
        self.own_cards()
            .filter(|(entry, _)| entry.is_waiting_card())
            .find_map(|(_, card)| need_of(&card.ask))
    }

    /// What the daemon's own cards say by codes, the answered ones too, within `room` bytes. One
    /// there is no room for says the same in Chinese.
    pub(crate) fn own_words(&self, room: usize) -> Vec<DesktopCardInput> {
        let mut left = room;
        let mut inputs = Vec::new();
        for (entry, card) in self.own_cards() {
            let words = told(&card.words);
            if card.words.is_empty() || bound_tool_input(&words) != words {
                continue;
            }
            let input = DesktopCardInput {
                card: format!("{}{CARD_WORDS}", entry.item.id),
                input: Some(words),
                can_remember: false,
            };
            let size = encoded_len(&input).unwrap_or(usize::MAX);
            if size < left {
                left -= size + 1;
                inputs.push(input);
            }
        }
        inputs
    }
}

impl Conversation {
    pub(super) fn on_own_card(&mut self, own: OwnCard) {
        if self.is_ended() {
            return;
        }
        let Some(entry) = own.among(&self.items) else {
            return;
        };
        let id = entry.item.id.clone();
        if self.items.contains(&id) {
            self.change_item(&id, |there| there.item.body = entry.item.body);
        } else {
            // What is being said meanwhile goes on above it.
            self.add_entry(entry, false);
        }
    }

    /// Nobody will answer the daemon's own cards here any more; whether one waited.
    pub(super) fn cancel_own_cards(&mut self) -> bool {
        let waiting = self.items.own_waiting();
        for own in &waiting {
            self.change_item(&own.id, |entry| {
                if let ItemBody::Card(card) = &mut entry.item.body {
                    card.state = CardState::Cancelled;
                }
            });
        }
        !waiting.is_empty()
    }
}
