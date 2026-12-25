//! Claude Desktop in the account's Linux (docs/claude-desktop.md): Anthropic's own Linux
//! package from its apt repository, whose signing key must be the one pinned here, plus our
//! display program and its session launcher. Google Chrome, Linux's own browser, is installed
//! and streamed the same way (`chrome`). One installation at a time per account and app; the
//! session itself is a plain exec channel whose bytes the daemon relays. Before Claude
//! Desktop's opens, Linux gets Claude Manager's built-in features for it (`features`). Opening
//! never waits for a newer app: both are updated in the background (`updates`). A graceful
//! stop ends the open sessions before Linux powers off (`ending`).

mod account;
mod chrome;
mod ending;
mod features;
mod flight;
mod install;
mod remove;
mod scope;
mod script;
mod status;
mod updates;

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_model::DesktopApp;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

pub use self::account::DESKTOP_ACCOUNT_HOOK;
pub(crate) use self::account::watch as watch_account;
pub use self::chrome::ChromeError;
pub(crate) use self::chrome::{
    check_present as check_chrome, keep_installed as keep_chrome_installed,
    update_when_due as update_chrome_when_due,
};
pub(crate) use self::ending::{DESKTOP_END_LIMIT, OpenDesktops};
pub use self::features::{
    ChatConfigState, DESKTOP_CHAT_PREFIX, DesktopPlugin, DesktopPreparation, DesktopPrepared,
    PluginProblem,
};
pub(crate) use self::flight::Flights;
pub(crate) use self::remove::remove as remove_claude_desktop;
pub(crate) use self::updates::Updates;
use crate::error::{InstanceError, Result, chain};
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::session::{self, SessionCommand, SessionHandle, SessionRequest};

/// Where our two programs live in Linux.
const DISPLAY_PATH: &str = "/usr/local/libexec/cm/cm-desktop-display";
const LAUNCHER_PATH: &str = "/usr/local/libexec/cm/cm-desktop-session";
const LAUNCHER: &str = include_str!("cm-desktop-session");
/// Google Chrome's launcher: as Claude Desktop's, with the same keyring.
const CHROME_LAUNCHER_PATH: &str = "/usr/local/libexec/cm/cm-chrome-session";
/// The display program's file chooser portal, and xdg-desktop-portal's choice of it for the
/// session's desktop (`XDG_CURRENT_DESKTOP=ClaudeManager`): folder choosers only, the rest
/// stays with GTK's.
const PORTAL_PATH: &str = "/usr/share/xdg-desktop-portal/portals/claudemanager.portal";
const PORTAL: &str = include_str!("claudemanager.portal");
const PORTALS_CONF_PATH: &str = "/usr/share/xdg-desktop-portal/claudemanager-portals.conf";
const PORTALS_CONF: &str = include_str!("claudemanager-portals.conf");
/// The sha256 of our files as installed, and when apt last looked for a newer Claude Desktop.
const STATE_PATH: &str = "/var/lib/cm/desktop/state";
/// Held shared by every open session of Claude Desktop (`cm-desktop-session`), and exclusively
/// by an update while it installs (`script::update`).
const LOCK_PATH: &str = "/var/lib/cm/desktop/lock";
/// What Claude Desktop needs. `libglib2.0-bin` satisfies its trash dependency before apt
/// would pick KDE's; without recommends, apt leaves out the QEMU that Cowork would use.
const PACKAGES: [&str; 6] = [
    "libglib2.0-bin",
    "gnome-keyring",
    "dbus-user-session",
    "xdg-desktop-portal-gtk",
    "fonts-noto-cjk",
    "claude-desktop",
];
/// Linux architectures Anthropic builds Claude Desktop for.
const ARCHITECTURES: [&str; 2] = ["amd64", "arm64"];
/// The display program is a static binary of a few MB; anything this large is not it.
const MAX_DISPLAY_BYTES: u64 = 64 * 1024 * 1024;
/// apt timers are off in our guests, so Claude Desktop's updates are ours to fetch.
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Claude Manager's display program for Linux, as shipped with the app.
#[derive(Debug, Clone)]
pub struct DesktopAssets {
    display: PathBuf,
    /// The hash a signed inventory gives for it (Windows); the file must match.
    pinned: Option<[u8; 32]>,
}

impl DesktopAssets {
    /// The display program at `display`, read whenever it is needed.
    pub fn new(display: PathBuf) -> Self {
        Self {
            display,
            pinned: None,
        }
    }

