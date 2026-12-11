//! The paired phones: their rows and keys, sessions ending, confirmation, removal, voiding
//! every pairing, the server's device list, and when each was last seen.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_proto::RemoteOutcome;
use cm_store::RemotePhoneRecord;
use jiff::Timestamp;
use tokio::time::Instant;

use super::{Actor, MINUTE, Secrets};
use crate::remote::audit::{self, Entry};
use crate::remote::secrets::{Pairings, PhoneId};
use crate::remote::server::{MAX_LISTED_DEVICES, MemberDevice};
use crate::remote::store::KeychainError;

use super::link::short_phone;

/// A pairing no first session confirmed within this long is dropped: its answer was lost.
pub(super) const CONFIRM_WITHIN: Duration = Duration::from_secs(10 * 60);

pub(super) fn rows_by_id(rows: Vec<RemotePhoneRecord>) -> BTreeMap<PhoneId, RemotePhoneRecord> {
    rows.into_iter()
        .filter_map(|row| Some((row.phone.parse().ok()?, row)))
        .collect()
}

/// Why every pairing ends.
#[derive(Debug, Clone, Copy)]
pub(crate) enum VoidReason {
    SignedOut,
    OtherMember,
    Reset,
}

impl Actor {
    /// Reads the pairings; rows without one go, phones without a row get one.
    pub(in crate::remote) async fn read_secrets(&mut self) {
        match self.keep.load_pairings().await {
            Ok(pairings) => {
                let keep: Vec<PhoneId> = pairings
                    .as_ref()
                    .map(|pairings| pairings.phones.keys().copied().collect())
                    .unwrap_or_default();
                match self.keep.retain_phones(keep.clone()).await {
                    Ok(0) => {}
                    Ok(deleted) => tracing::info!(deleted, "dropped phones without a pairing"),
                    Err(error) => {
                        tracing::warn!(code = %error.code, "could not drop phones without a pairing")
                    }
                }
                self.rows.retain(|phone, _| keep.contains(phone));
                if let Some(pairings) = &pairings {
                    for (phone, keys) in &pairings.phones {
                        if !self.rows.contains_key(phone) {
                            let mut row = new_row(*phone, keys.device, "Phone", "other", "");
                            row.confirmed_at = Some(row.paired_at);
                            keys.switches.copy().write(&mut row);
                            let _ = self.keep.save_phone(row.clone()).await;
                            self.rows.insert(*phone, row);
                        }
                    }
                }
                self.secrets = Secrets::Read(pairings);
                self.reconcile_switches().await;
            }
            Err(error) => {
                let _ = error.to_api();
                self.secrets = Secrets::Failed;
            }
        }
    }

    /// Voids the pairings when nobody is signed in any more, or someone else is.
    pub(super) async fn check_member(&mut self) {
        let reason = match (self.pairings(), &self.member.user) {
            (Some(_), None) => Some(VoidReason::SignedOut),
            (Some(pairings), Some(Some(user))) if *user != pairings.user_id => {
                Some(VoidReason::OtherMember)
            }
            (None, None) if !self.rows.is_empty() && !matches!(self.secrets, Secrets::Failed) => {
                Some(VoidReason::SignedOut)
            }
            _ => None,
        };
        if let Some(reason) = reason {
            self.void(reason).await;
        }
        self.retain_removals().await;
    }

    /// Ends every pairing: the socket closes, the keys and rows go.
    pub(in crate::remote) async fn void(&mut self, reason: VoidReason) {
        tracing::info!(
            ?reason,
            phones = self.rows.len(),
            "ending every phone pairing"
        );
        self.part_all(cm_remote::api::PartingReason::SigningOut, true);
        self.close_socket(1000);
        if let Some(pairing) = &mut self.pairing {
            pairing.finish(cm_proto::PairingView::Refused);
        }
        self.pairing = None;
        self.late = None;
        self.begin_binding = None;
        self.is_beginning = false;
        self.clear_removals().await;
        if let Err(error) = self.keep.delete_pairings().await {
            let _ = error.to_api();
        }
        if let Err(error) = self.keep.retain_phones(Vec::new()).await {
            tracing::warn!(code = %error.code, "could not delete the paired phones");
        }
        for phone in self.rows.keys() {
            self.shared.notes.forget(*phone);
        }
        self.pushes = crate::remote::push::Pushes::default();
        self.live.reset();
        self.raise_binding = None;
        self.rows.clear();
        self.unconfirmed.clear();
        self.seen.clear();
        self.online.clear();
        self.clear_notices();
        self.secrets = Secrets::Read(None);
        self.audit(Entry::Voided, None, RemoteOutcome::Succeeded);
        self.reconcile_link();
    }

