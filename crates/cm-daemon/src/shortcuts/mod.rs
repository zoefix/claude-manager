//! The terminal commands: `cm` plus each account's own links (`claudeN` where it has Claude,
//! `codexN` where it has Codex), all pointing at the `cm` program. The daemon installs and removes
//! them on request, keeps them in step with the accounts and what those have, and repairs them at
//! startup, for example after the app moved.

mod changes;
mod errors;
mod path_line;
mod report;

use std::path::{Component, Path, PathBuf};

use cm_model::{Instance, Profile, Provider, ShortcutPreferences, Slot};
use cm_proto::{ApiError, InstallShortcuts, ShortcutStatus};
use tokio::sync::Mutex;

use self::changes::{Account, Context};
use crate::daemon::Daemon;
use crate::errors::api;
use crate::handlers::preferences;
use crate::options::ShortcutOptions;

const MAX_DIR_LEN: usize = 1024;

pub(crate) struct Shortcuts {
    options: ShortcutOptions,
    profile: Profile,
    /// Links and shell files are shared by every request, so changes happen one at a time.
    lock: Mutex<()>,
}

impl Shortcuts {
    pub(crate) fn new(options: ShortcutOptions, profile: Profile) -> Self {
        Self {
            options,
            profile,
            lock: Mutex::new(()),
        }
    }

    /// The folder used when none is given: `~/.local/bin`, or for development builds a folder
    /// of their own, so they never shadow the installed app's commands.
    fn default_dir(&self) -> PathBuf {
        let home = &self.options.home;
        match self.profile {
            Profile::Prod => home.join(".local").join("bin"),
            Profile::Dev => home
                .join(".local")
                .join("share")
                .join(self.profile.app_id())
                .join("bin"),
        }
    }

    pub(crate) fn home(&self) -> &Path {
        &self.options.home
    }

    /// The `cm` program next to the daemon, which SSH connections also go through.
    pub(crate) fn program(&self) -> Option<&Path> {
        self.options.program.as_deref()
    }

    /// The `ssh` program to use instead of the system's own.
    pub(crate) fn ssh_client(&self) -> Option<&Path> {
        self.options.ssh.as_deref()
    }
}

pub(crate) async fn status(daemon: &Daemon) -> Result<ShortcutStatus, ApiError> {
    let context = context(daemon).await?;
    blocking(move || Ok(changes::status(&context))).await
}

pub(crate) async fn install(
    daemon: &Daemon,
    params: InstallShortcuts,
) -> Result<ShortcutStatus, ApiError> {
    let dir = params.dir.as_deref().map(requested_dir).transpose()?;
    {
        let _changing = daemon.shortcuts.lock.lock().await;
        let context = context(daemon).await?;
        let add_to_path = params.add_to_path;
        let state = blocking(move || changes::install(&context, dir, add_to_path)).await?;
        save(daemon, Some(state)).await?;
    }
    // Asking the shell again happens outside the lock, so account changes don't wait for it.
    status(daemon).await
}

pub(crate) async fn uninstall(daemon: &Daemon) -> Result<ShortcutStatus, ApiError> {
    {
        let _changing = daemon.shortcuts.lock.lock().await;
        let context = context(daemon).await?;
        blocking(move || changes::uninstall(&context)).await?;
        save(daemon, None).await?;
    }
    status(daemon).await
}

/// Runs before the daemon serves anyone.
pub(crate) async fn repair_at_startup(daemon: &Daemon) {
    if daemon.preferences.borrow().shortcuts.is_none() {
        return;
    }
    let _changing = daemon.shortcuts.lock.lock().await;
    let repaired = match context(daemon).await {
        Ok(context) => blocking(move || Ok(changes::repair(&context))).await,
        Err(error) => Err(error),
    };
    let saved = match repaired {
        Ok(Some(state)) => save(daemon, Some(state)).await,
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    };
    if let Err(error) = saved {
        tracing::warn!(code = %error.code, "could not repair the terminal commands");
    }
}

