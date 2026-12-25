//! This computer's own `ssh` program: asked what it makes of the settings after they were
//! written, and to sign in for `ssh.test`. Always the system's, never one found on `PATH`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

use crate::runtime::real::mapping;

/// Printing its settings connects nowhere.
const SETTINGS_LIMIT: Duration = Duration::from_secs(5);
/// What `ssh` itself allows for a connection, in seconds.
const CONNECT_TIMEOUT: u32 = 10;
/// A sign-in that hangs after connecting is cut off here.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(25);
/// More than `ssh -G` prints; anything beyond is dropped.
const MAX_OUTPUT: usize = 256 * 1024;

/// The `ssh` to run: `replacement` when given, else the one that comes with the system.
/// `None` when there is no such file.
pub(super) fn locate(replacement: Option<&Path>) -> Option<PathBuf> {
    let program = match replacement {
        Some(program) => program.to_owned(),
        None => system_program()?,
    };
    program.is_file().then_some(program)
}

#[cfg(not(windows))]
fn system_program() -> Option<PathBuf> {
    Some(PathBuf::from("/usr/bin/ssh"))
}

/// `%SystemRoot%\System32\OpenSSH\ssh.exe`, with the folder asked of Windows rather than read
/// from the environment.
#[cfg(windows)]
fn system_program() -> Option<PathBuf> {
    let interpreter = cm_platform::command_prompt().ok()?;
    Some(interpreter.parent()?.join("OpenSSH").join("ssh.exe"))
}

/// What a finished program printed, at most [`MAX_OUTPUT`] bytes of each.
struct Finished {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Why `ssh` does not read the settings as written.
#[derive(Debug)]
pub(super) enum SettingsProblem {
    Start(io::Error),
    TimedOut,
    /// `ssh` refused the settings; its last line says why.
    Refused(String),
    /// `ssh` reads other settings for the name than the ones just written.
    NotOurs,
}

impl SettingsProblem {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Start(error) => format!("ssh could not be started: {error}"),
            Self::TimedOut => "ssh did not answer in time".to_owned(),
            Self::Refused(line) => format!("ssh refused the settings: {line}"),
            Self::NotOurs => "ssh does not read Claude Manager's settings for the name".to_owned(),
        }
    }
}

/// What must be true of the settings `ssh` reads for an account's name.
pub(super) struct Expected<'a> {
    pub(super) name: &'a str,
    /// What its host key goes by, whatever the name.
    pub(super) alias: &'a str,
    pub(super) user: &'a str,
    pub(super) instance: InstanceId,
}

/// Asks `client` what it would use for the name (`ssh -G`, which connects nowhere) and checks
/// that it is the account's section.
pub(super) async fn check_settings(
    client: &Path,
    expected: &Expected<'_>,
) -> Result<(), SettingsProblem> {
    let finished = run(client, &["-G", "--", expected.name], SETTINGS_LIMIT)
        .await
        .map_err(SettingsProblem::Start)?
        .ok_or(SettingsProblem::TimedOut)?;
    if !finished.status.success() {
        return Err(SettingsProblem::Refused(failure(&finished)));
    }
    if names_account(&String::from_utf8_lossy(&finished.stdout), expected) {
        Ok(())
    } else {
        Err(SettingsProblem::NotOurs)
    }
}

/// Whether the settings `ssh -G` printed are those of the account's section: its name for
/// the host key, its Linux user, and a connection through `cm ssh-proxy <account>`.
fn names_account(settings: &str, expected: &Expected<'_>) -> bool {
    let value = |key: &str| {
        settings
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
    };
    let carried_by = format!(" ssh-proxy {}", expected.instance);
    value("hostkeyalias") == Some(expected.alias)
        && value("user") == Some(expected.user)
        && value("proxycommand").is_some_and(|command| command.ends_with(&carried_by))
}

/// What `ssh.test` found.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct SignIn {
    pub(super) is_reachable: bool,
    /// Why not: one line, at most 600 characters.
    pub(super) detail: Option<String>,
}

