//! What the page of a linked window may ask of this computer. It is the app's own page, but what
//! it shows comes from a daemon nobody here answers for, so it has only the commands listed in
//! [`ALLOWED`]: the others are refused the way they are wherever the daemon runs on another
//! computer. A command that would open or change something here asks the person itself.

use cm_model::plain_text::quotable_line;
use cm_model::{Appearance, LanguagePreference};
use cm_proto::{ApiError, LinkedWindow, PluginImage};
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::{Invoke, Request};
use tauri::{AppHandle, Manager, Webview, Wry};

use super::child::Closing;
use super::trust;
use crate::link::remote_refusal;

/// As the daemon cuts it.
const MAX_LABEL_CHARS: usize = 80;

/// What the page shows of the window itself.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowInfo {
    /// The plugin that opened it, in the app's language.
    plugin: String,
    icon: Option<PluginImage>,
    title: String,
    /// Whose computer it shows, to stand between quotation marks: they chose the name.
    pub(super) banner_label: String,
    appearance: Appearance,
    language: LanguagePreference,
}

impl From<&LinkedWindow> for WindowInfo {
    fn from(window: &LinkedWindow) -> Self {
        Self {
            plugin: window.name.clone(),
            icon: window.icon.clone(),
            title: window.title.clone(),
            banner_label: quotable_line(&window.banner_label, MAX_LABEL_CHARS),
            appearance: window.appearance,
            language: window.language,
        }
    }
}

/// What this window is, when it is a linked one; `None` in Claude Manager itself.
#[tauri::command]
pub(crate) fn linked_window_info(app: AppHandle) -> Option<WindowInfo> {
    app.try_state::<WindowInfo>()
        .map(|info| info.inner().clone())
}

/// The person is done with this linked window.
#[tauri::command]
pub(crate) fn linked_window_end(app: AppHandle) {
    if let Some(closing) = app.try_state::<Closing>() {
        closing.by_person();
    }
}

// What follows replaces commands of the shell under the same names. They stay private: what
// Tauri makes of a command other modules can see has one name in the whole program.

/// Opens a web address in the browser, once the person agreed to that very address.
#[tauri::command]
async fn open_external(app: AppHandle, url: String) -> Result<(), ApiError> {
    trust::open_external(&app, &url).await
}

/// The person copied something in the window.
#[tauri::command]
fn clipboard_write(webview: Webview, app: AppHandle, text: String) -> Result<(), ApiError> {
    trust::check_copy(&webview.window())?;
    host::clipboard_write(app, text)
}

/// The person copied a picture in the window.
#[tauri::command]
async fn image_copy(
    webview: Webview,
    app: AppHandle,
    request: Request<'_>,
) -> Result<(), ApiError> {
    trust::check_copy(&webview.window())?;
    host::image_copy(app, request).await
}

/// Asks the page makes by itself about this app and this computer: nothing to tell, and nothing
/// happens.
macro_rules! quiet {
    ($($name:ident)+) => {$(
        #[tauri::command]
        fn $name() -> Value {
            Value::Null
        }
    )+};
}

quiet! {
    window_show
    attention_badge
    attention_request
    update_outcome
    app_location
    app_launch_blocked
}

macro_rules! allowed {
    ($($($part:ident)::+),+ $(,)?) => {
        /// Every command a linked window has, by its path.
        pub(crate) const ALLOWED: &[&str] = &[$(stringify!($($part)::+)),+];

        fn allowed() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($($part)::+),+]
        }
    };
}

use crate::commands::{app, daemon, dropped, host, menu_bar, streams};
use crate::desktop::commands as desktop;
use crate::desktop::elsewhere::commands as elsewhere;
use crate::desktop::picker::commands as picker;
use crate::desktop::shared_frames::command as shared_frames;
use crate::desktop::sound::commands as sound;

