//! Notifications as the subsystem's task sends them: the chat service's changes go through the
//! policy, each phone that may hear of one gets it at the pace's rate, sealed with its push
//! key, and the server's answer comes back. Push keys rotate inside sessions.

use std::sync::Arc;

use cm_chat_proto::{Card, ChatNeed, ChatRef, Provider, Timestamp};
use cm_remote::api::{NotificationKind, SeenDigest};
use cm_remote::{PushMessage, PushMessageKind, PushTarget, PushTrigger};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::{Actor, Internal};
use crate::remote::api::whose::is_told_to_all;
use crate::remote::api::{ChatChange, ChatState, Notified, gate};
use crate::remote::push::policy::Happened;
use crate::remote::push::send::{
    FAILED_TTL, FINISHED_TTL, NEEDS_YOU_TTL, OutgoingPush, PushKind, PushRefusal, WITHDRAW_TTL,
};
use crate::remote::push::{Held, Pending, Trigger, allow, collapse, words};
use crate::remote::secrets::PhoneId;

use super::link::short_phone;
use super::push_prefs::prefs_of;
use super::quota::knows;

/// The push state of a phone the server said has no push token.
pub(super) const UNREGISTERED: &str = "unregistered";

impl Actor {
    pub(super) fn on_chat_change(
        &mut self,
        change: Result<ChatChange, broadcast::error::RecvError>,
    ) {
        let now = Instant::now();
        match change {
            Ok(ChatChange::Listed(entry)) => {
                let chat = entry.chat.clone();
                // What `/clear` went on from is done with, as one no longer live.
                for session in &entry.previous {
                    let before = ChatRef {
                        instance: chat.instance,
                        session: session.clone(),
                    };
                    if self.pushes.entries.contains_key(&before) {
                        self.on_gone(&before, now);
                    }
                }
                let happened = self.pushes.policy.observe(&entry, now);
                self.pushes.entries.insert(chat.clone(), *entry);
                for happened in happened {
                    self.on_happened(&chat, happened, now);
                }
            }
            Ok(ChatChange::Gone(chat)) => self.on_gone(&chat, now),
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "notifications missed conversation changes");
            }
            Err(broadcast::error::RecvError::Closed) => self.chat_changes = None,
        }
        self.poke_live();
    }

    fn on_gone(&mut self, chat: &ChatRef, now: Instant) {
        for happened in self.pushes.policy.gone(chat) {
            self.on_happened(chat, happened, now);
        }
        self.pushes.entries.remove(chat);
    }

    fn on_happened(&mut self, chat: &ChatRef, happened: Happened, now: Instant) {
        match happened {
            Happened::Finished => self.notify(chat, Trigger::Finished, now),
            Happened::Failed => self.notify(chat, Trigger::Failed, now),
            Happened::Settled => self.withdraw(chat, now),
        }
    }

    pub(super) fn tick_pushes(&mut self, now: Instant) {
        for chat in self.pushes.policy.due(now) {
            if self.pushes.policy.still_needs(&chat) {
                self.notify(&chat, Trigger::NeedsYou, now);
            }
        }
        self.tick_crew(now);
        for (phone, _, held) in self.pushes.throttle.due(now) {
            match held {
                Held::Chat(pending) => self.push_soon(phone, pending),
                Held::Crew(pending) => self.push_crew_soon(phone, pending),
            }
        }
        let dropped = self.pushes.throttle.take_dropped();
        if dropped > 0 {
            tracing::info!(dropped, "notifications over a phone's day were dropped");
        }
    }

    /// Whether a phone shows `chat` in the foreground over a session that still lasts. By its
    /// session alone: a phone may name it under another account that shares its folder.
    fn is_shown_on_a_phone(&self, chat: &ChatRef) -> bool {
        self.peers.iter().any(|(phone, peer)| {
            peer.is_connected()
                && self
                    .shared
                    .notes
                    .visible(*phone)
                    .chat
                    .is_some_and(|shown| shown.session == chat.session)
        })
    }

    /// The phones a notification may go to: paired, with a push token as far as is known.
    pub(super) fn push_phones(&self) -> Vec<PhoneId> {
        let Some(pairings) = self.pairings() else {
            return Vec::new();
        };
        self.rows
            .iter()
            .filter(|(phone, row)| {
                row.push_state != UNREGISTERED && pairings.phones.contains_key(phone)
            })
            .map(|(phone, _)| *phone)
            .collect()
    }

    pub(super) fn tag_of(&self, chat: &ChatRef) -> Option<String> {
        let pairings = self.pairings()?;
        let subject = subject_of(chat);
        Some(collapse::collapse_tag(
            pairings.collapse_salt.as_slice(),
            &pairings.computer_id,
            &subject,
        ))
    }

    fn notify(&mut self, chat: &ChatRef, trigger: Trigger, now: Instant) {
        if self.is_shown_on_a_phone(chat) {
            return;
        }
        // A conversation that needs the person reaches the phones even while they sit at the
        // computer (decided 2026-11-23); only news of a turn waits for them to look away.
        if trigger != Trigger::NeedsYou && self.desk.is_watching(chat) {
            return;
        }
        let Some(tag) = self.tag_of(chat) else {
            return;
        };
        let is_told_to_all = is_told_to_all(self.shared.machine.as_ref(), chat.instance);
        for phone in self.push_phones() {
            let hears_of_it = is_told_to_all || self.knows_codex(phone);
            if !hears_of_it || !self.wants(phone, trigger) {
                continue;
            }
            let pending = Pending {
                chat: chat.clone(),
                trigger,
            };
            let held = Held::Chat(pending);
            if let Some(Held::Chat(pending)) =
                self.pushes.throttle.offer(phone, tag.clone(), held, now)
            {
                self.push_soon(phone, pending);
            }
        }
    }

    pub(super) fn knows_codex(&self, phone: PhoneId) -> bool {
        self.rows
            .get(&phone)
            .is_some_and(|row| knows(&row.features, cm_model::Provider::Codex))
    }

    /// Whom a notification of `provider` is said to be from: an older app is told nothing it does
    /// not know.
    pub(super) fn provider_for(&self, phone: PhoneId, provider: Provider) -> Provider {
        if self.knows_codex(phone) {
            provider
        } else {
            Provider::Claude
        }
    }

    /// Whether `phone` takes notifications of this kind at all, so that one it would not get
    /// does not count against its pace.
    fn wants(&self, phone: PhoneId, trigger: Trigger) -> bool {
        let kind = match trigger {
            Trigger::NeedsYou => NotificationKind::NeedsYou,
            Trigger::Finished => NotificationKind::Finished,
            Trigger::Failed => NotificationKind::Failed,
            Trigger::Withdraw => return true,
        };
        let Some(row) = self.rows.get(&phone) else {
            return false;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        prefs.wants(kind)
            && self
                .capabilities(phone)
                .contains(cm_remote::api::PhoneCapability::View)
    }

    /// Takes down what went out about `chat`, from the phones it went to only.
    fn withdraw(&mut self, chat: &ChatRef, now: Instant) {
        let Some(tag) = self.tag_of(chat) else {
            return;
        };
        let delivered = self.pushes.delivered.get(&tag).cloned().unwrap_or_default();
        let phones: Vec<PhoneId> = self.rows.keys().copied().collect();
        for phone in phones {
            self.shared.notes.clear_notified(phone, chat);
            self.live.cards.clear(phone, &tag);
            let has_push = self
                .rows
                .get(&phone)
                .is_some_and(|row| row.push_state != UNREGISTERED);
            if !delivered.contains(&phone) || !has_push {
                self.pushes.throttle.drop_held(phone, &tag);
                continue;
            }
            let pending = Pending {
                chat: chat.clone(),
                trigger: Trigger::Withdraw,
            };
            let held = Held::Chat(pending);
            if let Some(Held::Chat(pending)) =
                self.pushes.throttle.offer(phone, tag.clone(), held, now)
            {
                self.push_soon(phone, pending);
            }
        }
    }

    /// Sends `pending` to `phone` once where its conversation stands is read; a withdrawal needs
    /// none of it.
    fn push_soon(&mut self, phone: PhoneId, pending: Pending) {
        if pending.trigger == Trigger::Withdraw {
            self.push_to(phone, &pending, None);
            return;
        }
        let chats = Arc::clone(&self.shared.chats);
        let titles = Arc::clone(self.shared.lists.titles());
        let internal = self.internal.clone();
        tokio::spawn(async move {
            // Its title as its row in the account's list has it now.
            titles.ready([pending.chat.instance]).await;
            let state = chats.current(&pending.chat).await.map(Box::new);
            let _ = internal.send(Internal::Stood {
                phone,
                pending,
                state,
            });
        });
    }

    /// Builds, seals and sends one notification to `phone`, as things stand now: `state` was
    /// read just before.
    pub(super) fn push_to(&mut self, phone: PhoneId, pending: &Pending, state: Option<&ChatState>) {
        let Some(tag) = self.tag_of(&pending.chat) else {
            return;
        };
        let was_delivered = self
            .pushes
            .delivered
            .get(&tag)
            .is_some_and(|phones| phones.contains(&phone));
        let mut trigger = pending.trigger;
        if trigger == Trigger::NeedsYou && !self.pushes.policy.still_needs(&pending.chat) {
            if !was_delivered {
                return;
            }
            trigger = Trigger::Withdraw;
        }
        if trigger == Trigger::Withdraw && !was_delivered {
            return;
        }
        let Some(row) = self.rows.get(&phone) else {
            return;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        let capabilities = self.capabilities(phone);
        let knows_codex = self.knows_codex(phone);
        let waiting = state
            .filter(|_| trigger == Trigger::NeedsYou)
            .and_then(|state| Some((state, state.first_card()?)))
            .map(|(state, waiting)| {
                let card = if knows_codex {
                    allow::as_notified(&waiting.card, state.provider, &state.folder)
                } else {
                    Card {
                        words: Vec::new(),
                        ..waiting.card.clone()
                    }
                };
                // Where Claude runs commands without asking, a phone without full access gets
                // 拒絕 only: its 允許 would just be refused.
                let mode = gate::mode_now(Some(state));
                let may_allow = allow::may_allow(&card)
                    && allow::allows_in_mode(&waiting.id, mode, &capabilities);
                (waiting, card, may_allow)
            });
        let line = state.and_then(|state| state.last_line.clone());
        let built_trigger = match (trigger, &waiting) {
            (Trigger::NeedsYou, Some((waiting, card, _))) => PushTrigger::Card {
                id: &waiting.id,
                card,
            },
            (Trigger::NeedsYou, None) => PushTrigger::NeedsYou,
            (Trigger::Finished, _) => PushTrigger::Finished {
                summary: line.as_deref(),
            },
            (Trigger::Failed, _) => PushTrigger::Failed {
                reason: line.as_deref(),
            },
            (Trigger::Withdraw, _) => PushTrigger::Withdraw,
        };
        let Some(pairings) = self.pairings() else {
            return;
        };
        let Some(keys) = pairings.phones.get(&phone) else {
            return;
        };
        let entry = self.pushes.entries.get(&pending.chat);
        // The title its row in the account's list has, in the phone's language.
        let language = crate::remote::list::words::Language::of(Some(&prefs.language));
        let titles = self.shared.lists.titles();
        let title = entry
            .map(|entry| titles.title(entry, language))
            .unwrap_or_default();
        // A card nobody answered in time moved to the terminal: the line says where it went.
        let is_moved = entry.is_some_and(|entry| {
            matches!(
                entry.need,
                Some(ChatNeed::Terminal {
                    is_expired: true,
                    ..
                })
            )
        });
        let provider = entry.map(|entry| entry.provider).unwrap_or_default();
        let conversation = uuid::Uuid::parse_str(&pending.chat.session)
            .ok()
            .map(uuid::Uuid::into_bytes);
        let now = Timestamp::now();
        let target = PushTarget {
            computer: pairings.computer_id,
            account: pending.chat.instance.as_uuid().into_bytes(),
            conversation,
            provider: self.provider_for(phone, provider),
            title: &title,
            collapse_tag: &tag,
            created_at_millis: u64::try_from(now.as_millisecond()).unwrap_or_default(),
            capabilities: &capabilities,
        };
        let account = self
            .shared
            .machine
            .account_name(pending.chat.instance)
            .unwrap_or_default();
        let computer = self.shared.machine.name();
        let built = PushMessage::build(built_trigger, &target, &prefs, |message, language| {
            words::fallback(message, provider, language, &account, &computer, is_moved)
        });
        let mut message = match built {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "a notification could not be built");
                return;
            }
        };
        if let Some((_, card, may_allow)) = &waiting {
            allow::settle_allow(&mut message, allow::whole_input(card), *may_allow);
        }
        let sealed = match message.seal(keys.push.current()) {
            Ok(sealed) => sealed,
            Err(error) => {
                tracing::warn!(%error, "a notification could not be sealed");
                return;
            }
        };
        let (kind, ttl) = match message.kind {
            PushMessageKind::Withdraw => (PushKind::Dismiss, WITHDRAW_TTL),
            PushMessageKind::Finished => (PushKind::Alert, FINISHED_TTL),
            PushMessageKind::Failed => (PushKind::Alert, FAILED_TTL),
            _ => (PushKind::Alert, NEEDS_YOU_TTL),
        };
        let outgoing =
            OutgoingPush::new(keys.device, kind, message.collapse_id.clone(), sealed, ttl);
        if let (Some((waiting, ..)), Some(_)) = (&waiting, &message.card) {
            self.shared.notes.set_notified(
                phone,
                &pending.chat,
                &waiting.id,
                Notified {
                    digest: gate::card_digest(&waiting.id, &waiting.card),
                    shown: SeenDigest::of(&message),
                    at: now,
                },
            );
        }
        self.live.cards.record(phone, tag.clone(), message.clone());
        self.poke_live();
        self.post_push(phone, tag, outgoing, message.kind);
    }

    /// Hands a sealed notification of `tag` to the server.
    pub(super) fn post_push(
        &mut self,
        phone: PhoneId,
        tag: String,
        outgoing: OutgoingPush,
        said: PushMessageKind,
    ) {
        let alert = if outgoing.kind == PushKind::Dismiss {
            if let Some(phones) = self.pushes.delivered.get_mut(&tag) {
                phones.remove(&phone);
            }
            None
        } else {
            self.pushes
                .delivered
                .entry(tag.clone())
                .or_default()
                .insert(phone);
            Some(tag)
        };
        tracing::debug!(phone = %short_phone(phone), kind = ?said, "a notification goes out");
        let server = Arc::clone(&self.server);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let result = server.push(&outgoing).await;
            let _ = internal.send(Internal::Pushed {
                phone,
                alert,
                result,
            });
        });
    }

    pub(super) async fn on_pushed(
        &mut self,
        phone: PhoneId,
        alert: Option<String>,
        result: Result<(), PushRefusal>,
    ) {
        let Err(refusal) = result else {
            return;
        };
        // Nothing reached the phone, so nothing is to be taken down there.
        if let Some(phones) = alert
            .as_ref()
            .and_then(|tag| self.pushes.delivered.get_mut(tag))
        {
            phones.remove(&phone);
        }
        if let Some(tag) = &alert {
            self.live.cards.clear(phone, tag);
            self.poke_live();
        }
        tracing::info!(phone = %short_phone(phone), code = refusal.code(), "the server did not take a notification");
        *self.pushes.refused.entry(refusal.code()).or_default() += 1;
        if matches!(refusal, PushRefusal::NotRegistered | PushRefusal::Gone)
            && let Some(row) = self.rows.get_mut(&phone)
        {
            row.push_state = UNREGISTERED.to_owned();
            let row = row.clone();
            if let Err(error) = self.keep.save_phone(row).await {
                tracing::warn!(code = %error.code, "could not record a phone without push");
            }
        }
    }
}

/// The UUID a conversation's tag is keyed by: its session's, or its account's.
pub(super) fn subject_of(chat: &ChatRef) -> [u8; 16] {
    uuid::Uuid::parse_str(&chat.session)
        .map(uuid::Uuid::into_bytes)
        .unwrap_or_else(|_| chat.instance.as_uuid().into_bytes())
}