/// Signs in to `name` with `client` and runs `true`. Never asks anything, uses no shared
/// connection, and gives up after a while.
pub(super) async fn sign_in(client: &Path, name: &str) -> SignIn {
    let connect_timeout = format!("ConnectTimeout={CONNECT_TIMEOUT}");
    let arguments = [
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        &connect_timeout,
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
        "--",
        name,
        "true",
    ];
    let failed = |detail: String| SignIn {
        is_reachable: false,
        detail: Some(mapping::detail(&detail)),
    };
    match run(client, &arguments, SIGN_IN_LIMIT).await {
        Ok(Some(finished)) if finished.status.success() => SignIn {
            is_reachable: true,
            detail: None,
        },
        Ok(Some(finished)) => failed(failure(&finished)),
        Ok(None) => failed(format!(
            "ssh did not finish within {} seconds",
            SIGN_IN_LIMIT.as_secs()
        )),
        Err(error) => failed(format!("ssh could not be started: {error}")),
    }
}

/// What a failed `ssh` said last, or how it ended when it said nothing.
fn failure(finished: &Finished) -> String {
    let line = last_line(&finished.stderr);
    if line.is_empty() {
        format!("ssh ended with {}", finished.status)
    } else {
        line
    }
}

/// The last line with anything on it, as one line of plain text.
fn last_line(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let line = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    mapping::detail(line)
}

/// Runs `program` without input until it ends; `None` when `limit` passed first, in which
/// case it is stopped along with what it started.
async fn run(program: &Path, arguments: &[&str], limit: Duration) -> io::Result<Option<Finished>> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // A group of its own, so the program `ssh` connects through can be stopped with it.
    #[cfg(unix)]
    command.process_group(0);
    // Windows' ssh ends at once, saying nothing, without this variable, and the daemon's own
    // environment does not carry it.
    #[cfg(windows)]
    command.env("ProgramData", cm_platform::program_data_dir()?);
    let mut child = cm_platform::spawn_child(&mut command)?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let finished = tokio::time::timeout(limit, async {
        let (stdout, stderr, status) = tokio::join!(collect(stdout), collect(stderr), child.wait());
        status.map(|status| Finished {
            status,
            stdout,
            stderr,
        })
    })
    .await;
    match finished {
        Ok(finished) => finished.map(Some),
        Err(_) => {
            stop(&mut child).await;
            Ok(None)
        }
    }
}

/// Reads to the end so the program never waits on a full pipe, keeping the first
/// [`MAX_OUTPUT`] bytes.
async fn collect(stream: Option<impl AsyncRead + Unpin>) -> Vec<u8> {
    let mut kept = Vec::new();
    let Some(mut stream) = stream else {
        return kept;
    };
    let mut chunk = [0u8; 8 * 1024];
    while let Ok(count) = stream.read(&mut chunk).await {
        if count == 0 {
            break;
        }
        let room = MAX_OUTPUT - kept.len();
        kept.extend_from_slice(&chunk[..count.min(room)]);
    }
    kept
}

