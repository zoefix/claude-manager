//! Claude Desktop in a real account's Linux: where the app keeps the display program, its
//! installation through cm-instance, Claude Manager's built-in features for it
//! (`desktop_features`), and its session carried like any other session's bytes.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_instance::{ChromeError, DesktopButtons, DesktopError, DesktopSession, InstanceError};
use cm_proto::{ApiError, DesktopApp, DesktopInstallProgress, ErrorCode};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{RealAccount, desktop_features, mapping};
use crate::errors::Chain;
use crate::runtime::SessionIo;

/// Chunks buffered in each direction; a full queue slows the other side down.
const QUEUE_DEPTH: usize = 64;
const DISPLAY_NAME: &str = "cm-desktop-display";
/// How long reading the account's MCP settings may hold up the opening, as for a session.
const OFFER_LIMIT: Duration = Duration::from_secs(15);
/// How soon the account Claude Desktop is signed in with may be read again.
const ACCOUNT_AGAIN: Duration = Duration::from_secs(1);
/// Between runs of the watcher in Linux; one normally lasts most of an hour.
const WATCH_AFTER_ERROR: Duration = Duration::from_secs(5);

/// In the app, `Resources/linux-desktop/` beside the helper's `MacOS/`; in a development build,
/// `linux-desktop/` next to the helper, where `just helper` puts it.
#[cfg(target_os = "macos")]
pub(super) fn bundled(helper: &std::path::Path) -> Option<cm_instance::DesktopAssets> {
    let programs = helper.parent()?;
    let found = [
        programs
            .join("../Resources/linux-desktop")
            .join(DISPLAY_NAME),
        programs.join("linux-desktop").join(DISPLAY_NAME),
    ]
    .into_iter()
    .find(|path| path.is_file());
    match found {
        Some(path) => {
            tracing::info!(path = %path.display(), "Claude Desktop's display program ships with this build");
            Some(cm_instance::DesktopAssets::new(path))
        }
        None => {
            tracing::warn!("this build has no display program for Claude Desktop");
            None
        }
    }
}

impl RealAccount {
    /// Installs or updates `app` in Linux when needed, telling `progress` how the download
    /// goes. Linux must be running.
    pub(crate) async fn prepare_desktop(
        &self,
        app: DesktopApp,
        progress: &mut (dyn FnMut(DesktopInstallProgress) + Send),
    ) -> Result<(), ApiError> {
        let Some(assets) = self.desktop.as_ref() else {
            return Err(ApiError::internal(format!(
                "this build has no {DISPLAY_NAME} for Claude Desktop"
            )));
        };
        let mut report = |found: cm_instance::DesktopProgress| {
            progress(DesktopInstallProgress {
                received: found.received,
                total: found.total,
            });
        };
        self.runtime
            .install_desktop(assets, app, &mut report)
            .await
            .map_err(|error| app_error(error, &self.command(), app))
    }

    pub(crate) async fn has_browser(&self) -> bool {
        self.runtime.check_chrome().await.unwrap_or_else(|error| {
            tracing::debug!(instance = %self.id, %error, "cannot tell whether Linux has Google Chrome");
            self.runtime.has_chrome()
        })
    }

