//! The app's `remote.*` methods (docs/protocol.md, 「手機遙控」).
//!
//! What changes phone remote control — the switch, pairing, a phone's switches, removing or
//! signing out — only the app's own windows may ask for, to avoid mistakes from scripts and the
//! command line tool; it is no security boundary. Reading the status and the activity, and
//! reconnecting, any client may.
//!
//! The boundary is the system's own verification of the person, which the subsystem asks for
//! itself before whatever lets a phone in or lets it do more: showing a QR code, turning phone
//! remote control on, and turning any of a phone's switches on (`remote::presence`). Allowing
//! the request a QR code took needs no second verification, but only the connection that asked
//! for that QR code may give it. A program running as the same user can talk to the daemon and
//! call itself the app, so the client's own word decides nothing more than that.

use cm_proto::{
    AnswerPairing, ApiError, ClientKind, ErrorCode, Event, MAX_PHONE_NAME_BYTES,
    MAX_REMOTE_ACTIVITY, PairedPhone, PairedPhoneRemoved, PairingQr, PairingView,
    PhoneNoticeTarget, PhoneTerminalTarget, RemoteActivity, RemoteActivityQuery, RemoteStatus,
    RemovePairedPhone, SetRemoteEnabled, UpdatePairedPhone,
};

use crate::connection::ConnectionId;
use crate::daemon::Daemon;
use crate::remote::AuditEntry;

/// Who asks: the kind its hello claimed, and its connection.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Caller {
    pub(crate) client: ClientKind,
    pub(crate) connection: ConnectionId,
}

fn app_only(client: ClientKind, method: &str) -> Result<(), ApiError> {
    if client == ClientKind::Gui {
        return Ok(());
    }
    Err(
        ApiError::invalid_request(format!("only the app's windows call {method}"))
            .with_param("method", method),
    )
}

/// [`app_only`], leaving a trace of every refusal in the audit log, for `phone` when the request
/// names a paired one.
async fn for_the_app(
    daemon: &Daemon,
    client: ClientKind,
    method: &str,
    phone: Option<&str>,
) -> Result<(), ApiError> {
    let refused = app_only(client, method);
    if refused.is_err() {
        daemon
            .remote
            .audit(AuditEntry::LocalRefused, phone.map(str::to_owned))
            .await;
    }
    refused
}

pub(crate) async fn status(daemon: &Daemon) -> Result<RemoteStatus, ApiError> {
    daemon.remote.status().await
}

/// Saves the `phoneRemote` preference and switches. Turning it on has the system verify the
/// person first, unless it is on already, and switches before the preference is saved: the
/// keychain has to take it, and a preference that could not be saved turns it off again.
pub(crate) async fn set_enabled(
    daemon: &Daemon,
    params: SetRemoteEnabled,
    client: ClientKind,
) -> Result<RemoteStatus, ApiError> {
    for_the_app(daemon, client, "remote.setEnabled", None).await?;
    let enabled = params.enabled;
    if enabled {
        let confirmed = daemon.remote.confirm_turning_on().await?;
        daemon.remote.set_enabled(true, confirmed).await?;
    }
    let saved = daemon
        .store
        .call(move |store| {
            let mut preferences = store.load_preferences()?;
            preferences.phone_remote = enabled;
            store.save_preferences(&preferences)?;
            Ok(preferences)
        })
        .await;
    let preferences = match saved {
        Ok(preferences) => preferences,
        Err(error) => {
            if enabled {
                let _ = daemon.remote.set_enabled(false, None).await;
            }
            return Err(error);
        }
    };
    daemon.preferences.send_replace(preferences.clone());
    daemon
        .events
        .publish(Event::PrefsChanged(Box::new(preferences)));
    daemon.remote.set_enabled(enabled, None).await
}

pub(crate) async fn reconnect(daemon: &Daemon) -> Result<(), ApiError> {
    daemon.remote.reconnect().await
}

/// The QR text holds the pairing's one-time secret and the member's sign-in code: the system
/// verifies the person before a window gets it, and each time it does is recorded.
pub(crate) async fn pair_begin(daemon: &Daemon, caller: Caller) -> Result<PairingQr, ApiError> {
    for_the_app(daemon, caller.client, "remote.pairBegin", None).await?;
    let qr = daemon.remote.begin_pairing(caller.connection).await?;
    daemon.remote.audit(AuditEntry::QrShown, None).await;
    Ok(qr)
}

/// Ending a pairing refuses the phone that asked, so it is an answer too.
pub(crate) async fn pair_cancel(daemon: &Daemon, client: ClientKind) -> Result<(), ApiError> {
    for_the_app(daemon, client, "remote.pairCancel", None).await?;
    daemon.remote.cancel_pairing().await
}