async fn stop(child: &mut Child) {
    #[cfg(unix)]
    if let Some(group) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
        use nix::sys::signal::{Signal, killpg};
        let _ = killpg(nix::unistd::Pid::from_raw(group), Signal::SIGKILL);
    }
    let _ = child.start_kill();
    let _ = child.wait().await;
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const INSTANCE: &str = "01920000-0000-7000-8000-000000000001";

    fn expected() -> Expected<'static> {
        Expected {
            name: "claude1",
            alias: "claude1",
            user: "george",
            instance: INSTANCE.parse().unwrap(),
        }
    }

    fn script(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("ssh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn the_settings_must_be_the_accounts_own_section() {
        let ours = format!(
            "host claude1\nuser george\nhostname claude1.claude-manager.invalid\n\
             hostkeyalias claude1\nproxycommand \"/Applications/My App/cm\" ssh-proxy {INSTANCE}\n"
        );
        assert!(names_account(&ours, &expected()));
        for changed in [
            ours.replace("user george", "user root"),
            ours.replace("hostkeyalias claude1", "hostkeyalias claude2"),
            ours.replace(INSTANCE, "01920000-0000-7000-8000-000000000002"),
            ours.replace("ssh-proxy", "ssh-proxy --verbose"),
            ours.replace("proxycommand", "localcommand"),
            // What ssh prints for a name nothing configures.
            "host claude1\nuser zoe\nhostname claude1\n".to_owned(),
        ] {
            assert!(!names_account(&changed, &expected()), "{changed}");
        }
    }

    #[test]
    fn locates_only_a_program_that_is_there() {
        let dir = tempfile::TempDir::new().unwrap();
        assert_eq!(locate(Some(&dir.path().join("ssh"))), None);
        assert_eq!(locate(Some(dir.path())), None, "a folder is not a program");
        let program = script(dir.path(), "exit 0");
        assert_eq!(locate(Some(&program)), Some(program));
    }

    #[tokio::test]
    async fn asks_for_the_settings_and_says_why_they_are_not_usable() {
        let dir = tempfile::TempDir::new().unwrap();
        let record = dir.path().join("arguments");
        let good = format!(
            "printf '%s\\n' \"$*\" > '{}'\n\
             printf 'user george\\nhostkeyalias claude1\\nproxycommand \"/opt/cm\" ssh-proxy {INSTANCE}\\n'",
            record.display()
        );
        let program = script(dir.path(), &good);
        check_settings(&program, &expected()).await.unwrap();
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "-G -- claude1\n");
        let by_codex = Expected {
            name: "codex1",
            ..expected()
        };
        check_settings(&program, &by_codex).await.unwrap();
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "-G -- codex1\n");

        let program = script(dir.path(), "echo 'user someone'");
        assert!(matches!(
            check_settings(&program, &expected()).await,
            Err(SettingsProblem::NotOurs)
        ));
        let program = script(
            dir.path(),
            "echo 'first line' >&2; echo '/x/config: terminating, 1 bad configuration options' >&2; exit 255",
        );
        let Err(SettingsProblem::Refused(line)) = check_settings(&program, &expected()).await
        else {
            panic!("bad settings were accepted");
        };
        assert_eq!(line, "/x/config: terminating, 1 bad configuration options");
        let program = script(dir.path(), "exit 3");
        let Err(SettingsProblem::Refused(line)) = check_settings(&program, &expected()).await
        else {
            panic!("a silent failure was accepted");
        };
        assert_eq!(line, "ssh ended with exit status: 3");
        assert!(matches!(
            check_settings(&dir.path().join("missing"), &expected()).await,
            Err(SettingsProblem::Start(_))
        ));
    }

    #[tokio::test]
    async fn a_sign_in_never_asks_and_reports_the_last_line() {
        let dir = tempfile::TempDir::new().unwrap();
        let record = dir.path().join("arguments");
        let program = script(
            dir.path(),
            &format!("printf '%s\\n' \"$*\" > '{}'", record.display()),
        );
        assert_eq!(
            sign_in(&program, "claude1").await,
            SignIn {
                is_reachable: true,
                detail: None
            }
        );
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            "-T -o BatchMode=yes -o ConnectTimeout=10 -o ControlMaster=no -o ControlPath=none \
             -- claude1 true\n"
        );

        let program = script(
            dir.path(),
            "echo 'claude1 is not running' >&2; printf 'Connection closed by UNKNOWN port 65535\\r\\n\\n' >&2; exit 255",
        );
        let failed = sign_in(&program, "claude1").await;
        assert!(!failed.is_reachable);
        assert_eq!(
            failed.detail.as_deref(),
            Some("Connection closed by UNKNOWN port 65535")
        );
        let silent = sign_in(&script(dir.path(), "exit 3"), "claude1").await;
        assert!(silent.detail.unwrap().contains("exit status: 3"));
    }

    /// Time is paused, so the limit passes at once, but only when nothing else is going on:
    /// until the blocking task has seen both processes, the clock stands still.
    #[tokio::test(start_paused = true)]
    async fn a_program_that_hangs_is_stopped_with_what_it_started() {
        let dir = tempfile::TempDir::new().unwrap();
        let pids = dir.path().join("pids");
        let program = script(
            dir.path(),
            &format!("sleep 600 &\necho \"$$ $!\" > '{}'\nwait", pids.display()),
        );
        let record = pids.clone();
        let started = tokio::task::spawn_blocking(move || {
            loop {
                let recorded = std::fs::read_to_string(&record).unwrap_or_default();
                let found: Vec<i32> = recorded
                    .split_whitespace()
                    .filter_map(|pid| pid.parse().ok())
                    .collect();
                if found.len() == 2 {
                    return found;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let (finished, started) =
            tokio::join!(run(&program, &[], Duration::from_secs(600)), started);
        assert!(finished.unwrap().is_none(), "the program did not hang");

        let gone = tokio::task::spawn_blocking(move || {
            let is_running =
                |pid: &i32| nix::sys::signal::kill(nix::unistd::Pid::from_raw(*pid), None).is_ok();
            let found = started.unwrap();
            // The system collects the orphan a moment after it was killed.
            for _ in 0..1000 {
                if !found.iter().any(is_running) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        });
        assert!(gone.await.unwrap(), "what the program started still runs");
    }
}