    pub(crate) async fn is_listening(&self, port: u16) -> bool {
        self.runtime
            .is_listening(port)
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(instance = %self.id, %error, "cannot tell what listens in Linux");
                true
            })
    }

    /// `app`'s session, its bytes through the daemon's channels. Claude Desktop's has Claude
    /// Manager's features put in place in Linux first; Google Chrome's has none, and nothing
    /// follows who is signed in there.
    pub(crate) async fn open_desktop(
        self: &Arc<Self>,
        app: DesktopApp,
        buttons: DesktopButtons,
    ) -> Result<SessionIo, ApiError> {
        let running = self.runtime.tcp_generation();
        let session = match app {
            DesktopApp::Claude => self.desktop_session(buttons).await,
            DesktopApp::Chrome => DesktopSession::new(app, buttons),
        };
        let opened = self.runtime.open_desktop_session(session).await;
        self.note_own_start(running).await?;
        let handle = opened.map_err(|error| app_error(error, &self.command(), app))?;
        let (input, input_queue) = mpsc::channel(QUEUE_DEPTH);
        let (output_queue, output) = mpsc::channel(QUEUE_DEPTH);
        let terminate = CancellationToken::new();
        let ending = terminate.clone();
        let account = Arc::downgrade(self);
        let follows = async move {
            match app {
                DesktopApp::Claude => follow_account(account).await,
                DesktopApp::Chrome => std::future::pending().await,
            }
        };
        tokio::spawn(async move {
            tokio::select! {
                () = super::session::pump(handle, input_queue, output_queue, ending, &|_, _| {}) => {}
                () = follows => {}
            }
        });
        Ok(SessionIo {
            input,
            output,
            terminate,
            ready: None,
        })
    }
}

impl RealAccount {
    /// Decides the features from what the account has now and writes them into Linux. Claude
    /// Desktop opens without what could not be had, as a session opens without its MCP
    /// servers.
    async fn desktop_session(&self, buttons: DesktopButtons) -> DesktopSession {
        let instance = self.id;
        let has_build_guard = self.runtime.has_build_guard();
        let offer = match tokio::time::timeout(
            OFFER_LIMIT,
            self.services.mcp.desktop_offer(instance),
        )
        .await
        {
            Ok(Ok(offer)) => Some(offer),
            Ok(Err(error)) => {
                tracing::warn!(%instance, code = %error.code, "cannot read the MCP settings; Claude Desktop opens without Claude Manager's servers");
                None
            }
            Err(_) => {
                tracing::warn!(%instance, "reading the MCP settings took too long; Claude Desktop opens without Claude Manager's servers");
                None
            }
        };
        let features = desktop_features::compose(offer.as_ref(), has_build_guard);
        let plugin_dir = match self
            .runtime
            .prepare_desktop_session(&features.preparation)
            .await
        {
            Ok(prepared) => {
                if let Some(problem) = prepared.plugin_problem {
                    tracing::warn!(%instance, ?problem, "could not write Claude Manager's plugin for Claude Desktop");
                }
                match prepared.chat {
                    cm_instance::ChatConfigState::Written
                    | cm_instance::ChatConfigState::Current
                    | cm_instance::ChatConfigState::Skipped => {}
                    other => {
                        tracing::warn!(%instance, state = other.as_str(), "left Claude Desktop's Chat tab servers as they were");
                    }
                }
                if prepared.conflicts > 0 {
                    tracing::info!(%instance, conflicts = prepared.conflicts, "the Chat tab has servers of its own under Claude Manager's names");
                }
                tracing::info!(
                    %instance,
                    has_plugin = prepared.plugin_dir.is_some(),
                    removed = prepared.removed,
                    chat = prepared.chat.as_str(),
                    has_build_guard,
                    "prepared Claude Desktop's start"
                );
                prepared.plugin_dir
            }
            Err(error) => {
                tracing::warn!(%instance, error = %Chain(&error), "could not prepare Claude Desktop's start; it opens without Claude Manager's plugin");
                None
            }
        };
        DesktopSession {
            app: DesktopApp::Claude,
            buttons,
            plugin_dir,
            has_shell_prefix: features.has_shell_prefix,
        }
    }
}

