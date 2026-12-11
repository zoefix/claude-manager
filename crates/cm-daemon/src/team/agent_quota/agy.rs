//! Antigravity CLI's own usage report (Agent Speed QUOTAS 9.4 *CLI usage report*):
//! `agy -p /usage --output-format json` asks Google with agy's own sign-in, which is never read
//! here. It only runs on agy 1.1.11 and later: older print modes sent the unknown slash command
//! to the model as a prompt, spending the user's quota. It runs in a new private folder whose
//! `open` and `xdg-open` fail; as that cannot stop every way to open a browser, a signed-out agy
//! is never asked: only one a run showed signed in (`Team::may_ask_agy`).

mod report;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use cm_proto::TeamQuotaSource;
use jiff::Timestamp;
use tempfile::TempDir;

pub(in crate::team) use self::report::{group_name, parse_report};
use super::window::{Failure, Snapshot};
use crate::team::agents::{Computer, Run};

const MINIMUM: Version = Version(1, 1, 11);
const REPORT_ARGS: &[&str] = &[
    "-p",
    "/usage",
    "--output-format",
    "json",
    "--print-timeout",
    "90s",
];
/// Binaries whose version is kept; more start the list over.
const MAX_KNOWN: usize = 16;
#[cfg(not(windows))]
const STUBS: [&str; 2] = ["open", "xdg-open"];
#[cfg(windows)]
const STUBS: [&str; 2] = ["open.cmd", "xdg-open.cmd"];
#[cfg(not(windows))]
const STUB_TEXT: &str = "#!/bin/sh\nexit 1\n";
#[cfg(windows)]
const STUB_TEXT: &str = "@exit /b 1\r\n";

/// How long each run may take and how much it may print.
#[derive(Debug, Clone, Copy)]
struct Limits {
    version: Duration,
    version_output: usize,
    report: Duration,
    report_output: usize,
}

const LIMITS: Limits = Limits {
    version: Duration::from_secs(10),
    version_output: 4 << 10,
    report: Duration::from_secs(100),
    report_output: 1 << 20,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u64, u64, u64);

/// The version each agy binary said, kept while the binary stays the same file.
#[derive(Debug, Default)]
pub(in crate::team) struct AgyVersions {
    known: HashMap<PathBuf, (Identity, Version)>,
}

/// What tells a binary apart: where it resolves to, its size, modification time and file
/// number.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    size: u64,
    modified: Option<SystemTime>,
    file: Option<(u64, u64)>,
}

impl AgyVersions {
    fn get(&self, resolved: &Path, identity: &Identity) -> Option<Version> {
        self.known
            .get(resolved)
            .filter(|(kept, _)| kept == identity)
            .map(|(_, version)| *version)
    }

    fn keep(&mut self, resolved: PathBuf, identity: Identity, version: Version) {
        if self.known.len() >= MAX_KNOWN && !self.known.contains_key(&resolved) {
            self.known.clear();
        }
        self.known.insert(resolved, (identity, version));
    }
}

/// One usage report from the agy at `program`. The caller enforces the cadence (at most every
/// 5 minutes, 15 after a failure).
pub(in crate::team) async fn read(
    computer: &Computer,
    program: &Path,
    env: Vec<(String, String)>,
    versions: &Mutex<AgyVersions>,
) -> Result<Snapshot, Failure> {
    read_within(computer, program, env, versions, LIMITS).await
}

async fn read_within(
    computer: &Computer,
    program: &Path,
    env: Vec<(String, String)>,
    versions: &Mutex<AgyVersions>,
    limits: Limits,
) -> Result<Snapshot, Failure> {
    let binary = program.to_owned();
    let (resolved, identity, folder) = tokio::task::spawn_blocking(move || prepare(&binary))
        .await
        .map_err(|_| Failure::Failed)??;
    let env = environment(env, folder.path())
        .ok_or_else(|| not_read("its folder's path is not text", Failure::Failed))?;
    let kept = versions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&resolved, &identity);
    let version = match kept {
        Some(version) => version,
        None => {
            let printed = computer
                .run(Run {
                    program,
                    args: &["--version"],
                    env: env.clone(),
                    cwd: folder.path(),
                    limit: limits.version,
                    max_stdout: limits.version_output,
                })
                .await;
            // An answer that is no version, or none in time, is asked again next time.
            let printed = printed.map_err(|failure| {
                tracing::info!(step = "version", ?failure, "agy's usage was not read");
                Failure::Failed
            })?;
            let version = parse_version(&printed.stdout)
                .ok_or_else(|| not_read("it printed no plain version", Failure::Failed))?;
            versions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keep(resolved, identity, version);
            version
        }
    };
    if version < MINIMUM {
        return Err(not_read(
            "it is older than 1.1.11, which has no usage report",
            Failure::Failed,
        ));
    }
    let printed = computer
        .run(Run {
            program,
            args: REPORT_ARGS,
            env,
            cwd: folder.path(),
            limit: limits.report,
            max_stdout: limits.report_output,
        })
        .await
        .map_err(|failure| {
            tracing::info!(step = "report", ?failure, "agy's usage was not read");
            Failure::Failed
        })?;
    let observed_at = Timestamp::now();
    let _ = tokio::task::spawn_blocking(move || drop(folder)).await;
    let windows = parse_report(&printed.stdout).ok_or_else(|| {
        not_read(
            "its report has no usage windows: signed out, or a format not known here",
            Failure::Failed,
        )
    })?;
    Ok(Snapshot::new(
        TeamQuotaSource::AgentCommand,
        observed_at,
        windows,
    ))
}