/// The account in `slot` was made or deleted, or got or lost Claude or Codex: its commands follow
/// when they are installed. Never fails the caller.
///
/// The install state is read only once the lock is held, so an install running at the same
/// time either already covers the account or is followed by this change.
pub(crate) async fn account_changed(daemon: &Daemon, slot: Slot) {
    let _changing = daemon.shortcuts.lock.lock().await;
    let outcome = match context(daemon).await {
        Ok(context) => {
            blocking(move || {
                changes::follow_account(&context, slot);
                Ok(())
            })
            .await
        }
        Err(error) => Err(error),
    };
    if let Err(error) = outcome {
        tracing::warn!(code = %error.code, "could not update the terminal commands");
    }
}

async fn context(daemon: &Daemon) -> Result<Context, ApiError> {
    let shortcuts = &daemon.shortcuts;
    let program = shortcuts.options.program.clone().ok_or_else(|| {
        ApiError::internal("the cm program next to the background service was not found")
    })?;
    // The database, not the copy in memory: a concurrent preference change can't make this
    // read stale state.
    let (instances, installed) = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.load_preferences()?.shortcuts)))
        .await?;
    Ok(Context {
        home: shortcuts.options.home.clone(),
        shell: shortcuts.options.shell.clone(),
        program,
        installed,
        accounts: instances
            .iter()
            .map(|instance| Account {
                id: instance.id,
                slot: instance.slot,
                commands: commands(instance),
            })
            .collect(),
        default_dir: shortcuts.default_dir(),
    })
}

/// The account's own commands: those that open the ones it has.
fn commands(instance: &Instance) -> Vec<String> {
    Provider::ALL
        .into_iter()
        .filter(|provider| instance.has(*provider))
        .map(|provider| instance.slot.command(provider))
        .collect()
}

async fn save(daemon: &Daemon, state: Option<ShortcutPreferences>) -> Result<(), ApiError> {
    preferences::replace_shortcuts(daemon, state)
        .await
        .map(drop)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work).await.map_err(api)?
}

#[cfg(unix)]
const SEPARATORS: &[char] = &['/'];
#[cfg(windows)]
const SEPARATORS: &[char] = &['\\', '/'];

/// Characters Windows refuses in names, and `;`, which would split the folder in two on `PATH`.
#[cfg(windows)]
const UNUSABLE: &[char] = &['<', '>', ':', '"', '|', '?', '*', ';'];

/// A folder for the links as a client sent it: absolute, without `.` or `..` steps.
fn requested_dir(dir: &str) -> Result<PathBuf, ApiError> {
    let dir = dir
        .strip_suffix(SEPARATORS)
        .filter(|dir| !dir.is_empty())
        .unwrap_or(dir);
    Some(dir)
        .filter(|dir| dir.len() <= MAX_DIR_LEN && !dir.chars().any(char::is_control))
        .and_then(plain_absolute)
        .ok_or_else(|| {
            ApiError::invalid_request("the folder for the commands must be an absolute path")
                .with_param("dir", dir.chars().take(MAX_DIR_LEN).collect::<String>())
        })
}

#[cfg(unix)]
fn plain_absolute(dir: &str) -> Option<PathBuf> {
    let path = Path::new(dir);
    let is_plain = path.is_absolute()
        && !dir.contains("//")
        && path
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
        && !dir.split('/').any(|segment| segment == ".")
        && path != Path::new("/");
    is_plain.then(|| path.to_owned())
}

