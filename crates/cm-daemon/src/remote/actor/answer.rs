//! `remote.pairAnswer` inside the subsystem: refusing, or allowing the request the QR code took,
//! which writes the phone into the keychain before its grant goes out sealed.

use cm_proto::{ApiError, ErrorCode, MAX_PAIRED_PHONES, PairingView, PhoneName, RemoteOutcome};
use cm_remote::api::protocol_versions;
use cm_remote::{ComputerGrant, PairingRefusalReason, PushKey, PushKeys, WireMessage};
use jiff::Timestamp;
use tokio::time::Instant;

use super::Actor;
use super::link::short_phone;
use super::pairing::phone_limit;
use super::phones::new_row;
use crate::remote::audit::Entry;
use crate::remote::pairing::platform;
use crate::remote::secrets::{PairedKeys, PhoneId};
use crate::remote::switches::Switches;
use crate::remote::{Answer, Grant};

impl Actor {
    /// `remote.pairAnswer`. Allowing comes from the connection the QR code was shown for, and
    /// with full access on takes the system's verification for the request waiting now; with
    /// one for any other request, nothing changes.
    pub(in crate::remote) async fn answer_pairing(
        &mut self,
        answer: Answer,
    ) -> Result<PairingView, ApiError> {
        let full_access = match answer {
            Answer::Refuse => None,
            Answer::Allow {
                connection,
                full_access,
            } => {
                self.check_answering_from(connection)?;
                full_access
            }
        };
        let request = self
            .pairing
            .as_mut()
            .and_then(|pairing| match (answer, full_access) {
                (Answer::Allow { .. }, Some(grant)) => pairing.take_confirmed(grant.ticket),
                _ => pairing.take_request(),
            })
            .ok_or_else(|| ApiError::not_found("pairing request", "requested"))?;
        let device = request.device;
        // An ended pairing leaves nothing to connect for without a paired phone.
        let refuse = |actor: &mut Self, reason, view: PairingView| {
            actor.refuse_pairing(device, reason);
            if let Some(pairing) = &mut actor.pairing {
                pairing.finish(view);
            }
            actor.audit(Entry::PairingRefused, None, RemoteOutcome::Refused);
            actor.reconcile_link();
        };
        if matches!(answer, Answer::Refuse) {
            refuse(self, PairingRefusalReason::Declined, PairingView::Refused);
            return Ok(PairingView::Refused);
        }
        let Some(version) = protocol_versions().highest_common(&request.hello.protocol_versions)
        else {
            refuse(
                self,
                PairingRefusalReason::UnsupportedVersion,
                PairingView::Refused,
            );
            return Err(ApiError::new(
                ErrorCode::IncompatibleVersion,
                "the phone speaks no protocol version this computer does",
            ));
        };
        let phone_key = request.pending.phone_key();
        let existing = self
            .pairings()
            .and_then(|pairings| pairings.phone_by_key(&phone_key))
            .map(|(phone, _)| phone);
        let phone: PhoneId = existing.unwrap_or_else(uuid::Uuid::new_v4);
        if existing.is_none() && self.rows.len() >= MAX_PAIRED_PHONES {
            refuse(self, PairingRefusalReason::Declined, PairingView::Refused);
            return Err(phone_limit());
        }
        let push_key = match PushKey::generate() {
            Ok(key) => key,
            Err(error) => {
                refuse(self, PairingRefusalReason::Declined, PairingView::Refused);
                return Err(crate::errors::internal("could not make a push key", &error));
            }
        };
        let switches = Switches {
            can_full_access: full_access.is_some(),
            ..Switches::NEW_PHONE
        };
        let begun_unverified = self
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.confirmed().is_unverified());
        let is_new_device = self
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.is_new(device));
        let hello = &request.hello;
        let mut row = new_row(
            phone,
            device,
            &hello.device_name,
            platform_code(hello.platform),
            &hello.app_version,
        );
        switches.copy().write(&mut row);
        if existing.is_some() {
            self.end_phone(phone, "paired again");
            self.peers.remove(&phone);
            self.forget_raise(phone);
        }
        if let Err(error) = self.keep.save_phone(row.clone()).await {
            refuse(self, PairingRefusalReason::Declined, PairingView::Refused);
            return Err(error);
        }
        let keys = PairedKeys {
            device,
            public_key: phone_key,
            wire_floor: request.wire_version,
            protocol_floor: version,
            push: PushKeys::new(push_key.clone()),
            rotated_at: Timestamp::now(),
            switches,
            signed_in_for_pairing: is_new_device,
        };
        let saved = self
            .change_pairings(|pairings| {
                pairings.phones.insert(phone, keys);
            })
            .await;
        if let Err(error) = saved {
            if !self.rows.contains_key(&phone) {
                let _ = self.keep.delete_phone(phone).await;
            }
            refuse(self, PairingRefusalReason::Declined, PairingView::Refused);
            return Err(error.to_api());
        }
        self.rows.insert(phone, row);
        self.poke_live();
        self.forget_removal(device).await;
        // It asked through the relay just now, so the relay has reported it online already;
        // that report came before it was paired and counted for nothing then.
        if self.present.contains(&device) {
            self.online.insert(phone);
            self.seen.insert(phone, Timestamp::now());
        }
        self.unconfirmed
            .insert(phone, Instant::now() + super::phones::CONFIRM_WITHIN);
        let grant = ComputerGrant {
            computer_name: crate::remote::computer_name(&self.server.computer_name()),
            computer_id: self
                .pairings()
                .map(|pairings| pairings.computer_id)
                .ok_or_else(|| ApiError::internal("no identity key"))?,
            protocol_version: version,
            push_key,
        };
        let name = PhoneName::new(hello.device_name.clone());
        let sealed = request.pending.accept(&grant).map_err(|error| {
            crate::errors::internal("could not answer a pairing request", &error)
        })?;
        self.queue_to(device, WireMessage::PairingGrant(&sealed).encode());
        let is_unverified = begun_unverified
            || full_access.is_some_and(|grant: Grant| grant.confirmed.is_unverified());
        let view = PairingView::Paired {
            phone: phone.to_string(),
            name,
            is_unverified,
        };
        if let Some(pairing) = &mut self.pairing {
            pairing.finish(view.clone());
        }
        let has_full_access = full_access.is_some();
        tracing::info!(phone = %short_phone(phone), version, has_full_access, "a phone was paired");
        if let Some(grant) = full_access {
            self.audit(
                grant.confirmed.entry(),
                Some(phone),
                RemoteOutcome::Succeeded,
            );
        }
        self.audit(Entry::Paired, Some(phone), RemoteOutcome::Succeeded);
        if has_full_access {
            self.audit(
                Entry::FullAccessGranted,
                Some(phone),
                RemoteOutcome::Succeeded,
            );
        }
        self.reconcile_link();
        Ok(view)
    }
}

fn platform_code(phone: cm_remote::Platform) -> &'static str {
    match platform(phone) {
        cm_proto::PhonePlatform::Ios => "ios",
        cm_proto::PhonePlatform::Android => "android",
        cm_proto::PhonePlatform::Other => "other",
    }
}
