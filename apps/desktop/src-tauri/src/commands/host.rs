//! Native services the interface uses: file dialogs, Finder, links, System Settings, the
//! clipboard, the login item, and VoiceOver's state. Each validates what the page sends and
//! does one narrow thing. None reads files (only the commands of `dropped` read what the person
//! dropped on the window), and only [`image_save`] writes one: to the place the person chose
//! in its own dialog, so the page can never name where.

use std::path::{Path, PathBuf};

use cm_proto::ApiError;
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Url};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tauri_plugin_dialog::{DialogExt as _, FileDialogBuilder, FilePath};
use tauri_plugin_opener::OpenerExt as _;
use tokio::sync::oneshot;

use crate::error::ShellError;
use crate::{accessibility, editor, window};

const BACKUP_EXTENSION: &str = "cmbackup";
const ACCOUNT_ARCHIVE_EXTENSION: &str = "cmaccount";
pub(crate) const MAX_PATH_BYTES: usize = 4096;
const MAX_URL_BYTES: usize = 8192;
const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_IMAGE_NAME_BYTES: usize = 100;
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const IMAGE_NAME_HEADER: &str = "x-file-name";

/// Panes of System Settings the interface sends people to.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SettingsPane {
    /// Privacy & Security › Files and Folders, where macOS keeps folder access.
    FilesAndFolders,
    Storage,
    /// Privacy & Security › Screen & System Audio Recording (macOS).
    ScreenRecording,
    /// Privacy & Security › Accessibility (macOS).
    Accessibility,
    /// Privacy & Security › Microphone; Windows' microphone privacy settings.
    Microphone,
}

impl SettingsPane {
    #[cfg(not(windows))]
    fn url(self) -> &'static str {
        match self {
            Self::FilesAndFolders => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders"
            }
            Self::Storage => "x-apple.systempreferences:com.apple.settings.Storage",
            Self::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Self::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Self::Microphone => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
        }
    }

    #[cfg(windows)]
    fn url(self) -> &'static str {
        match self {
            Self::FilesAndFolders => "ms-settings:privacy-broadfilesystemaccess",
            Self::Storage => "ms-settings:storagesense",
            Self::Microphone => "ms-settings:privacy-microphone",
            // Windows has no such permissions; the app never offers these there.
            Self::ScreenRecording | Self::Accessibility => "ms-settings:privacy",
        }
    }
}

/// A folder to share; `None` when the person cancels.
#[tauri::command]
pub(crate) async fn folder_pick(app: AppHandle) -> Result<Option<String>, ApiError> {
    let dialog = dialog(&app).set_can_create_directories(true);
    choose(|done| dialog.pick_folder(done)).await
}

/// A backup file to restore.
#[tauri::command]
pub(crate) async fn backup_pick(app: AppHandle) -> Result<Option<String>, ApiError> {
    let dialog = dialog(&app).add_filter("Claude Manager", &[BACKUP_EXTENSION]);
    choose(|done| dialog.pick_file(done)).await
}

/// A private key file for an SSH server, starting in `~/.ssh`. Only the path comes back; the
/// daemon reads the file.
#[tauri::command]
pub(crate) async fn ssh_key_pick(app: AppHandle) -> Result<Option<String>, ApiError> {
    let mut dialog = dialog(&app);
    if let Ok(home) = cm_client::user_home_dir() {
        let keys = home.join(".ssh");
        if keys.is_dir() {
            dialog = dialog.set_directory(keys);
        }
    }
    choose(|done| dialog.pick_file(done)).await
}

#[tauri::command]
pub(crate) async fn account_archive_pick(app: AppHandle) -> Result<Option<String>, ApiError> {
    let dialog = dialog(&app).add_filter("Claude Manager account", &[ACCOUNT_ARCHIVE_EXTENSION]);
    choose(|done| dialog.pick_file(done)).await
}

#[tauri::command]
pub(crate) async fn account_archive_destination(
    app: AppHandle,
    suggested_name: String,
) -> Result<Option<BackupDestination>, ApiError> {
    destination(&app, suggested_name, ACCOUNT_ARCHIVE_EXTENSION).await
}

/// Where to save a new backup.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupDestination {
    path: String,
    /// The file exists, so the save panel already asked the person to replace it.
    replaces: bool,
}