    /// The same, for a file whose hash was signed.
    pub fn pinned(display: PathBuf, sha256: [u8; 32]) -> Self {
        Self {
            display,
            pinned: Some(sha256),
        }
    }

    pub fn display_path(&self) -> &Path {
        &self.display
    }

    /// Reads and hashes our files. Blocks.
    fn load(&self) -> Result<Payload, DesktopError> {
        let unusable = |source| DesktopError::Display {
            path: self.display.clone(),
            source,
        };
        let metadata = std::fs::symlink_metadata(&self.display).map_err(unusable)?;
        if !metadata.is_file() || metadata.len() > MAX_DISPLAY_BYTES {
            return Err(unusable(io::Error::new(
                io::ErrorKind::InvalidData,
                "not a regular file of at most 64 MiB",
            )));
        }
        let mut display = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
        File::open(&self.display)
            .and_then(|file| file.take(MAX_DISPLAY_BYTES + 1).read_to_end(&mut display))
            .map_err(unusable)?;
        let digest: [u8; 32] = Sha256::digest(&display).into();
        if self.pinned.is_some_and(|pinned| pinned != digest) {
            return Err(unusable(io::Error::new(
                io::ErrorKind::InvalidData,
                "it differs from its signed hash",
            )));
        }
        Ok(Payload {
            display: Bytes::from(display),
            hashes: Hashes {
                display: hex(&digest),
                launcher: hex(&Sha256::digest(LAUNCHER.as_bytes())),
                portal: portal_hash(),
            },
        })
    }

    async fn load_blocking(&self) -> Result<Payload> {
        let assets = self.clone();
        Ok(tokio::task::spawn_blocking(move || assets.load())
            .await
            .map_err(InstanceError::join("reading the display program"))??)
    }
}

/// Which window buttons Claude Desktop draws itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopButtons {
    /// The Mac's own traffic lights stand in for them.
    Hidden,
    /// Frameless Windows windows show Claude Desktop's own.
    Default,
}

impl DesktopButtons {
    fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Default => "default",
        }
    }
}

/// How a desktop app's session opens; the launcher hands these to the display program, which
/// starts the app with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSession {
    /// Claude Desktop, or Google Chrome, which takes none of what is Claude Desktop's alone
    /// below.
    pub app: DesktopApp,
    pub buttons: DesktopButtons,
    /// Claude Manager's plugin for the Code tab, as [`DesktopPrepared::plugin_dir`] gave it.
    pub plugin_dir: Option<String>,
    /// Whether the Code tab runs commands through the build guard's shell; only once this
    /// boot of Linux has it (`InstanceRuntime::has_build_guard`).
    pub has_shell_prefix: bool,
}

/// Claude Desktop's.
impl From<DesktopButtons> for DesktopSession {
    fn from(buttons: DesktopButtons) -> Self {
        Self::new(DesktopApp::Claude, buttons)
    }
}

impl DesktopSession {
    /// `app`'s session with these window buttons and nothing more.
    pub fn new(app: DesktopApp, buttons: DesktopButtons) -> Self {
        Self {
            app,
            buttons,
            plugin_dir: None,
            has_shell_prefix: false,
        }
    }

    /// The launcher's command line (docs/claude-desktop.md〈介面約定〉). Either launcher reads
    /// the password of the account's keyring from the first line of stdin before the display
    /// protocol.
    pub fn argv(&self) -> Vec<String> {
        let launcher = match self.app {
            DesktopApp::Claude => LAUNCHER_PATH,
            DesktopApp::Chrome => CHROME_LAUNCHER_PATH,
        };
        let mut argv = vec![
            launcher.to_owned(),
            "--buttons".to_owned(),
            self.buttons.as_str().to_owned(),
        ];
        if self.app == DesktopApp::Chrome {
            return argv;
        }
        if let Some(folder) = &self.plugin_dir {
            argv.extend(["--plugin-dir".to_owned(), folder.clone()]);
        }
        if self.has_shell_prefix {
            argv.extend([
                "--shell-prefix".to_owned(),
                crate::builds::SHELL_PREFIX.to_owned(),
            ]);
        }
        argv
    }
}

/// How far an installation or update of Claude Desktop is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopProgress {
    /// Bytes Linux received through the proxy so far.
    pub received: u64,
    /// What it will have received when the download is done, once apt knows.
    pub total: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    #[error("Claude Desktop has no Linux build for {0}")]
    Unsupported(String),
    #[error("the signing key of Claude Desktop's package repository is not the pinned one")]
    SigningKey,
    #[error("downloading Claude Desktop failed: {0}")]
    Download(String),
    #[error("installing Claude Desktop failed: {0}")]
    Failed(String),
    #[error("cannot use the display program {path}")]
    Display {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Our files and their hashes, as they are to be installed.
struct Payload {
    display: Bytes,
    hashes: Hashes,
}

/// Lowercase hex sha256 of our files: the two programs, and the portal's two files together.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hashes {
    display: String,
    launcher: String,
    portal: String,
}