/// While Claude Desktop is open, reads who Linux is signed in as again whenever its Code tab says
/// or may have changed which account that is (`cm_instance::DESKTOP_ACCOUNT_HOOK`). Never ends by
/// itself: the session it belongs to does.
async fn follow_account(account: Weak<RealAccount>) {
    loop {
        let (changed, mut changes) = mpsc::channel(1);
        let watching = account
            .upgrade()
            .map(|account| (account.id, account.runtime.watch_desktop_account(changed)));
        if let Some((instance, watching)) = watching {
            let reading = async {
                while changes.recv().await.is_some() {
                    if let Some(account) = account.upgrade() {
                        account.refresh_signed_in(1);
                    }
                    tokio::time::sleep(ACCOUNT_AGAIN).await;
                }
            };
            let (watched, ()) = tokio::join!(watching, reading);
            if let Err(error) = watched {
                tracing::debug!(%instance, error = %Chain(&error), "watching Claude Desktop's account stopped");
            }
        }
        tokio::time::sleep(WATCH_AFTER_ERROR).await;
    }
}

/// [`desktop_error`] for either app, naming Google Chrome where it is the one.
fn app_error(error: InstanceError, account: &str, app: DesktopApp) -> ApiError {
    let found = match &error {
        InstanceError::Chrome(found) => chrome_error(found, &Chain(&error).to_string(), account),
        _ => desktop_error(error, account),
    };
    match app {
        DesktopApp::Claude => found,
        DesktopApp::Chrome => found.with_param("app", app.as_str()),
    }
}

/// Google Chrome's own refusals read as Claude Desktop's do.
fn chrome_error(found: &ChromeError, text: &str, account: &str) -> ApiError {
    tracing::warn!(error = %text, "Google Chrome cannot be used");
    let install_failed =
        || ApiError::new(ErrorCode::DesktopInstallFailed, text).with_param("account", account);
    match found {
        ChromeError::Unsupported(architecture) => {
            ApiError::new(ErrorCode::DesktopUnsupported, text)
                .with_param("account", account)
                .with_param("architecture", architecture)
        }
        ChromeError::SigningKey => install_failed().with_param("reason", "signing_key"),
        ChromeError::Download(_) => install_failed().with_param("reason", "download"),
        ChromeError::Failed(_) => install_failed(),
    }
}

/// Refusals of Claude Desktop itself get their own codes; Linux's own trouble reads as for any
/// other session.
fn desktop_error(error: InstanceError, account: &str) -> ApiError {
    let text = Chain(&error).to_string();
    let install_failed = |reason: Option<&str>| {
        let error =
            ApiError::new(ErrorCode::DesktopInstallFailed, &text).with_param("account", account);
        match reason {
            Some(reason) => error.with_param("reason", reason),
            None => error,
        }
    };
    let InstanceError::Desktop(found) = &error else {
        return mapping::instance_error(error, account);
    };
    tracing::warn!(error = %text, "Claude Desktop cannot be used");
    match found {
        DesktopError::Unsupported(architecture) => {
            ApiError::new(ErrorCode::DesktopUnsupported, &text)
                .with_param("account", account)
                .with_param("architecture", architecture)
        }
        DesktopError::SigningKey => install_failed(Some("signing_key")),
        DesktopError::Download(_) => install_failed(Some("download")),
        DesktopError::Failed(_) => install_failed(None),
        DesktopError::Display { .. } => ApiError::internal(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_name_the_account_and_why() {
        let key = desktop_error(DesktopError::SigningKey.into(), "claude2");
        assert_eq!(key.code, ErrorCode::DesktopInstallFailed);
        assert_eq!(key.param("account"), Some("claude2"));
        assert_eq!(key.param("reason"), Some("signing_key"));
        let other = desktop_error(DesktopError::Unsupported("armhf".into()).into(), "claude2");
        assert_eq!(other.code, ErrorCode::DesktopUnsupported);
        assert_eq!(other.param("architecture"), Some("armhf"));
        let stopped = desktop_error(InstanceError::NotRunning, "claude2");
        assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
        let chrome = app_error(
            ChromeError::Download("no route".into()).into(),
            "claude2",
            DesktopApp::Chrome,
        );
        assert_eq!(chrome.code, ErrorCode::DesktopInstallFailed);
        assert_eq!(chrome.param("app"), Some("chrome"));
        assert_eq!(chrome.param("reason"), Some("download"));
    }
}
