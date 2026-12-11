//! The app's requests as the subsystem answers them, the status it reports, and the switch.

use cm_proto::{
    ApiError, MAX_PAIRED_PHONES, PairedPhone, PhoneName, PhonePlatform, RemoteStatus,
    UpdatePairedPhone,
};
use cm_remote::api::PartingReason;
use tokio::time::Instant;

use super::Actor;
use crate::remote::audit::Entry;
use crate::remote::presence::Confirmed;
use crate::remote::secrets::PhoneId;
use crate::remote::switches::{MissingSwitch, SwitchChange};
use crate::remote::{Command, Grant};

use super::link::short_phone;

impl Actor {
    pub(super) async fn on_command(&mut self, command: Command) {
        match command {
            Command::Status(reply) => {
                let _ = reply.send(self.status());
            }
            Command::SetEnabled(enabled, confirmed, reply) => {
                let switched = self.set_enabled(enabled, confirmed).await;
                let _ = reply.send(switched.map(|()| self.status()));
            }
            Command::Reconnect(reply) => {
                if matches!(self.secrets, super::Secrets::Failed) {
                    self.read_secrets().await;
                    self.check_member().await;
                }
                self.connect_now();
                let _ = reply.send(());
            }
            Command::PrepareBegin(ticket, reply) => {
                let _ = reply.send(self.prepare_begin(ticket).await);
            }
            Command::FinishBegin(generation, made, reply) => {
                let _ = reply.send(self.finish_begin(generation, made));
            }
            Command::Cancel(reply) => {
                self.cancel_pairing().await;
                let _ = reply.send(());
            }
            Command::Confirm(target, reply) => {
                let _ = reply.send(self.prepare_confirm(target).await);
            }
            Command::Answer(answer, reply) => {
                let _ = reply.send(self.answer_pairing(answer).await);
            }
            Command::SetPhone(update, grant, reply) => {
                let _ = reply.send(self.set_phone(update, grant).await);
            }
            Command::Remove(phone, reply) => {
                let _ = reply.send(self.remove_by_request(&phone).await);
            }
            Command::IsPaired(phone, reply) => {
                let _ = reply.send(self.known(&phone));
            }
            Command::BeforeSignOut(reply) => {
                self.part_all(PartingReason::SigningOut, true);
                self.flush_then(std::time::Duration::from_secs(1), reply);
            }
            Command::Void(reason, reply) => {
                self.void(reason).await;
                let _ = reply.send(());
            }
            Command::DismissNotice(device, reply) => {
                let _ = reply.send(self.dismiss_notice(&device));
            }
            Command::PrepareSignOut(device, reply) => {
                let _ = reply.send(self.prepare_sign_out(&device).await);
            }
            Command::FinishSignOut(device, is_signed_out, reply) => {
                self.finish_sign_out(device, is_signed_out);
                let _ = reply.send(());
            }
            Command::SignOutFailed(device, name, reply) => {
                self.sign_out_failed(device, name);
                let _ = reply.send(());
            }
            Command::Audit(entry, phone) => {
                let phone = phone.and_then(|phone| self.known(&phone));
                self.audit(entry, phone, entry.outcome());
            }
        }
    }

