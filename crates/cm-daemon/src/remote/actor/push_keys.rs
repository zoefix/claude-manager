//! Replacing a phone's push key inside its sessions (remote.md, 金鑰輪替): the offer is saved
//! before it goes, and the new key is used only once the phone confirmed it and that is saved.

use cm_chat_proto::Timestamp;
use cm_proto::RemoteOutcome;
use cm_remote::RotationId;

use super::Actor;
use super::link::short_phone;
use crate::remote::audit::Entry;
use crate::remote::push::PUSH_KEY_AGE;
use crate::remote::secrets::PhoneId;

impl Actor {
    /// In a new session: the offer still waiting goes again, or a key a month old is
    /// replaced. The keys are saved with the offer before it goes, so a restart never forgets
    /// a key the phone may already use.
    pub(super) async fn offer_push_key(&mut self, phone: PhoneId) {
        let Some(keys) = self
            .pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
        else {
            return;
        };
        let age = Timestamp::now().duration_since(keys.rotated_at);
        let is_old = age.as_secs() >= i64::try_from(PUSH_KEY_AGE.as_secs()).unwrap_or(i64::MAX);
        if keys.push.offered().is_none() && !is_old {
            return;
        }
        let mut offer = None;
        let saved = self
            .change_pairings(|pairings| {
                if let Some(keys) = pairings.phones.get_mut(&phone) {
                    offer = keys.push.offer().ok();
                }
            })
            .await;
        if let Err(error) = saved {
            let _ = error.to_api();
            return;
        }
        let Some(message) = offer else {
            return;
        };
        if let cm_remote::Message::PushKey(offer) = &message {
            tracing::info!(phone = %short_phone(phone), rotation = offer.rotation.0, "offered a phone a new push key");
        }
        if let Some(current) = self
            .peers
            .get_mut(&phone)
            .and_then(|peer| peer.current.as_mut())
        {
            current.send_control(&message);
        }
    }

    /// The phone keeps the offered key: seal with it from now on, once that is saved.
    pub(super) async fn push_key_accepted(&mut self, phone: PhoneId, rotation: RotationId) {
        let is_offered = self
            .pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
            .and_then(|keys| keys.push.offered())
            .is_some_and(|offer| offer.rotation == rotation);
        if !is_offered {
            tracing::info!(phone = %short_phone(phone), rotation = rotation.0, "a phone confirmed a push key not on offer");
            return;
        }
        let saved = self
            .change_pairings(|pairings| {
                if let Some(keys) = pairings.phones.get_mut(&phone)
                    && keys.push.confirm(rotation)
                {
                    keys.rotated_at = Timestamp::now();
                }
            })
            .await;
        match saved {
            Ok(()) => {
                tracing::info!(phone = %short_phone(phone), rotation = rotation.0, "a phone's push key was replaced");
                self.force_live();
                self.audit(Entry::PushKeyRotated, Some(phone), RemoteOutcome::Succeeded);
            }
            Err(error) => {
                let _ = error.to_api();
            }
        }
    }
}
