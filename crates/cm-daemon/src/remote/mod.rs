//! Phone remote control (docs/daemon-chat/remote.md): the member's own phones reach this
//! computer's conversations through the relay server, end to end encrypted by `cm_remote`.
//!
//! [`Remote`] is the handle the rest of the daemon holds; one task owns everything
//! (`actor`), and the app's `remote.*` methods are in `handlers`.

pub(crate) mod accounts;
mod actor;
pub(crate) mod api;
mod audit;
pub(crate) mod awake;
pub(crate) mod crew;
pub(crate) mod handlers;
mod limits;
mod link;
pub(crate) mod list;
pub(crate) mod live;
mod pace;
mod pairing;
mod peer;
pub(crate) mod power;
pub(crate) mod presence;
pub(crate) mod push;
mod relay;
mod removals;
mod secrets;
pub(crate) mod server;
pub(crate) mod service;
mod store;
mod switches;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod verified;

use std::sync::Arc;

use cm_model::Preferences;
use cm_platform::SecretStore;
use cm_proto::{
    ApiError, ErrorCode, PairedPhone, PairingQr, PairingView, RemoteStatus, UpdatePairedPhone,
};
use cm_remote::DeviceId;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

pub(crate) use actor::VoidReason;
use actor::{Parts, Target};
pub(crate) use audit::Entry as AuditEntry;
use awake::TurnSource;
use pairing::Begun;
use presence::{Confirmed, Gate, Presence, Ticket};
use relay::{Backoff, Transport};
use server::{MemberServer, SignInCode};
use service::PhoneServices;
use store::Keep;

use crate::connection::ConnectionId;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

const COMMANDS: usize = 64;

pub(crate) enum Command {
    Status(oneshot::Sender<RemoteStatus>),
    /// Turning it on with the system's verification lets the paired phones back in; without
    /// one, only a switch the keychain does not say is off goes on.
    SetEnabled(
        bool,
        Option<Confirmed>,
        oneshot::Sender<Result<RemoteStatus, ApiError>>,
    ),
    Reconnect(oneshot::Sender<()>),
    /// Ends any pairing under way for the QR code verified under the ticket; answers with the
    /// generation [`Command::FinishBegin`] takes.
    PrepareBegin(u64, oneshot::Sender<Result<u64, ApiError>>),
    FinishBegin(
        u64,
        Result<(SignInCode, Begun), ApiError>,
        oneshot::Sender<Result<PairingQr, ApiError>>,
    ),
    Cancel(oneshot::Sender<()>),
    /// A ticket that binds the system's verification to what it is for; `None` when there is
    /// nothing to verify.
    Confirm(Target, oneshot::Sender<Result<Option<Ticket>, ApiError>>),
    Answer(Answer, oneshot::Sender<Result<PairingView, ApiError>>),
    SetPhone(
        UpdatePairedPhone,
        Option<Grant>,
        oneshot::Sender<Result<PairedPhone, ApiError>>,
    ),
    /// Answers with the removed phone's device id and name.
    Remove(
        String,
        oneshot::Sender<Result<(DeviceId, String), ApiError>>,
    ),
    /// Whether the phone is paired, for `remote.activity`.
    IsPaired(String, oneshot::Sender<Option<secrets::PhoneId>>),
    /// The phones hear the computer's last word before the member signs out.
    BeforeSignOut(oneshot::Sender<()>),
    Void(VoidReason, oneshot::Sender<()>),
    DismissNotice(String, oneshot::Sender<Result<(), ApiError>>),
    PrepareSignOut(String, oneshot::Sender<Result<DeviceId, ApiError>>),
    FinishSignOut(DeviceId, bool, oneshot::Sender<()>),
    SignOutFailed(DeviceId, String, oneshot::Sender<()>),
    /// Records what the app's handlers saw, for a phone when it names one.
    Audit(audit::Entry, Option<String>),
}

/// The person's answer to the pairing request waiting now.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Answer {
    Refuse,
    /// Allowed from `connection`, which has to be the one the QR code was shown for; with full
    /// access on, once the system verified the person for that too.
    Allow {
        connection: ConnectionId,
        full_access: Option<Grant>,
    },
}

/// The system's verification for turning switches on, under `ticket`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Grant {
    pub(crate) ticket: u64,
    pub(crate) confirmed: Confirmed,
}

/// What the subsystem needs from the rest of the daemon.
pub(crate) struct Setup {
    pub(crate) server: Arc<dyn MemberServer>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) store: StoreHandle,
    pub(crate) events: EventBus,
    pub(crate) preferences: watch::Receiver<Preferences>,
    pub(crate) turns: Arc<dyn TurnSource>,
    pub(crate) power: Box<dyn power::Power>,
    pub(crate) services: Box<dyn PhoneServices>,
    /// The chat service, the accounts and what the sessions noted, for notifications.
    pub(crate) shared: Arc<api::Shared>,
    pub(crate) desk: Arc<dyn push::Desk>,
    /// Verifies the person before a phone is let in or let do more.
    pub(crate) presence: Arc<dyn Presence>,
    pub(crate) shutdown: CancellationToken,
}

/// The handle to phone remote control; cheap to clone.
#[derive(Clone)]
pub(crate) struct Remote {
    commands: mpsc::Sender<Command>,
    server: Arc<dyn MemberServer>,
    keep: Keep,
    /// Held while one `remote.pairBegin` asks the server for its code, so that the code shown
    /// is always the one the server issued last.
    beginning: Arc<tokio::sync::Mutex<()>>,
    gate: Arc<Gate>,
    /// For the language of the system's dialog.
    preferences: watch::Receiver<Preferences>,
}