/// Asks where to save an image from a conversation and writes it there; `None` when the person
/// cancels. The bytes come as the raw request body, the suggested name in a header.
#[tauri::command]
pub(crate) async fn image_save(
    app: AppHandle,
    request: Request<'_>,
) -> Result<Option<String>, ApiError> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err(ApiError::invalid_request("the image is not raw bytes"));
    };
    if data.is_empty() || data.len() > MAX_IMAGE_BYTES {
        return Err(ApiError::invalid_request("the image has an unusable size"));
    }
    let name = request
        .headers()
        .get(IMAGE_NAME_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let extension = image_extension(name)
        .ok_or_else(|| ApiError::invalid_request("the suggested name is not an image file name"))?;
    let dialog = dialog(&app)
        .add_filter("Image", &[extension])
        .set_file_name(name)
        .set_can_create_directories(true);
    let Some(path) = choose(|done| dialog.save_file(done)).await? else {
        return Ok(None);
    };
    tokio::fs::write(&path, data)
        .await
        .map_err(|source| ApiError::from(ShellError::SaveImage { source }))?;
    Ok(Some(path))
}

/// The extension of a plain image file name, which is all a suggested name may be.
fn image_extension(name: &str) -> Option<&'static str> {
    let is_plain = !name.is_empty()
        && name.len() <= MAX_IMAGE_NAME_BYTES
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !is_plain {
        return None;
    }
    let (_, extension) = name.rsplit_once('.')?;
    IMAGE_EXTENSIONS
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(extension))
}

/// Asks where to save a new backup.
#[tauri::command]
pub(crate) async fn backup_destination(
    app: AppHandle,
    suggested_name: String,
) -> Result<Option<BackupDestination>, ApiError> {
    destination(&app, suggested_name, BACKUP_EXTENSION).await
}

async fn destination(
    app: &AppHandle,
    suggested_name: String,
    extension: &str,
) -> Result<Option<BackupDestination>, ApiError> {
    let is_plain_name = !suggested_name.is_empty()
        && suggested_name.len() <= 255
        && !suggested_name.contains(['/', '\\', '\0', ':']);
    if !is_plain_name {
        return Err(ApiError::invalid_request(
            "the suggested name is not a file name",
        ));
    }
    let dialog = dialog(app)
        .add_filter("Claude Manager", &[extension])
        .set_file_name(suggested_name)
        .set_can_create_directories(true);
    let Some(path) = choose(|done| dialog.save_file(done)).await? else {
        return Ok(None);
    };
    let replaces = tokio::fs::symlink_metadata(&path).await.is_ok();
    Ok(Some(BackupDestination { path, replaces }))
}

/// With `within`, only a path really inside one of those folders is shown: a name a crew member
/// gave reaches no further than its project.
#[tauri::command]
pub(crate) fn reveal_path(
    app: AppHandle,
    path: String,
    within: Option<Vec<String>>,
) -> Result<(), ApiError> {
    let path = absolute_path(&path)?;
    if let Some(folders) = &within {
        editor::check_within(&path, folders)?;
    }
    app.opener().reveal_item_in_dir(path).map_err(|source| {
        ShellError::Open {
            what: "Finder",
            source,
        }
        .into()
    })
}

/// Opens a link from a terminal in the default browser. Only web links: anything else could
/// launch an arbitrary app.
#[tauri::command]
pub(crate) fn open_external(app: AppHandle, url: String) -> Result<(), ApiError> {
    let url = web_url(&url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|source| {
            ShellError::Open {
                what: "the link",
                source,
            }
            .into()
        })
}

#[tauri::command]
pub(crate) fn open_system_settings(app: AppHandle, pane: SettingsPane) -> Result<(), ApiError> {
    app.opener()
        .open_url(pane.url(), None::<&str>)
        .map_err(|source| {
            ShellError::Open {
                what: "System Settings",
                source,
            }
            .into()
        })
}

#[tauri::command]
pub(crate) fn clipboard_write(app: AppHandle, text: String) -> Result<(), ApiError> {
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(ApiError::invalid_request("the text is too long to copy"));
    }
    app.clipboard()
        .write_text(text)
        .map_err(|error| ShellError::Clipboard(error).into())
}

#[tauri::command]
pub(crate) async fn autostart_get(app: AppHandle) -> Result<bool, ApiError> {
    let outcome = tokio::task::spawn_blocking(move || app.autolaunch().is_enabled())
        .await
        .map_err(ShellError::from)?;
    outcome.map_err(|error| ShellError::LoginItem(error).into())
}

