//! What the main window asks of voice input (`docs/voice-input.md` 〈指令〉).

use cm_proto::ApiError;
use serde::Deserialize;
use tauri::{AppHandle, Manager, State};
use tokio::sync::oneshot;

use super::session::Command;
use super::state::{Permission, VoiceAccess, VoiceState};
use super::{Voice, permissions};
use crate::commands::host::{SettingsPane, open_system_settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PermissionKind {
    Microphone,
    Accessibility,
}

/// The composer's microphone button: starts recording into the composer of `tab`, or stops.
#[tauri::command]
pub(crate) async fn voice_toggle(
    app: AppHandle,
    tab: Option<String>,
) -> Result<VoiceState, ApiError> {
    let voice = voice(&app)?;
    let (reply, answer) = oneshot::channel();
    voice.send(Command::Toggle { tab, reply });
    answer
        .await
        .map_err(|_| ApiError::internal("voice input has stopped"))?
}

/// Drops the recording or its processing, or closes the failure card.
#[tauri::command]
pub(crate) fn voice_cancel(app: AppHandle) -> Result<(), ApiError> {
    voice(&app)?.send(Command::Cancel);
    Ok(())
}

/// The settings page records a new hotkey: `suspended` lets every key pass for 30 s, renewed
/// by calling again; `false`, or the main window losing the keyboard, ends it sooner.
#[tauri::command]
pub(crate) fn voice_suspend_hotkey(app: AppHandle, suspended: bool) -> Result<(), ApiError> {
    voice(&app)?.suspend_hotkey(suspended);
    Ok(())
}

#[tauri::command]
pub(crate) fn voice_state(app: AppHandle) -> Result<VoiceState, ApiError> {
    Ok(voice(&app)?.state())
}

/// Off the main thread: installing a hook that has just become possible waits for its thread.
#[tauri::command]
pub(crate) async fn voice_permissions(app: AppHandle) -> Result<VoiceAccess, ApiError> {
    let voice = voice(&app)?;
    voice.retry_hotkey();
    Ok(voice.access())
}

/// Asks the system, or opens its settings where it cannot ask again.
#[tauri::command]
pub(crate) async fn voice_request_permission(
    app: AppHandle,
    kind: PermissionKind,
) -> Result<VoiceAccess, ApiError> {
    let voice = voice(&app)?;
    match kind {
        PermissionKind::Microphone => match permissions::microphone() {
            Permission::NotDetermined => {
                permissions::request_microphone(&app).await;
            }
            Permission::Granted => {}
            _ => open_system_settings(app.clone(), SettingsPane::Microphone)?,
        },
        PermissionKind::Accessibility => {
            if permissions::request_accessibility() == Permission::Denied {
                voice.watch_trust();
            }
            voice.retry_hotkey();
        }
    }
    Ok(voice.access())
}

fn voice(app: &AppHandle) -> Result<State<'_, Voice>, ApiError> {
    app.try_state::<Voice>()
        .ok_or_else(|| ApiError::invalid_request("voice input is not available here"))
}