/// The binary's identity and the run's private folder. Blocking.
fn prepare(program: &Path) -> Result<(PathBuf, Identity, TempDir), Failure> {
    let (resolved, identity) = identity(program)
        .ok_or_else(|| not_read("its program is gone or is not a file", Failure::Missing))?;
    let folder = private_folder().map_err(|error| {
        tracing::warn!(%error, "agy's usage report has no folder to run in");
        Failure::Failed
    })?;
    Ok((resolved, identity, folder))
}

/// Says in the log why agy's usage was not read, as no reading shows on its card then.
fn not_read(reason: &str, failure: Failure) -> Failure {
    tracing::info!(reason, "agy's usage was not read");
    failure
}

/// Where `program` resolves to and what it is there, when it is a regular executable file.
fn identity(program: &Path) -> Option<(PathBuf, Identity)> {
    if !program.is_absolute() {
        return None;
    }
    let resolved = fs::canonicalize(program).ok()?;
    let file = File::open(&resolved).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 == 0 {
        return None;
    }
    let identity = Identity {
        size: metadata.len(),
        modified: metadata.modified().ok(),
        file: cm_platform::file_identity(&file).ok(),
    };
    Some((resolved, identity))
}

/// A new folder in the temporary folder that only the user can open, holding the `open` and
/// `xdg-open` that fail.
fn private_folder() -> io::Result<TempDir> {
    let folder = tempfile::Builder::new().prefix("cm-agy-").tempdir()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o700))?;
    }
    for name in STUBS {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
        options
            .open(folder.path().join(name))?
            .write_all(STUB_TEXT.as_bytes())?;
    }
    Ok(folder)
}

/// The agent's environment with agy's updater off, the failing `open` and `xdg-open` first on
/// `PATH` and `BROWSER` naming `open`; `None` when the folder's path is not text.
fn environment(mut env: Vec<(String, String)>, folder: &Path) -> Option<Vec<(String, String)>> {
    let is = |name: &str, wanted: &str| {
        if cfg!(windows) {
            name.eq_ignore_ascii_case(wanted)
        } else {
            name == wanted
        }
    };
    let (path_name, path) = env.iter().find(|(name, _)| is(name, "PATH")).map_or_else(
        || ("PATH".to_owned(), String::new()),
        |(name, value)| (name.clone(), value.clone()),
    );
    env.retain(|(name, _)| {
        !is(name, "PATH") && !is(name, "BROWSER") && !is(name, "AGY_CLI_DISABLE_AUTO_UPDATE")
    });
    let folder_text = folder.to_str()?;
    let (separator, fallback) = if cfg!(windows) {
        (";", "")
    } else {
        (":", "/usr/bin:/bin")
    };
    let rest = if path.is_empty() { fallback } else { &path };
    let path = if rest.is_empty() {
        folder_text.to_owned()
    } else {
        format!("{folder_text}{separator}{rest}")
    };
    env.push((path_name, path));
    env.push((
        "BROWSER".to_owned(),
        folder.join(STUBS[0]).to_str()?.to_owned(),
    ));
    // agy reads only `true`, not `1`.
    env.push(("AGY_CLI_DISABLE_AUTO_UPDATE".to_owned(), "true".to_owned()));
    Some(env)
}

/// `<major>.<minor>.<patch>` in digits, once trimmed.
fn parse_version(stdout: &[u8]) -> Option<Version> {
    let text = std::str::from_utf8(stdout).ok()?.trim();
    let mut parts = text.split('.').map(|part| {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    });
    let version = Version(parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
#[path = "agy_tests.rs"]
mod tests;