    /// Drops the phone's sessions, auditing an established one.
    pub(super) fn end_phone(&mut self, phone: PhoneId, why: &'static str) {
        if let Some(peer) = self.peers.get_mut(&phone)
            && peer.disconnect()
        {
            tracing::info!(phone = %short_phone(phone), why, "a phone's session ended");
            self.audit(Entry::SessionEnded, Some(phone), RemoteOutcome::Succeeded);
        }
    }

    /// Ends only the established session, as when it failed.
    pub(super) async fn end_session(&mut self, phone: PhoneId, why: &'static str) {
        if let Some(peer) = self.peers.get_mut(&phone)
            && peer.end_current()
        {
            tracing::info!(phone = %short_phone(phone), why, "a phone's session ended");
            self.audit(Entry::SessionEnded, Some(phone), RemoteOutcome::Succeeded);
        }
    }

    /// The first session confirms the pairing; a higher version raises the floor.
    pub(super) async fn confirm(&mut self, phone: PhoneId, version: u16) {
        self.unconfirmed.remove(&phone);
        if let Some(row) = self.rows.get_mut(&phone)
            && row.confirmed_at.is_none()
        {
            row.confirmed_at = Some(Timestamp::now());
            let row = row.clone();
            if let Err(error) = self.keep.save_phone(row).await {
                tracing::warn!(code = %error.code, "could not record a phone's first session");
            }
        }
        let is_higher = self
            .pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
            .is_some_and(|keys| version > keys.protocol_floor);
        if is_higher {
            let _ = self
                .change_pairings(|pairings| {
                    if let Some(keys) = pairings.phones.get_mut(&phone) {
                        keys.protocol_floor = version;
                    }
                })
                .await;
        }
    }

    /// Writes a changed copy of the pairings, then keeps it.
    pub(in crate::remote) async fn change_pairings(
        &mut self,
        change: impl FnOnce(&mut Pairings),
    ) -> Result<(), KeychainError> {
        let Some(current) = self.pairings() else {
            return Ok(());
        };
        let mut next = current.duplicate()?;
        change(&mut next);
        self.keep.save_pairings(&next).await?;
        self.secrets = Secrets::Read(Some(next));
        Ok(())
    }

    /// Forgets `phone` here: its sessions, keys and row. The keychain must take it.
    pub(in crate::remote) async fn remove(
        &mut self,
        phone: PhoneId,
        why: Entry,
    ) -> Result<(), KeychainError> {
        let device = self
            .pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
            .map(|keys| keys.device);
        let platform = self
            .rows
            .get(&phone)
            .map(|row| row.platform.clone())
            .unwrap_or_default();
        if let Some(peer) = self.peers.get_mut(&phone) {
            peer.part(cm_remote::api::PartingReason::Removed);
        }
        self.transmit_with(super::transmit::Pace::Unpaced);
        self.end_phone(phone, "removed");
        self.peers.remove(&phone);
        self.change_pairings(|pairings| {
            pairings.phones.remove(&phone);
        })
        .await?;
        if let Err(error) = self.keep.delete_phone(phone).await {
            tracing::warn!(code = %error.code, "could not delete a removed phone's row");
        }
        self.rows.remove(&phone);
        self.forget_raise(phone);
        self.unconfirmed.remove(&phone);
        self.online.remove(&phone);
        self.seen.remove(&phone);
        self.pushes.forget(phone);
        self.shared.notes.forget(phone);
        if let Some(device) = device {
            self.live_removed(phone, device, &platform);
        }
        tracing::info!(phone = %short_phone(phone), ?why, "a phone was removed");
        self.audit(why, Some(phone), RemoteOutcome::Succeeded);
        self.reconcile_link();
        Ok(())
    }

    /// The phone's own session asked to be forgotten.
    pub(super) async fn forget(&mut self, phone: PhoneId) {
        if let Err(error) = self.remove(phone, Entry::Removed).await {
            let _ = error.to_api();
        }
    }