pub(crate) async fn pair_answer(
    daemon: &Daemon,
    params: AnswerPairing,
    caller: Caller,
) -> Result<PairingView, ApiError> {
    for_the_app(daemon, caller.client, "remote.pairAnswer", None).await?;
    daemon
        .remote
        .answer_pairing(params, caller.connection)
        .await
}

/// Renaming and the three switches: turning any on has the system verify the person first, and
/// each change of a switch is recorded.
pub(crate) async fn phone_set(
    daemon: &Daemon,
    params: UpdatePairedPhone,
    client: ClientKind,
) -> Result<PairedPhone, ApiError> {
    for_the_app(
        daemon,
        client,
        "remote.phoneSet",
        Some(params.phone.as_str()),
    )
    .await?;
    if let Some(name) = &params.name {
        check_name(name.as_str())?;
    }
    daemon.remote.set_phone(params).await
}

pub(crate) async fn phone_remove(
    daemon: &Daemon,
    params: RemovePairedPhone,
    client: ClientKind,
) -> Result<PairedPhoneRemoved, ApiError> {
    for_the_app(
        daemon,
        client,
        "remote.phoneRemove",
        Some(params.phone.as_str()),
    )
    .await?;
    let is_signed_out = daemon
        .remote
        .remove_phone(params.phone, params.sign_out)
        .await?;
    Ok(PairedPhoneRemoved { is_signed_out })
}

pub(crate) async fn notice_dismiss(
    daemon: &Daemon,
    params: PhoneNoticeTarget,
    client: ClientKind,
) -> Result<(), ApiError> {
    for_the_app(daemon, client, "remote.noticeDismiss", None).await?;
    daemon.remote.dismiss_notice(params.device).await
}

/// Only a device a notice names: the member's other computers are never signed out here.
pub(crate) async fn phone_sign_out(
    daemon: &Daemon,
    params: PhoneNoticeTarget,
    client: ClientKind,
) -> Result<PairedPhoneRemoved, ApiError> {
    for_the_app(daemon, client, "remote.phoneSignOut", None).await?;
    let is_signed_out = daemon.remote.sign_out_phone(params.device).await?;
    Ok(PairedPhoneRemoved { is_signed_out })
}

/// The app sends a phone away from one host's terminal: each opening it has there ends with
/// `closedOnComputer`, and the phone may open it again. Nothing happens when it has none.
pub(crate) async fn phone_terminal_end(
    daemon: &Daemon,
    params: PhoneTerminalTarget,
    client: ClientKind,
) -> Result<(), ApiError> {
    for_the_app(
        daemon,
        client,
        "remote.phoneTerminalEnd",
        Some(params.phone.as_str()),
    )
    .await?;
    if let Ok(phone) = params.phone.parse() {
        let ended = daemon.phone_terminals.end_at(phone, &params.host);
        tracing::info!(ended, "the app sent a phone away from a terminal");
    }
    Ok(())
}

pub(crate) async fn activity(
    daemon: &Daemon,
    params: RemoteActivityQuery,
) -> Result<Vec<RemoteActivity>, ApiError> {
    let limit = params.limit.unwrap_or(MAX_REMOTE_ACTIVITY);
    if !(1..=MAX_REMOTE_ACTIVITY).contains(&limit) {
        return Err(ApiError::invalid_request("limit must be 1 to 50")
            .with_param("max", MAX_REMOTE_ACTIVITY));
    }
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    daemon.remote.activity(params.phone, limit).await
}

/// 1 to 64 bytes, no control or format characters, no white space around it: exactly what
/// `cm_remote`'s fitting leaves unchanged.
pub(crate) fn check_name(name: &str) -> Result<(), ApiError> {
    let reason = if name.is_empty() {
        Some("empty")
    } else if name.len() > MAX_PHONE_NAME_BYTES {
        Some("too_long")
    } else if cm_remote::fit_text(name, MAX_PHONE_NAME_BYTES) != name {
        Some("invalid_characters")
    } else {
        None
    };
    match reason {
        Some(reason) => Err(
            ApiError::new(ErrorCode::InvalidName, "the phone name is not allowed")
                .with_param("reason", reason),
        ),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_for_the_app_s_windows() {
        assert!(app_only(ClientKind::Gui, "remote.phoneSet").is_ok());
        let refused = app_only(ClientKind::Cli, "remote.phoneSet").unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("method"), Some("remote.phoneSet"));
    }

    #[test]
    fn names_are_checked_as_the_settings_promise() {
        assert!(check_name("Zoe 的 iPhone").is_ok());
        assert!(check_name(&"a".repeat(64)).is_ok());
        for bad in [
            "",
            " Pixel",
            "Pixel ",
            "Pix\nel",
            "Pix\u{202E}el",
            &"a".repeat(65),
        ] {
            let error = check_name(bad).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidName);
        }
    }
}