/// Writes the login item again when it is on, so one from before `--login-item` carries the
/// flag (`lifecycle`) from the next login. Only the installed app's, never a development
/// build's, which would point it at the build.
#[cfg(target_os = "macos")]
pub(crate) fn renew_login_item(app: &AppHandle) {
    if !cm_platform::is_installed_app() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let login_item = app.autolaunch();
        if matches!(login_item.is_enabled(), Ok(true))
            && let Err(error) = login_item.enable()
        {
            tracing::warn!(%error, "could not renew the login item");
        }
    });
}

#[tauri::command]
pub(crate) async fn autostart_set(app: AppHandle, enabled: bool) -> Result<(), ApiError> {
    let outcome = tokio::task::spawn_blocking(move || {
        let login_item = app.autolaunch();
        if enabled {
            login_item.enable()
        } else {
            login_item.disable()
        }
    })
    .await
    .map_err(ShellError::from)?;
    outcome.map_err(|error| ShellError::LoginItem(error).into())
}

#[tauri::command]
pub(crate) fn voice_over_running() -> bool {
    accessibility::is_voice_over_running()
}

/// A file dialog shown as a sheet on the main window.
fn dialog(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    let builder = app.dialog().file();
    match window::main_window(app) {
        Some(window) => builder.set_parent(&window),
        None => builder,
    }
}

/// Shows a dialog and waits for the person's choice.
pub(crate) async fn choose(
    show: impl FnOnce(Box<dyn FnOnce(Option<FilePath>) + Send>),
) -> Result<Option<String>, ApiError> {
    let (sender, receiver) = oneshot::channel();
    show(Box::new(move |choice| {
        let _ = sender.send(choice);
    }));
    let Ok(choice) = receiver.await else {
        return Ok(None);
    };
    choice
        .map(|file| {
            let path = file.into_path().map_err(|error| {
                ApiError::internal(format!("the dialog returned no file path: {error}"))
            })?;
            path.into_os_string()
                .into_string()
                .map_err(|_| ApiError::invalid_request("the chosen path is not valid UTF-8"))
        })
        .transpose()
}

fn absolute_path(path: &str) -> Result<PathBuf, ApiError> {
    let is_valid =
        path.len() <= MAX_PATH_BYTES && !path.contains('\0') && Path::new(path).is_absolute();
    if is_valid {
        Ok(PathBuf::from(path))
    } else {
        Err(ApiError::invalid_request("expected an absolute path"))
    }
}

fn web_url(text: &str) -> Result<Url, ApiError> {
    if text.len() > MAX_URL_BYTES {
        return Err(ApiError::invalid_request("the link is too long"));
    }
    let url = Url::parse(text)
        .map_err(|error| ApiError::invalid_request(format!("not a link: {error}")))?;
    if matches!(url.scheme(), "https" | "http") && url.has_host() {
        Ok(url)
    } else {
        Err(ApiError::invalid_request("only web links can be opened"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names_must_be_plain_image_files() {
        assert_eq!(image_extension("image-20261104.png"), Some("png"));
        assert_eq!(image_extension("photo.JPG"), Some("jpg"));
        for bad in [
            "",
            "image",
            ".png",
            "../image.png",
            "a/b.png",
            "a\\b.png",
            "a b.png",
            "a.svg",
            "a.exe",
            "a.png.sh",
        ] {
            assert_eq!(image_extension(bad), None, "{bad}");
        }
        assert_eq!(image_extension(&format!("{}.png", "a".repeat(100))), None);
    }

    #[test]
    fn opens_only_web_links() {
        assert!(web_url("https://claude.ai/login").is_ok());
        assert!(web_url("http://localhost:3000/").is_ok());
        for unsafe_link in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x-apple.systempreferences:com.apple.preference.security",
            "ssh://host",
            "https:",
            "not a url",
        ] {
            assert!(web_url(unsafe_link).is_err(), "{unsafe_link}");
        }
    }

    #[test]
    fn reveals_only_absolute_paths() {
        assert!(absolute_path("/Users/me/Developer").is_ok());
        assert!(absolute_path("relative/path").is_err());
        assert!(absolute_path("/tmp/with\0nul").is_err());
        assert!(absolute_path(&format!("/{}", "a".repeat(MAX_PATH_BYTES))).is_err());
    }
}