/// Neither file holds a NUL, so the pair hashes unambiguously.
fn portal_hash() -> String {
    hex(&Sha256::digest(
        format!("{PORTAL}\0{PORTALS_CONF}").as_bytes(),
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `app`, what it needs, and our current files are in place. Only while Linux is
/// ready; never counts as activity.
pub(crate) async fn is_installed(
    inner: &Arc<Inner>,
    assets: &DesktopAssets,
    app: DesktopApp,
) -> Result<bool> {
    if app == DesktopApp::Chrome {
        return chrome::is_installed(inner, assets).await;
    }
    let payload = assets.load_blocking().await?;
    let found = status::read(inner).await?;
    Ok(found.is_current(&payload.hashes))
}

/// Installs `app`, or brings our files up to date; never updates the app itself (`updates`).
/// Concurrent callers wait for one run and all see its progress; a caller that gives up does
/// not cut it short.
pub(crate) async fn install(
    inner: &Arc<Inner>,
    assets: &DesktopAssets,
    app: DesktopApp,
    progress: &mut (dyn FnMut(DesktopProgress) + Send),
) -> Result<()> {
    match app {
        DesktopApp::Claude => flight::join(inner, assets, progress).await,
        DesktopApp::Chrome => chrome::install(inner, assets, progress).await,
    }
}

/// After a boot of a Linux that is set up, and once first-time setup is done: Claude
/// Desktop's once-a-day update where it is installed, in the background (`updates`), and
/// Google Chrome's for as long as Linux runs.
pub(crate) fn spawn_update(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    if !machine.is_set_up() {
        return;
    }
    if inner.has_claude() {
        spawn_app_update(inner, &machine.tasks, DesktopApp::Claude);
    }
    chrome::keep_updated(inner, &machine.tasks);
}

/// `app`'s update when it is due, in the background until Linux stops (`tasks`).
fn spawn_app_update(inner: &Arc<Inner>, tasks: &CancellationToken, app: DesktopApp) {
    let inner = Arc::clone(inner);
    let tasks = tasks.clone();
    tokio::spawn(async move {
        let updating = async {
            match app {
                DesktopApp::Claude => flight::update_when_due(&inner).await,
                DesktopApp::Chrome => chrome::update_when_due(&inner).await,
            }
        };
        match tasks.run_until_cancelled(updating).await {
            // Linux stopping under it is no news, nor is Claude taken away.
            None
            | Some(
                Ok(())
                | Err(InstanceError::NotRunning | InstanceError::ShutDown | InstanceError::NoClaude),
            ) => {}
            Some(Err(error)) => {
                let name = install::name(app);
                inner.warn(format!("cannot update {name}: {}", chain(&error)));
            }
        }
    });
}

/// Writes Claude Manager's plugin for the Code tab and merges our Chat tab entries.
pub(crate) async fn prepare(
    inner: &Arc<Inner>,
    preparation: &DesktopPreparation,
) -> Result<DesktopPrepared> {
    features::prepare(inner, preparation).await
}

/// A desktop app's session: the launcher reads the keyring password from the first line of
/// stdin, and the display protocol follows both ways. Counts as activity while it is
/// open; a graceful stop ends it before Linux powers off.
pub(crate) async fn open_session(
    inner: &Arc<Inner>,
    session: &DesktopSession,
) -> Result<SessionHandle> {
    let is_claudes = session.app == DesktopApp::Claude;
    if is_claudes {
        inner.require_claude()?;
    }
    let request = SessionRequest {
        cwd: PathBuf::from("/"),
        command: SessionCommand::Exec(session.argv()),
        pty: None,
        env: Vec::new(),
        is_task: false,
    };
    let (mut handle, machine) = session::open_in_linux(inner, request).await?;
    let (ended, has_ended) = machine.desktops.add(handle.input().clone(), session.app);
    handle.on_end(ended);
    // Once the app's last session ends, an update it held back installs: Claude Desktop's, or
    // Google Chrome's after a session of a launcher that held its lock to the end.
    let (app, after) = (session.app, Arc::clone(inner));
    let machine_after = Arc::clone(&machine);
    tokio::spawn(async move {
        let tasks = machine_after.tasks.clone();
        if tasks
            .run_until_cancelled(has_ended.cancelled())
            .await
            .is_some()
            && !machine_after.desktops.has_open_app(app)
        {
            spawn_app_update(&after, &tasks, app);
        }
    });
    // A stop that began meanwhile may have ended the sessions it knew of already, and so may
    // whoever took Claude away.
    if machine.tasks.is_cancelled() {
        return Err(InstanceError::NotRunning);
    }
    if is_claudes {
        inner.require_claude()?;
    }
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_program_must_match_its_signed_hash() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cm-desktop-display");
        std::fs::write(&path, b"\x7fELF display").unwrap();
        let payload = DesktopAssets::new(path.clone()).load().unwrap();
        assert_eq!(&payload.display[..], b"\x7fELF display");
        assert_eq!(
            payload.hashes.display,
            hex(&Sha256::digest(b"\x7fELF display"))
        );
        assert_eq!(payload.hashes.launcher.len(), 64);
        assert_eq!(payload.hashes.portal, portal_hash());
        let signed: [u8; 32] = Sha256::digest(b"\x7fELF display").into();
        assert!(DesktopAssets::pinned(path.clone(), signed).load().is_ok());
        let mut other = signed;
        other[0] ^= 1;
        assert!(matches!(
            DesktopAssets::pinned(path.clone(), other).load(),
            Err(DesktopError::Display { .. })
        ));
        #[cfg(unix)]
        {
            let link = directory.path().join("link");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(
                DesktopAssets::new(link).load().is_err(),
                "links are refused"
            );
        }
        assert!(
            DesktopAssets::new(directory.path().join("missing"))
                .load()
                .is_err()
        );
    }

    #[test]
    fn the_launcher_gets_the_plugin_and_the_shell_only_when_there_are_some() {
        assert_eq!(
            DesktopSession::from(DesktopButtons::Hidden).argv(),
            [LAUNCHER_PATH, "--buttons", "hidden"]
        );
        let session = DesktopSession {
            app: DesktopApp::Claude,
            buttons: DesktopButtons::Default,
            plugin_dir: Some("/home/u/.cache/cm-desktop/plugin-0123456789abcdef".to_owned()),
            has_shell_prefix: true,
        };
        let chrome = DesktopSession {
            app: DesktopApp::Chrome,
            ..session.clone()
        };
        assert_eq!(
            chrome.argv(),
            [CHROME_LAUNCHER_PATH, "--buttons", "default"],
            "what is Claude Desktop's alone stays out"
        );
        assert_eq!(
            session.argv(),
            [
                LAUNCHER_PATH,
                "--buttons",
                "default",
                "--plugin-dir",
                "/home/u/.cache/cm-desktop/plugin-0123456789abcdef",
                "--shell-prefix",
                "/usr/local/libexec/cm/claude-shell",
            ]
        );
        assert!(
            LAUNCHER.ends_with(" --stderr-fd 3 --stdin-fd 4 --stdout-fd 5 \"$@\"\n"),
            "the launcher passes its arguments on, and the protocol on its own descriptors"
        );
        assert!(LAUNCHER.contains("exec 3>&2 4<&0 5>&1 0</dev/null 1>/dev/null 2>/dev/null\n"));
    }

    #[test]
    fn both_launchers_read_the_password_before_anything_else_and_take_their_lock() {
        let take = "\n    exec 9<\"$lock\"\n    flock -s -w 120 9 || true\n";
        for (launcher, lock) in [(LAUNCHER, LOCK_PATH), (chrome::LAUNCHER, chrome::LOCK_PATH)] {
            assert!(launcher.contains(&format!("\nlock={lock}\n")));
            assert!(launcher.contains(take));
            let first = launcher
                .lines()
                .find(|line| line.contains("read") || line.contains("exec"))
                .unwrap_or_default();
            assert_eq!(first, "IFS= read -r secret");
            assert!(launcher.contains("unset secret"));
            assert!(launcher.contains("mkfifo -m 0600 \"$session/unlock\"\n"));
            assert!(launcher.contains(DISPLAY_PATH));
        }
        // Claude Desktop's session holds it to the end, Chrome's only while Chrome starts.
        assert!(!LAUNCHER.contains("9<&-"));
        let start = "    sleep 60 </dev/null >/dev/null 2>&1 &\n    exec 9<&-\nfi\n";
        assert!(chrome::LAUNCHER.contains(&format!("{take}{start}")));
    }
}
