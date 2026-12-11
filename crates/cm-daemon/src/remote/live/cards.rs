//! The notifications each phone was sent that name something needing the person, by collapse
//! tag. The Live Activity's need says only what that notification said, and offers only its
//! answers (docs/live-activity.md, decision J): a phone not sent one gets no buttons.

use std::collections::HashMap;

use cm_remote::{PushMessage, PushMessageKind};

use crate::remote::secrets::PhoneId;

/// Tags kept per phone; the oldest go first.
const MAX_PER_PHONE: usize = 64;

#[derive(Default)]
pub(crate) struct LiveCards {
    cards: HashMap<PhoneId, HashMap<String, PushMessage>>,
}

impl LiveCards {
    /// `message` went to `phone` under `tag`: kept when it names a need, else it took the place
    /// of the one before.
    pub(crate) fn record(&mut self, phone: PhoneId, tag: String, message: PushMessage) {
        if !is_need(message.kind) {
            self.clear(phone, &tag);
            return;
        }
        let cards = self.cards.entry(phone).or_default();
        cards.insert(tag, message);
        while cards.len() > MAX_PER_PHONE {
            let Some(oldest) = cards
                .iter()
                .min_by_key(|(_, message)| message.created_at_millis)
                .map(|(tag, _)| tag.clone())
            else {
                break;
            };
            cards.remove(&oldest);
        }
    }

    /// What went out under `tag` was taken down, or never arrived.
    pub(crate) fn clear(&mut self, phone: PhoneId, tag: &str) {
        if let Some(cards) = self.cards.get_mut(&phone) {
            cards.remove(tag);
        }
    }

    pub(crate) fn of(&self, phone: PhoneId) -> HashMap<String, PushMessage> {
        self.cards.get(&phone).cloned().unwrap_or_default()
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.cards.remove(&phone);
    }
}

fn is_need(kind: PushMessageKind) -> bool {
    kind.has_card()
        || matches!(
            kind,
            PushMessageKind::NeedsYou
                | PushMessageKind::CrewTask
                | PushMessageKind::CrewGoal
                | PushMessageKind::CrewWorker
        )
}