    /// The `phoneRemote` preference changed, or `remote.setEnabled` asked. Turning it on lets
    /// the paired phones back in only with the system's verification (`confirmed`) when the
    /// keychain says the person turned it off; turning it off writes that there.
    pub(super) async fn set_enabled(
        &mut self,
        enabled: bool,
        confirmed: Option<Confirmed>,
    ) -> Result<(), ApiError> {
        if enabled == self.is_enabled {
            return Ok(());
        }
        if enabled {
            self.may_turn_on(confirmed).await?;
        }
        tracing::info!(enabled, "phone remote control switched");
        if !enabled {
            self.say_live(cm_remote::live::LivePhase::Off);
            self.part_all(PartingReason::RemoteOff, true);
            if self
                .pairing
                .as_ref()
                .is_some_and(|pairing| pairing.requester().is_some())
            {
                self.audit(
                    Entry::PairingRefused,
                    None,
                    cm_proto::RemoteOutcome::Refused,
                );
            }
            if self
                .pairing
                .as_ref()
                .is_some_and(super::super::pairing::Pairing::is_waiting)
            {
                self.delete_sign_in_code();
            }
            if let Some(requester) = self
                .pairing
                .as_ref()
                .and_then(|pairing| pairing.requester())
            {
                self.refuse_pairing(requester, cm_remote::PairingRefusalReason::Declined);
                self.transmit_with(super::transmit::Pace::Unpaced);
            }
            self.drop_pairing().await;
            self.begin_binding = None;
            self.is_beginning = false;
            self.begin_generation += 1;
            self.keep_off().await;
        }
        self.is_enabled = enabled;
        if enabled
            && matches!(
                self.secrets,
                super::Secrets::Unread | super::Secrets::Failed
            )
        {
            self.read_secrets().await;
            self.check_member().await;
        }
        self.power_events = self.power.watch(enabled);
        self.backoff.reset();
        self.retry = None;
        self.reconcile_link();
        self.poke_live();
        Ok(())
    }

    pub(super) fn known(&self, phone: &str) -> Option<PhoneId> {
        let phone: PhoneId = phone.parse().ok()?;
        self.rows.contains_key(&phone).then_some(phone)
    }

    /// Turning a switch on takes the system's verification for this phone and those switches
    /// (`grant`); with none, or one for another request, nothing changes. The keychain takes
    /// the switches first: it decides, and the database row only mirrors two of them.
    async fn set_phone(
        &mut self,
        update: UpdatePairedPhone,
        grant: Option<Grant>,
    ) -> Result<PairedPhone, ApiError> {
        let phone = self
            .known(&update.phone)
            .ok_or_else(|| ApiError::not_found("phone", &update.phone))?;
        let Some(row) = self.rows.get(&phone) else {
            return Err(ApiError::not_found("phone", &update.phone));
        };
        let mut row = row.clone();
        let before = self.switches(phone);
        let after = before
            .changed(SwitchChange::of(&update))
            .map_err(MissingSwitch::to_api)?;
        let raised = after.raised_from(before);
        let confirmed = if raised.is_any() {
            let grant = grant.ok_or_else(|| {
                ApiError::internal("turning a switch on needs the system's verification")
            })?;
            self.take_raise(phone, grant.ticket, raised)?;
            Some(grant.confirmed)
        } else {
            None
        };
        if after != before {
            self.change_pairings(|pairings| {
                if let Some(keys) = pairings.phones.get_mut(&phone) {
                    keys.switches = after;
                }
            })
            .await
            .map_err(|error| error.to_api())?;
        }
        if let Some(name) = &update.name {
            row.name = name.as_str().to_owned();
        }
        after.copy().write(&mut row);
        if let Err(error) = self.keep.save_phone(row.clone()).await {
            if after == before {
                return Err(error);
            }
            tracing::warn!(code = %error.code, "could not mirror a phone's switches in the database");
        }
        self.rows.insert(phone, row);
        self.poke_live();
        if let Some(confirmed) = confirmed {
            self.audit(
                confirmed.entry(),
                Some(phone),
                cm_proto::RemoteOutcome::Succeeded,
            );
        }
        for (was, is, granted, revoked) in [
            (
                before.can_send,
                after.can_send,
                Entry::SendGranted,
                Entry::SendRevoked,
            ),
            (
                before.can_answer,
                after.can_answer,
                Entry::AnswerGranted,
                Entry::AnswerRevoked,
            ),
            (
                before.can_full_access,
                after.can_full_access,
                Entry::FullAccessGranted,
                Entry::FullAccessRevoked,
            ),
            (
                before.can_start_stop,
                after.can_start_stop,
                Entry::StartStopGranted,
                Entry::StartStopRevoked,
            ),
            (
                before.can_terminal,
                after.can_terminal,
                Entry::TerminalGranted,
                Entry::TerminalRevoked,
            ),
        ] {
            if was != is {
                let entry = if is { granted } else { revoked };
                self.audit(entry, Some(phone), cm_proto::RemoteOutcome::Succeeded);
            }
        }
        if after != before {
            let capabilities = self.capabilities(phone);
            if let Some(current) = self
                .peers
                .get_mut(&phone)
                .and_then(|peer| peer.current.as_mut())
            {
                current.set_capabilities(capabilities);
            }
        }
        tracing::info!(phone = %short_phone(phone), "a phone's settings changed");
        let mut answer = self
            .paired_phone(phone)
            .ok_or_else(|| ApiError::not_found("phone", &update.phone))?;
        answer.is_unverified = confirmed.is_some_and(|confirmed| confirmed.is_unverified());
        Ok(answer)
    }