/// A folder on a drive, such as `C:\Users\me\bin`, spelled with backslashes. Network shares,
/// `\\?\` and device paths are refused, and so are names ending in a dot or a space, which
/// Windows drops, so the folder made would not be the one named.
#[cfg(windows)]
fn plain_absolute(dir: &str) -> Option<PathBuf> {
    use std::path::Prefix;

    let path = Path::new(dir);
    let mut components = path.components();
    let is_on_drive = matches!(
        components.next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    let is_plain = is_on_drive
        && path.has_root()
        && components.all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
        && dir.split(SEPARATORS).skip(1).all(|name| {
            !name.is_empty() && !name.ends_with(['.', ' ']) && !name.contains(UNUSABLE)
        })
        && path.parent().is_some();
    is_plain.then(|| path.components().collect())
}

/// `path` spelled from the home folder, such as `~/.local/bin`, for messages.
#[cfg(unix)]
pub(crate) fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// `path` in full, for messages: Windows has no `~`.
#[cfg(windows)]
pub(crate) fn tilde(path: &Path, _home: &Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn accepts_only_plain_absolute_folders() {
        assert_eq!(
            requested_dir("/Users/a/bin/").unwrap(),
            Path::new("/Users/a/bin")
        );
        assert_eq!(
            requested_dir("/opt/my tools/bin").unwrap(),
            Path::new("/opt/my tools/bin")
        );
        for bad in [
            "bin",
            "~/bin",
            "/",
            "/Users/a/../b",
            "/Users/./a",
            "/Users//a",
            "/Users/a\n/bin",
            "",
        ] {
            assert!(requested_dir(bad).is_err(), "{bad:?}");
        }
        assert!(requested_dir(&format!("/{}", "x".repeat(2000))).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn accepts_only_plain_folders_on_a_drive() {
        let accepted = |dir: &str| requested_dir(dir).unwrap().display().to_string();
        assert_eq!(accepted(r"C:\Users\a\bin\"), r"C:\Users\a\bin");
        assert_eq!(
            accepted("C:/Users/a/my tools/bin/"),
            r"C:\Users\a\my tools\bin"
        );
        for bad in [
            "bin",
            "~/bin",
            "/Users/a/bin",
            r"\Users\a\bin",
            r"C:Users\a",
            r"C:\",
            "C:",
            r"C:\Users\a\..\b",
            r"C:\Users\.\a",
            r"C:\Users\\a",
            r"C:\Users\a.",
            r"C:\Users\a\bin;C:\other",
            r"C:\Users\a:stream",
            "C:\\Users\\a\n\\bin",
            r"\\server\share\bin",
            r"\\?\C:\Users\a\bin",
            r"\\.\C:\Users\a\bin",
            "",
        ] {
            assert!(requested_dir(bad).is_err(), "{bad:?}");
        }
        assert!(requested_dir(&format!(r"C:\{}", "x".repeat(2000))).is_err());
    }

    #[test]
    fn development_builds_use_a_folder_of_their_own() {
        let options = ShortcutOptions {
            home: PathBuf::from("/Users/a"),
            shell: None,
            program: None,
            ssh: None,
        };
        let dev = Shortcuts::new(options.clone(), Profile::Dev);
        assert_eq!(
            dev.default_dir(),
            Path::new("/Users/a/.local/share/dev.zoe.claude-manager.dev/bin")
        );
        let prod = Shortcuts::new(options, Profile::Prod);
        assert_eq!(prod.default_dir(), Path::new("/Users/a/.local/bin"));
        #[cfg(unix)]
        assert_eq!(tilde(&prod.default_dir(), prod.home()), "~/.local/bin");
        assert_eq!(tilde(Path::new("/opt/bin"), prod.home()), "/opt/bin");
    }

    #[cfg(windows)]
    #[test]
    fn windows_folders_are_spelled_with_backslashes_in_full() {
        let options = ShortcutOptions {
            home: PathBuf::from(r"C:\Users\a"),
            shell: None,
            program: None,
            ssh: None,
        };
        let prod = Shortcuts::new(options, Profile::Prod);
        assert_eq!(prod.default_dir().to_str(), Some(r"C:\Users\a\.local\bin"));
        assert_eq!(
            tilde(&prod.default_dir(), prod.home()),
            r"C:\Users\a\.local\bin"
        );
    }
}