impl Remote {
    pub(crate) fn start(setup: Setup) -> Self {
        let transport: Arc<dyn Transport> = match relay::Direct::new() {
            Ok(direct) => Arc::new(direct),
            Err(error) => {
                tracing::error!(%error, "phone remote control has no TLS");
                Arc::new(relay::connect::Refusing)
            }
        };
        Self::start_with(setup, transport, Backoff::random())
    }

    pub(crate) fn start_with(
        setup: Setup,
        transport: Arc<dyn Transport>,
        backoff: Backoff,
    ) -> Self {
        let (commands, receiver) = mpsc::channel(COMMANDS);
        let keep = Keep::new(setup.secrets, setup.store);
        let preferences = setup.preferences.clone();
        let gate = Arc::new(Gate::new(setup.presence));
        actor::spawn(
            Parts {
                server: Arc::clone(&setup.server),
                transport,
                keep: keep.clone(),
                events: setup.events,
                preferences: setup.preferences,
                turns: setup.turns.turns(),
                power: setup.power,
                services: setup.services,
                shared: setup.shared,
                desk: setup.desk,
                backoff,
                shutdown: setup.shutdown,
            },
            receiver,
        );
        Self {
            commands,
            server: setup.server,
            keep,
            beginning: Arc::default(),
            gate,
            preferences,
        }
    }

    async fn ask<T>(
        &self,
        command: impl FnOnce(oneshot::Sender<T>) -> Command,
    ) -> Result<T, ApiError> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(command(reply))
            .await
            .map_err(|_| stopped())?;
        answer.await.map_err(|_| stopped())
    }

    pub(crate) async fn status(&self) -> Result<RemoteStatus, ApiError> {
        self.ask(Command::Status).await
    }

    pub(crate) async fn set_enabled(
        &self,
        enabled: bool,
        confirmed: Option<Confirmed>,
    ) -> Result<RemoteStatus, ApiError> {
        self.ask(|reply| Command::SetEnabled(enabled, confirmed, reply))
            .await?
    }

    pub(crate) async fn reconnect(&self) -> Result<(), ApiError> {
        self.ask(Command::Reconnect).await
    }

    pub(crate) async fn cancel_pairing(&self) -> Result<(), ApiError> {
        self.ask(Command::Cancel).await
    }

    /// Removes the phone here; with `sign_out` the server also signs it out everywhere.
    /// Returns whether it did; when it did not, a notice offers to try again.
    pub(crate) async fn remove_phone(
        &self,
        phone: String,
        sign_out: bool,
    ) -> Result<bool, ApiError> {
        let (device, name) = self.ask(|reply| Command::Remove(phone, reply)).await??;
        if !sign_out {
            return Ok(false);
        }
        let is_signed_out = self.sign_out_device(device).await;
        if !is_signed_out {
            self.ask(|reply| Command::SignOutFailed(device, name, reply))
                .await?;
        }
        Ok(is_signed_out)
    }

    /// `remote.noticeDismiss`.
    pub(crate) async fn dismiss_notice(&self, device: String) -> Result<(), ApiError> {
        self.ask(|reply| Command::DismissNotice(device, reply))
            .await?
    }

    /// `remote.phoneSignOut`: the phone a notice names is removed here if paired, then
    /// signed out by the server. Returns whether the server did.
    pub(crate) async fn sign_out_phone(&self, device: String) -> Result<bool, ApiError> {
        let device = self
            .ask(|reply| Command::PrepareSignOut(device, reply))
            .await??;
        let is_signed_out = self.sign_out_device(device).await;
        self.ask(|reply| Command::FinishSignOut(device, is_signed_out, reply))
            .await?;
        Ok(is_signed_out)
    }

    async fn sign_out_device(&self, device: DeviceId) -> bool {
        match self.server.remove_device(device).await {
            Ok(()) => true,
            // The server no longer has it: removed already, so signed out all the same.
            Err(error) if error.code == ErrorCode::NotFound => true,
            Err(error) => {
                tracing::info!(code = %error.code, device = %short(device), "the server did not sign a phone out");
                false
            }
        }
    }

    pub(crate) async fn activity(
        &self,
        phone: String,
        limit: usize,
    ) -> Result<Vec<cm_proto::RemoteActivity>, ApiError> {
        let id = self
            .ask(|reply| Command::IsPaired(phone.clone(), reply))
            .await?
            .ok_or_else(|| ApiError::not_found("phone", &phone))?;
        let records = self.keep.activity(id, &audit::SHOWN, limit).await?;
        Ok(records.into_iter().filter_map(audit::activity).collect())
    }

    pub(crate) async fn before_sign_out(&self) {
        let _ = self.ask(Command::BeforeSignOut).await;
    }

    /// Records `entry` in the audit log, for `phone` when it names a paired one.
    pub(crate) async fn audit(&self, entry: audit::Entry, phone: Option<String>) {
        let _ = self.commands.send(Command::Audit(entry, phone)).await;
    }

    pub(crate) async fn void(&self, reason: VoidReason) {
        let _ = self.ask(|reply| Command::Void(reason, reply)).await;
    }
}

fn stopped() -> ApiError {
    ApiError::internal("phone remote control has stopped")
}

/// The computer's name as a phone may show it: what a name may not hold dropped, at most 64
/// bytes, never empty.
pub(crate) fn computer_name(name: &str) -> String {
    let fitted = cm_remote::fit_text(name, cm_remote::MAX_NAME_LEN);
    if fitted.is_empty() {
        "Computer".to_owned()
    } else {
        fitted
    }
}

/// A device id for logs: its first eight hex digits.
pub(crate) fn short(device: DeviceId) -> String {
    let text = device.to_string();
    text[..8].to_owned()
}