allowed![
    self::linked_window_info,
    self::linked_window_end,
    daemon::rpc,
    daemon::events_subscribe,
    daemon::connection_state,
    app::app_ready,
    app::app_quit_heard,
    menu_bar::menu_can_reopen,
    menu_bar::menu_new_tab,
    streams::terminal_open,
    streams::terminal_write,
    streams::terminal_image,
    streams::terminal_clipboard_image,
    streams::terminal_resize,
    streams::terminal_take_size,
    streams::terminal_ack,
    streams::terminal_close,
    streams::ssh_terminal_open,
    streams::logs_open,
    streams::logs_close,
    streams::chat_watch_open,
    streams::chat_watch_ack,
    streams::chat_watch_close,
    host::image_save,
    host::voice_over_running,
    dropped::dropped_image_read,
    dropped::dropped_file_read,
    desktop::desktop_open,
    desktop::desktop_close,
    desktop::desktop_statuses,
    desktop::desktop_window_attach,
    desktop::desktop_frame_done,
    desktop::desktop_input,
    desktop::desktop_paste,
    desktop::desktop_window_command,
    shared_frames::desktop_frame_fallback,
    sound::desktop_sound_attach,
    sound::desktop_sound_report,
    sound::desktop_sound_mute,
    elsewhere::desktop_take_over,
    elsewhere::desktop_dismiss,
    picker::desktop_picker_places,
    picker::desktop_picker_linux_list,
    picker::desktop_picker_answer,
    self::open_external,
    self::clipboard_write,
    self::image_copy,
    self::window_show,
    self::attention_badge,
    self::attention_request,
    self::update_outcome,
    self::app_location,
    self::app_launch_blocked,
];

fn is_allowed(command: &str) -> bool {
    ALLOWED
        .iter()
        .filter_map(|path| path.rsplit(':').next())
        .any(|name| name.trim() == command)
}

/// Answers the page's commands, refusing the ones a linked window does not have.
pub(super) fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    let allowed = allowed();
    move |invoke| {
        let command = invoke.message.command();
        if is_allowed(command) {
            return allowed(invoke);
        }
        tracing::info!(command, "refused a command a linked window does not have");
        let refusal = remote_refusal(command);
        invoke.resolver.reject(refusal);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// What a linked window may not do, each for a reason: a new command is refused there until
    /// somebody decides, and fails this test until that is written down.
    const REFUSED: &[&str] = &[
        // This computer's background service, logs and app.
        "daemon_restart",
        "logs_reveal",
        "diagnostics_collect",
        "licenses_open",
        "app_quit",
        "update_install",
        "app_move_to_applications",
        "app_launch_blocked_service",
        "autostart_get",
        "autostart_set",
        "open_system_settings",
        "enable_hypervisor_platform",
        "restart_windows",
        // Paths of this computer, which mean nothing on the other one.
        "folder_pick",
        "ssh_key_pick",
        "avatar_pick",
        "backup_pick",
        "backup_destination",
        "account_archive_pick",
        "account_archive_destination",
        "reveal_path",
        "open_in_editor",
        "shared_image_read",
        "desktop_picker_list",
        "desktop_picker_make_folder",
        "desktop_picker_browse",
        // Plugins are the other computer's own affair.
        "plugin_frame_url",
        "plugin_window_open",
        "plugin_window_feed",
        "plugin_window_call",
        "plugin_window_ready",
        "plugin_window_drag",
        "plugin_window_close",
        "plugin_window_end_grant",
        // So is who operates it, and what it has to tell the person there.
        "desktop_end_grant",
        "notice_window_feed",
        "notice_window_layout",
        "notice_window_keyboard",
        "notice_window_open",
        "notice_window_call",
        "notice_open_take",
        // What is dictated would be typed into whatever is in front here, as the other daemon
        // words it.
        "voice_toggle",
        "voice_cancel",
        "voice_state",
        "voice_permissions",
        "voice_request_permission",
        "voice_suspend_hotkey",
    ];

    #[test]
    fn every_command_of_the_app_is_allowed_or_refused_on_purpose() {
        let source = include_str!("../../build.rs");
        let start = source.find("const COMMANDS: &[&str] = &[").unwrap();
        let list = &source[start..];
        let list = &list[..list.find("];").unwrap()];
        let commands: BTreeSet<&str> = list.split('"').skip(1).step_by(2).collect();
        assert!(commands.len() > 80, "the list is read whole");
        let (allowed, refused): (BTreeSet<&str>, BTreeSet<&str>) =
            commands.iter().partition(|command| is_allowed(command));
        assert_eq!(refused, REFUSED.iter().copied().collect::<BTreeSet<_>>());
        assert_eq!(allowed.len(), ALLOWED.len(), "each is a command of the app");
    }
}