    /// Asks the server which devices the member still has.
    pub(super) fn reconcile_devices(&self) {
        if self.rows.is_empty() {
            return;
        }
        let server = std::sync::Arc::clone(&self.server);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let devices = server.devices().await;
            let _ = internal.send(super::Internal::Devices(devices));
        });
    }

    pub(super) async fn on_devices(
        &mut self,
        result: Result<Vec<MemberDevice>, cm_proto::ApiError>,
    ) {
        let devices = match result {
            Ok(devices) => devices,
            Err(error) => {
                tracing::info!(code = %error.code, "could not list the member's devices");
                return;
            }
        };
        if devices.len() >= MAX_LISTED_DEVICES {
            return;
        }
        let rows: Vec<(PhoneId, String, bool)> = self
            .rows
            .iter()
            .map(|(phone, row)| (*phone, row.device_id.clone(), row.is_signed_out))
            .collect();
        for (phone, device, was_signed_out) in rows {
            match devices
                .iter()
                .find(|listed| listed.id.eq_ignore_ascii_case(&device))
            {
                None => {
                    if let Err(error) = self.remove(phone, Entry::Removed).await {
                        let _ = error.to_api();
                    }
                }
                Some(listed) if listed.signed_in == was_signed_out => {
                    if let Some(row) = self.rows.get_mut(&phone) {
                        row.is_signed_out = !listed.signed_in;
                        let row = row.clone();
                        let _ = self.keep.save_phone(row).await;
                    }
                }
                Some(_) => {}
            }
        }
    }

    pub(super) fn unconfirmed_deadline(&self) -> Option<Instant> {
        self.unconfirmed.values().min().copied()
    }

    /// Starts the clock for pairings no session confirmed yet, as read from the rows.
    pub(super) fn watch_unconfirmed(&mut self) {
        let now = Instant::now();
        let wall = Timestamp::now();
        self.unconfirmed = self
            .rows
            .iter()
            .filter(|(_, row)| row.confirmed_at.is_none())
            .map(|(phone, row)| {
                let age =
                    Duration::try_from(wall.duration_since(row.paired_at)).unwrap_or_default();
                (*phone, now + CONFIRM_WITHIN.saturating_sub(age))
            })
            .collect();
    }

    pub(super) async fn tick_phones(&mut self, now: Instant) {
        if self.seen_flush_at <= now {
            self.seen_flush_at = now + MINUTE;
            self.flush_seen().await;
        }
        let stale: Vec<PhoneId> = self
            .unconfirmed
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(phone, _)| *phone)
            .collect();
        for phone in stale {
            self.unconfirmed.remove(&phone);
            if self
                .peers
                .get(&phone)
                .is_some_and(crate::remote::peer::Peer::is_connected)
            {
                continue;
            }
            tracing::info!(phone = %short_phone(phone), "a pairing was never confirmed");
            let joined = self
                .pairings()
                .and_then(|pairings| pairings.phones.get(&phone))
                .filter(|keys| keys.signed_in_for_pairing)
                .map(|keys| keys.device);
            if let Err(error) = self.remove(phone, Entry::Unconfirmed).await {
                let _ = error.to_api();
                continue;
            }
            // It signed in with the QR code it paired with and never came: it goes from the
            // member too.
            if let Some(device) = joined {
                self.unpaired(device).await;
            }
        }
    }

    /// Writes when the phones online now, and those that went, were last seen.
    pub(super) async fn flush_seen(&mut self) {
        let now = Timestamp::now();
        for phone in &self.online {
            self.seen.insert(*phone, now);
        }
        let mut changed = Vec::new();
        for (phone, at) in &self.seen {
            if let Some(row) = self.rows.get_mut(phone)
                && row.last_seen_at < *at
            {
                row.last_seen_at = *at;
                changed.push((*phone, *at));
            }
        }
        self.keep.set_last_seen(changed).await;
    }

    pub(super) fn audit(&mut self, entry: Entry, phone: Option<PhoneId>, outcome: RemoteOutcome) {
        self.audits.push(audit::record(entry, phone, outcome));
    }

    pub(super) async fn write_audits(&mut self) {
        for record in std::mem::take(&mut self.audits) {
            self.keep.audit(record).await;
        }
    }
}

/// How `computer.get` words [`cm_remote::api::PhoneFeature::ChatTerminal`], as a phone's row
/// keeps what it asked for.
pub(super) const TERMINAL_FEATURE: &str = "chatTerminal";

pub(super) fn new_row(
    phone: PhoneId,
    device: cm_remote::DeviceId,
    name: &str,
    platform: &str,
    app_version: &str,
) -> RemotePhoneRecord {
    let now = Timestamp::now();
    RemotePhoneRecord {
        phone: phone.to_string(),
        device_id: device.to_string(),
        name: name.to_owned(),
        platform: platform.to_owned(),
        app_version: app_version.to_owned(),
        paired_at: now,
        confirmed_at: None,
        last_seen_at: now,
        can_answer: true,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
        features: Vec::new(),
        notify_needs_you: true,
        notify_finished: true,
        notify_failed: true,
        notify_detailed: false,
        notify_quota_reached: true,
        notify_quota_restored: true,
        language: None,
        push_state: "unknown".to_owned(),
        is_signed_out: false,
    }
}
