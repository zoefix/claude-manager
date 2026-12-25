//! Which files on this computer can tell what went wrong, and how much of each to keep. Only
//! known log locations are read; audit logs of what Claude ran, conversations and anything
//! else holding content are never candidates.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cm_model::InstanceId;
use cm_platform::Paths;
use cm_proto::FeedbackItemKind;

use super::{crash, stage};

/// Files untouched for longer than this are left out.
pub(super) const RECENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const DAEMON_DAYS: usize = 3;
const DAEMON_LOG_BYTES: u64 = 8 * 1024 * 1024;
const APP_LOGS: usize = 2;
const APP_LOG_BYTES: u64 = 4 * 1024 * 1024;
const ACCOUNT_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 100;

/// How a file's text is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Encoding {
    Utf8,
    /// Windows Error Reporting's `Report.wer`.
    Utf16,
    /// Copied as it is, never read: raw crash dumps.
    Binary,
}

/// Which part of a long file to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keep {
    /// The newest bytes: logs.
    Tail(u64),
    /// The first bytes: crash reports start with what crashed.
    Head(u64),
    /// All of it, or nothing when larger.
    Whole(u64),
}

#[derive(Debug, Clone)]
pub(super) struct Source {
    /// Its path in the report.
    pub(super) name: String,
    pub(super) kind: FeedbackItemKind,
    pub(super) path: PathBuf,
    pub(super) instance: Option<InstanceId>,
    pub(super) process: Option<String>,
    pub(super) modified: SystemTime,
    pub(super) keep: Keep,
    pub(super) encoding: Encoding,
}

#[derive(Debug, Clone)]
pub(super) struct Account {
    pub(super) id: InstanceId,
    /// Its logs' folder in the report.
    pub(super) command: String,
    /// The folder with its Linux disk, wherever that is; `None` when it can't be read.
    pub(super) linux: Option<PathBuf>,
}

/// The logs beside an account's Linux disk: the file, its kind, and its name in the report.
const LINUX_LOGS: [(&str, FeedbackItemKind, &str); 4] = [
    (
        "console.log",
        FeedbackItemKind::LinuxConsole,
        "linux/console.log",
    ),
    (
        "console.log.1",
        FeedbackItemKind::LinuxConsole,
        "linux/console.1.log",
    ),
    (
        "helper.log",
        FeedbackItemKind::LinuxHelper,
        "linux/helper.log",
    ),
    (
        "helper.log.1",
        FeedbackItemKind::LinuxHelper,
        "linux/helper.1.log",
    ),
];

/// Every candidate, newest logs first. Blocking.
pub(super) fn sources(
    paths: &Paths,
    home: &Path,
    accounts: &[Account],
    now: SystemTime,
) -> Vec<Source> {
    let mut found = daemon_logs(paths.log_dir(), now);
    found.extend(app_logs(paths.log_dir(), now));
    for account in accounts {
        found.extend(account_logs(account, now));
    }
    found.extend(crash::reports(home, now));
    found.extend(crash::dumps(home, now));
    found
}

fn daemon_logs(dir: &Path, now: SystemTime) -> Vec<Source> {
    let mut logs: Vec<(String, PathBuf, SystemTime)> = listed(dir)
        .into_iter()
        .filter(|(name, _, _)| name.starts_with("daemon.") && name.ends_with(".log"))
        .filter(|(_, _, modified)| is_recent(*modified, now))
        .collect();
    logs.sort_by(|left, right| right.0.cmp(&left.0));
    logs.into_iter()
        .take(DAEMON_DAYS)
        .map(|(name, path, modified)| Source {
            name: format!("logs/daemon/{}", safe_name(&name)),
            kind: FeedbackItemKind::DaemonLog,
            path,
            instance: None,
            process: None,
            modified,
            keep: Keep::Tail(DAEMON_LOG_BYTES),
            encoding: Encoding::Utf8,
        })
        .collect()
}

/// `gui.log` and the copies the log plugin rotated out (`gui_<time>.log`).
fn app_logs(dir: &Path, now: SystemTime) -> Vec<Source> {
    let mut logs: Vec<(String, PathBuf, SystemTime)> = listed(dir)
        .into_iter()
        .filter(|(name, _, _)| name.starts_with("gui") && name.ends_with(".log"))
        .filter(|(_, _, modified)| is_recent(*modified, now))
        .collect();
    logs.sort_by_key(|log| std::cmp::Reverse(log.2));
    logs.into_iter()
        .take(APP_LOGS)
        .map(|(name, path, modified)| Source {
            name: format!("logs/app/{}", safe_name(&name)),
            kind: FeedbackItemKind::AppLog,
            path,
            instance: None,
            process: None,
            modified,
            keep: Keep::Tail(APP_LOG_BYTES),
            encoding: Encoding::Utf8,
        })
        .collect()
}

/// Reads the logs in `linux` once, which makes copying them quick right after. A disk that hangs
/// keeps this from ending. Blocking.
pub(super) fn read_ahead(linux: &Path) {
    for (file, ..) in LINUX_LOGS {
        let _ = stage::log_tail(&linux.join(file), ACCOUNT_LOG_BYTES);
    }
}