    async fn remove_by_request(
        &mut self,
        phone: &str,
    ) -> Result<(cm_remote::DeviceId, String), ApiError> {
        let id = self
            .known(phone)
            .ok_or_else(|| ApiError::not_found("phone", phone))?;
        let (device, name) = self
            .rows
            .get(&id)
            .and_then(|row| {
                let device = cm_remote::DeviceId::parse(&row.device_id).ok()?;
                Some((device, row.name.clone()))
            })
            .ok_or_else(|| ApiError::not_found("phone", phone))?;
        self.remove(id, Entry::Removed)
            .await
            .map_err(|error| error.to_api())?;
        Ok((device, name))
    }

    pub(super) async fn tick_peers(&mut self, now: Instant) {
        let mut ended = Vec::new();
        for (phone, peer) in &mut self.peers {
            if let Some(why) = peer.tick(now) {
                ended.push((*phone, why));
            }
        }
        for (phone, why) in ended {
            self.end_session(phone, why).await;
        }
    }

    pub(in crate::remote) fn status(&self) -> RemoteStatus {
        let mut phones: Vec<&cm_store::RemotePhoneRecord> = self.rows.values().collect();
        phones.sort_by(|a, b| a.paired_at.cmp(&b.paired_at).then(a.phone.cmp(&b.phone)));
        RemoteStatus {
            is_enabled: self.is_enabled,
            link: self.link.to_proto(),
            phones: phones
                .into_iter()
                .filter_map(|row| self.paired_phone(row.phone.parse().ok()?))
                .collect(),
            pairing: self.pairing.as_ref().map(|pairing| pairing.view().clone()),
            is_keeping_awake: self.is_keeping_awake,
            phone_limit: u32::try_from(MAX_PAIRED_PHONES).unwrap_or(u32::MAX),
            notices: self.notices_view(),
        }
    }

    fn paired_phone(&self, phone: PhoneId) -> Option<PairedPhone> {
        let row = self.rows.get(&phone)?;
        let switches = self.switches(phone);
        let seen = self.seen.get(&phone).copied();
        Some(PairedPhone {
            id: row.phone.clone(),
            name: PhoneName::new(row.name.clone()),
            platform: match row.platform.as_str() {
                "ios" => PhonePlatform::Ios,
                "android" => PhonePlatform::Android,
                _ => PhonePlatform::Other,
            },
            app_version: row.app_version.clone(),
            paired_at: row.paired_at,
            last_seen_at: seen.map_or(row.last_seen_at, |seen| seen.max(row.last_seen_at)),
            is_online: self.online.contains(&phone),
            is_connected: self
                .peers
                .get(&phone)
                .is_some_and(|peer| peer.is_connected()),
            is_signed_out: row.is_signed_out,
            can_send: switches.can_send,
            can_answer: switches.can_answer,
            can_use_full_access: switches.can_full_access,
            can_start_stop: switches.can_start_stop,
            can_use_terminal: switches.can_terminal,
            has_terminal_app: row
                .features
                .iter()
                .any(|feature| feature == super::phones::TERMINAL_FEATURE),
            is_unverified: false,
        })
    }
}