fn account_logs(account: &Account, now: SystemTime) -> Vec<Source> {
    let Some(linux) = &account.linux else {
        return Vec::new();
    };
    LINUX_LOGS
        .iter()
        .filter_map(|(file, kind, name)| {
            let path = linux.join(file);
            let modified = regular_file(&path)?.modified().ok()?;
            is_recent(modified, now).then(|| Source {
                name: format!("accounts/{}/{name}", account.command),
                kind: *kind,
                path,
                instance: Some(account.id),
                process: None,
                modified,
                keep: Keep::Tail(ACCOUNT_LOG_BYTES),
                encoding: Encoding::Utf8,
            })
        })
        .collect()
}

/// Regular files directly in `dir`: name, path, last change. Links are never followed.
pub(super) fn listed(dir: &Path) -> Vec<(String, PathBuf, SystemTime)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            let modified = regular_file(&path)?.modified().ok()?;
            Some((name, path, modified))
        })
        .collect()
}

/// Folders directly in `dir`, by name; links are never followed.
pub(super) fn folders(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            fs::symlink_metadata(&path)
                .ok()
                .filter(Metadata::is_dir)
                .map(|_| (name, path))
        })
        .collect()
}

pub(super) fn regular_file(path: &Path) -> Option<Metadata> {
    fs::symlink_metadata(path).ok().filter(Metadata::is_file)
}

pub(super) fn is_recent(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified)
        .map_or(true, |age| age <= RECENT)
}

/// A file name that is safe as one segment of a report path.
pub(super) fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .take(MAX_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_model::Profile;

    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn picks_recent_known_logs_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, root.path().join("data"));
        let logs = paths.log_dir();
        for day in ["2026-11-12", "2026-11-13", "2026-11-14", "2026-11-15"] {
            write(&logs.join(format!("daemon.{day}.log")), day);
        }
        write(&logs.join("gui.log"), "gui");
        write(&logs.join("other.log"), "other");
        let id = InstanceId::generate();
        let instance = paths.instance_dir(id);
        let accounts = [Account {
            id,
            command: "claude3".to_owned(),
            linux: Some(instance.join("vm")),
        }];
        write(&instance.join("vm/console.log"), "boot");
        // Audit logs of what Claude ran are content, never diagnostics.
        write(&instance.join("calls.log"), "rm -rf secrets");
        let home = root.path().join("home");
        let now = SystemTime::now();
        let found = sources(&paths, &home, &accounts, now);
        let names: Vec<&str> = found.iter().map(|source| source.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "logs/daemon/daemon.2026-11-15.log",
                "logs/daemon/daemon.2026-11-14.log",
                "logs/daemon/daemon.2026-11-13.log",
                "logs/app/gui.log",
                "accounts/claude3/linux/console.log",
            ]
        );
        assert!(found.iter().all(|source| source.process.is_none()));
        // Nothing is recent a month later.
        let later = now + Duration::from_secs(30 * 24 * 60 * 60);
        assert!(sources(&paths, &home, &accounts, later).is_empty());
    }

    #[test]
    fn linux_logs_come_from_where_the_disk_is() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, root.path().join("data"));
        let account = |command: &str, linux| Account {
            id: InstanceId::generate(),
            command: command.to_owned(),
            linux,
        };
        let there = root.path().join("disk/account");
        let moved = account("claude1", Some(there.clone()));
        let away = account("claude2", None);
        for file in ["console.log", "console.log.1", "helper.log", "helper.log.1"] {
            write(&there.join(file), "now");
            // What the disk left where it was.
            for account in [&moved, &away] {
                let before = paths.instance_dir(account.id).join("vm");
                write(&before.join(file), "before");
            }
        }

        let found = sources(&paths, root.path(), &[moved, away], SystemTime::now());

        let names: Vec<&str> = found.iter().map(|source| source.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "accounts/claude1/linux/console.log",
                "accounts/claude1/linux/console.1.log",
                "accounts/claude1/linux/helper.log",
                "accounts/claude1/linux/helper.1.log",
            ]
        );
        assert!(found.iter().all(|source| source.path.starts_with(&there)));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, root.path().join("data"));
        fs::create_dir_all(paths.log_dir()).unwrap();
        write(&root.path().join("id_ed25519"), "PRIVATE");
        std::os::unix::fs::symlink(
            root.path().join("id_ed25519"),
            paths.log_dir().join("daemon.2026-11-16.log"),
        )
        .unwrap();
        assert!(sources(&paths, root.path(), &[], SystemTime::now()).is_empty());
    }

    #[test]
    fn names_are_one_safe_segment() {
        assert_eq!(
            safe_name("Claude Manager-2026.ips"),
            "Claude_Manager-2026.ips"
        );
        assert_eq!(safe_name("../../etc"), "_.._etc");
        assert_eq!(safe_name("..."), "file");
        assert_eq!(safe_name(&"a".repeat(300)).len(), MAX_NAME_CHARS);
    }
}
