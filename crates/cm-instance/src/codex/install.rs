//! Getting OpenAI's package into Linux: what the script (`install.sh`) is told, one run of it,
//! and what it says of how far it is.
//!
//! A run that is cut off loses nothing: the next one goes on where it stopped. It has a scope of
//! its own, as the desktop apps' installs do (`desktop::scope`), so that all of it can be ended
//! before the next one writes to the same files; and there it lets everything else in Linux go
//! first.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, GuestClient, GuestError, LineCallback, Output, OutputStream, RunOpts};
use parking_lot::Mutex;
use tokio::time::Instant;

use super::release::{DOWNLOADS, PACKAGES, UNPACKED_BYTES, VERSION};
use crate::error::{InstanceError, Result, excerpt};

const UNIT: &str = "cm-codex-install";
const STOP_TIMEOUT: Duration = Duration::from_secs(60);
/// What `install.sh` ends with when the disk has no room, without a package for the machine, and
/// when something is mounted where it goes.
const EXIT_NO_ROOM: u32 = 20;
const EXIT_NO_PACKAGE: u32 = 21;
const EXIT_MOUNTED: u32 = 22;
const TAIL_LINES: usize = 3;

/// One of a release's packages.
#[derive(Debug, Clone, Copy)]
pub(super) struct Package<'a> {
    /// As `uname -m` says it.
    pub machine: &'a str,
    /// `tar.zst` or `tar.gz`.
    pub kind: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
}

/// What the script is told; only tests tell it anything but [`Source::official`].
#[derive(Debug, Clone)]
pub(super) struct Source<'a> {
    /// Before every path; nothing in a real Linux.
    pub root: &'a str,
    pub version: &'a str,
    /// The releases that stay in use when they are, with this one beside them.
    pub earlier: Vec<&'a str>,
    /// The address the packages' names go after.
    pub downloads: &'a str,
    /// All that curl may speak, as its `--proto` takes it.
    pub protocols: &'a str,
    pub unpacked_bytes: u64,
    pub packages: &'a [Package<'a>],
}

impl Source<'static> {
    pub(super) fn official() -> Self {
        Self {
            root: "",
            version: VERSION,
            earlier: super::earlier().collect(),
            downloads: DOWNLOADS,
            protocols: "=https",
            unpacked_bytes: UNPACKED_BYTES,
            packages: &PACKAGES,
        }
    }
}

pub(super) fn install_script(source: &Source<'_>) -> String {
    let unpacked = source.unpacked_bytes.to_string();
    let packages: Vec<String> = source
        .packages
        .iter()
        .map(|it| format!("{} {} {} {}", it.machine, it.kind, it.bytes, it.sha256))
        .collect();
    let packages = packages.join("\n");
    let earlier = source.earlier.join(" ");
    super::script(
        "install",
        &[
            ("root", source.root),
            ("version", source.version),
            ("earlier", earlier.as_str()),
            ("downloads", source.downloads),
            ("protocols", source.protocols),
            ("unpacked", unpacked.as_str()),
            ("packages", packages.as_str()),
        ],
        concat!(include_str!("common.sh"), include_str!("install.sh")),
    )
}

/// `script` for `sh -c` as root, started in the scope; as it is where systemd cannot run it.
fn in_scope(script: &str) -> String {
    let script = cm_guest::quote(script);
    format!(
        "if command -v systemd-run >/dev/null 2>&1 && [ -d /run/systemd/system ]; then\n    exec systemd-run --scope --quiet --collect --unit={UNIT} -p CPUWeight=20 -p IOWeight=20 -- sh -c {script}\nfi\nexec sh -c {script}\n"
    )
}

/// Kills whatever runs in the scope, waits for it to be gone and for systemd to forget the unit,
/// whose name the next run needs.
const STOP: &str = r#"command -v systemctl >/dev/null 2>&1 || { echo stopped; exit 0; }
waited=0
wait_more() {
    if [ "$waited" -ge 30 ]; then
        echo running
        exit 0
    fi
    sleep 1
    waited=$((waited + 1))
}
while :; do
    case "$(systemctl is-active "$unit" 2>/dev/null)" in
    active | activating | deactivating | reloading | refreshing) ;;
    *) break ;;
    esac
    systemctl kill --signal=KILL "$unit" 2>/dev/null
    wait_more
done
systemctl reset-failed "$unit" 2>/dev/null
while [ "$(systemctl show --property=LoadState --value "$unit" 2>/dev/null)" = loaded ]; do
    wait_more
done
echo stopped
"#;

fn stop_script() -> String {
    let unit = format!("{UNIT}.scope");
    super::script("stop", &[("unit", unit.as_str())], STOP)
}

/// How one run of the script ended.
#[derive(Debug)]
pub(super) enum Ended {
    Installed,
    /// Worth another attempt; whether this one brought anything in.
    Stopped {
        why: String,
        has_received: bool,
    },
    /// No point in another one until something changes.
    Refused(String),
    /// Linux went away or could not be asked.
    Lost(InstanceError),
}

/// Runs the script once, until `deadline`; `progress` hears every new percentage of the
/// download. After one that was cut off, [`stop`] has to come before the next.
pub(super) async fn attempt(
    client: &GuestClient,
    deadline: Instant,
    progress: impl FnMut(u8) + Send + 'static,
) -> Ended {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let options = RunOpts {
        sudo: true,
        timeout: deadline.saturating_duration_since(Instant::now()),
        max_output: 16 * 1024,
        on_line: Some(follow(Arc::clone(&heard), progress)),
    };
    let script = in_scope(&install_script(&Source::official()));
    // Dropped before the script ends, it only kills its `sudo`.
    let output = client
        .run_with_input_ended_on_drop(&script, Bytes::new(), options)
        .await;
    let heard = heard.lock();
    finished(output, &heard)
}

/// Ends what an attempt that was cut off left running in Linux.
pub(super) async fn stop(client: &GuestClient) -> Result<()> {
    let options = RunOpts {
        sudo: true,
        timeout: STOP_TIMEOUT,
        max_output: 4 * 1024,
        ..RunOpts::default()
    };
    let output = client.run(&stop_script(), options).await?;
    let answer = output.stdout_text();
    let detail = match (output.status.is_success(), answer.trim()) {
        (true, "stopped") => return Ok(()),
        (true, "running") => "it is still running".to_owned(),
        _ => format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
    };
    Err(InstanceError::GuestCommand {
        action: "stopping an earlier installation of Codex",
        detail,
    })
}

/// What the script said so far.
#[derive(Debug, Default)]
struct Heard {
    /// How much of the download was there when it began, and at most since.
    first: Option<u64>,
    most: u64,
    percent: Option<u8>,
    /// The last few lines on stderr.
    tail: VecDeque<String>,
}

impl Heard {
    /// The percentage to tell of, when `line` brings a new one.
    fn hear(&mut self, stream: OutputStream, line: &str) -> Option<u8> {
        if stream == OutputStream::Stderr {
            if !line.trim().is_empty() {
                if self.tail.len() == TAIL_LINES {
                    self.tail.pop_front();
                }
                self.tail.push_back(line.to_owned());
            }
            return None;
        }
        let (received, all) = parse(line)?;
        self.first.get_or_insert(received);
        self.most = self.most.max(received);
        let percent = percent(received, all);
        let is_news = self.percent.replace(percent) != Some(percent);
        is_news.then_some(percent)
    }

    /// Its last `lines` on stderr, or how it ended when there are none.
    fn why(&self, lines: usize, status: &ExitStatus) -> String {
        let earlier = self.tail.len().saturating_sub(lines);
        let said: Vec<&str> = self.tail.iter().skip(earlier).map(String::as_str).collect();
        if said.is_empty() {
            return format!("the installer ended with {status:?}");
        }
        excerpt(&said.join(" / "))
    }

    fn stopped(&self, why: String) -> Ended {
        Ended::Stopped {
            why,
            has_received: self.first.is_some_and(|first| self.most > first),
        }
    }
}

/// `bytes <received> <all>`, which the script says every second.
fn parse(line: &str) -> Option<(u64, u64)> {
    let (received, all) = line.strip_prefix("bytes ")?.split_once(' ')?;
    Some((received.parse().ok()?, all.parse().ok()?))
}

fn percent(received: u64, all: u64) -> u8 {
    let percent = received.saturating_mul(100) / all.max(1);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

fn follow(heard: Arc<Mutex<Heard>>, mut tell: impl FnMut(u8) + Send + 'static) -> LineCallback {
    Box::new(move |stream, line| {
        let news = heard.lock().hear(stream, line);
        if let Some(percent) = news {
            tell(percent);
        }
    })
}

fn finished(output: Result<Output, GuestError>, heard: &Heard) -> Ended {
    let status = match output {
        Ok(output) => output.status,
        Err(GuestError::Timeout { .. }) => {
            return heard.stopped("it was not done in time".to_owned());
        }
        Err(error) => return Ended::Lost(error.into()),
    };
    match status {
        ExitStatus::Code(0) => Ended::Installed,
        // What matters is its last line.
        ExitStatus::Code(EXIT_NO_ROOM | EXIT_NO_PACKAGE | EXIT_MOUNTED) => {
            Ended::Refused(heard.why(1, &status))
        }
        // The connection went, and with it whatever the script had to say.
        ExitStatus::Lost => Ended::Lost(GuestError::Closed.into()),
        ExitStatus::Code(_) | ExitStatus::Signal { .. } => {
            heard.stopped(heard.why(TAIL_LINES, &status))
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    /// `systemctl` says `active` and `loaded` as many times as the files of these names say;
    /// `systemd-run` runs what follows `--`. All of them record their arguments.
    const MOCK: &str = r#"#!/bin/sh
command=${0##*/}
folder=${0%/bin/*}
printf '%s' "$command" >> "$folder/log"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$folder/log"; done
printf '\n' >> "$folder/log"
says() {
    left=$(cat "$folder/$1")
    [ "$left" -gt 0 ] || { echo "$2"; return; }
    echo $((left - 1)) > "$folder/$1"
    echo "$1"
}
case "$command $1" in
"systemctl is-active") says active inactive ;;
"systemctl show") says loaded not-found ;;
"systemd-run "*)
    while [ "$1" != -- ]; do shift; done
    shift
    exec "$@"
    ;;
esac
"#;

    /// What `script` prints and the calls it makes, with the scope active, and then still
    /// loaded, for so many questions.
    fn run(script: &str, active: u32, loaded: u32) -> (String, String) {
        let folder = tempfile::tempdir().unwrap();
        let bin = folder.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for name in ["systemctl", "systemd-run", "sleep"] {
            let path = bin.join(name);
            std::fs::write(&path, MOCK).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(folder.path().join("active"), active.to_string()).unwrap();
        std::fs::write(folder.path().join("loaded"), loaded.to_string()).unwrap();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", script])
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "{output:?}");
        let log = std::fs::read_to_string(folder.path().join("log")).unwrap_or_default();
        (String::from_utf8(output.stdout).unwrap(), log)
    }

    #[test]
    fn the_scripts_are_valid_shell() {
        let install = install_script(&Source::official());
        assert!(install.starts_with("# cm-codex: install\nroot=''\nversion='"));
        // The shell takes the script that fetches a piece for a mere word.
        let (_, piece) = install.split_once("\nfetch_piece='\n").unwrap();
        let (piece, _) = piece.split_once("\n'\n").unwrap();
        assert!(!piece.contains('\''), "the word would end there");
        for script in [install.as_str(), piece, &in_scope(&install), &stop_script()] {
            let mut command = Command::new("/bin/sh");
            command.args(["-n", "-c", script]);
            let output = cm_platform::std_child_output(&mut command).unwrap();
            assert!(output.status.success(), "{output:?} {script}");
        }
    }

    #[test]
    fn downloads_are_https_only() {
        let script = install_script(&Source::official());
        assert!(DOWNLOADS.starts_with("https://"));
        assert!(script.contains("\nprotocols='=https'\n"));
        let calls: Vec<&str> = script
            .lines()
            .map(str::trim_start)
            .filter(|line| line.starts_with("curl "))
            .collect();
        assert!(!calls.is_empty());
        for call in calls {
            let is_held = call.contains(r#" --proto "$protocols" --proto-redir "$protocols" "#);
            assert!(is_held, "{call}");
        }
    }

    #[test]
    fn it_runs_in_a_scope_of_its_own_behind_everything_else() {
        let script = "echo \"it's $0\"; printf '%s\\n' '# cm-codex: install'";
        // The scope only applies with systemd running, which this computer may not have.
        let scoped = in_scope(script).replace("[ -d /run/systemd/system ]", "true");
        let (said, log) = run(&scoped, 0, 0);
        assert_eq!(said, "it's sh\n# cm-codex: install\n");
        let options = "<--scope> <--quiet> <--collect> <--unit=cm-codex-install>";
        let weights = "<-p> <CPUWeight=20> <-p> <IOWeight=20>";
        let expected = format!("systemd-run {options} {weights} <--> <sh> <-c>");
        assert!(log.starts_with(&expected), "{log}");

        let plain = in_scope(script).replace("[ -d /run/systemd/system ]", "false");
        assert_eq!(run(&plain, 0, 0), (said, String::new()));
    }

    #[test]
    fn stopping_kills_the_whole_scope_until_it_is_gone() {
        let kill = "systemctl <kill> <--signal=KILL> <cm-codex-install.scope>\n";
        let (said, log) = run(&stop_script(), 2, 2);
        assert_eq!(said, "stopped\n");
        assert_eq!(log.matches(kill).count(), 2, "{log}");
        assert!(log.contains("systemctl <reset-failed> <cm-codex-install.scope>\n"));
        assert_eq!(log.matches("<show>").count(), 3, "{log}");

        let (said, log) = run(&stop_script(), 0, 0);
        assert_eq!(said, "stopped\n");
        assert!(!log.contains("<kill>"), "nothing to stop: {log}");

        for (active, loaded) in [(1000, 0), (0, 1000)] {
            let (said, _) = run(&stop_script(), active, loaded);
            assert_eq!(said, "running\n", "gives up after the wait");
        }
    }

    fn heard(stdout: &[&str], stderr: &[&str]) -> (Heard, Vec<u8>) {
        let mut heard = Heard::default();
        let told = stdout
            .iter()
            .filter_map(|line| heard.hear(OutputStream::Stdout, line))
            .collect();
        for line in stderr {
            assert!(heard.hear(OutputStream::Stderr, line).is_none());
        }
        (heard, told)
    }

    #[test]
    fn progress_is_told_when_it_changes() {
        let lines = [
            "bytes 0 200",
            "bytes 1 200",
            "bytes 90 200",
            "bytes 91 200",
            "bytes 250 200",
            "unpacking",
            "installed 1.2.3",
        ];
        assert_eq!(heard(&lines, &[]).1, [0, 45, 100]);
        let others = ["bytes", "bytes 1", "bytes 1 2 3", "bytes x 2"];
        assert!(heard(&others, &["bytes 1 2"]).1.is_empty());
        assert_eq!(percent(0, 0), 0);
    }

    fn exited(status: ExitStatus, heard: &Heard) -> Ended {
        let output = Output {
            status,
            stdout: Vec::new(),
            stderr: Vec::new(),
            truncated: false,
        };
        finished(Ok(output), heard)
    }

    #[test]
    fn only_what_another_attempt_may_mend_is_worth_one() {
        let said = ["tar: write error", "", "not enough disk space"];
        let (busy, _) = heard(&["bytes 5 9", "bytes 7 9"], &said);
        for code in [EXIT_NO_ROOM, EXIT_NO_PACKAGE, EXIT_MOUNTED] {
            let ended = exited(ExitStatus::Code(code), &busy);
            assert!(matches!(ended, Ended::Refused(why) if why == said[2]));
        }
        let ended = exited(ExitStatus::Code(1), &busy);
        let all = "tar: write error / not enough disk space";
        assert!(matches!(ended, Ended::Stopped { why, has_received: true } if why == all));
        let ended = exited(ExitStatus::Code(0), &busy);
        assert!(matches!(ended, Ended::Installed));

        // It had all of that before.
        let (idle, _) = heard(&["bytes 7 9", "bytes 7 9"], &[]);
        let ended = exited(ExitStatus::Code(143), &idle);
        let status = "the installer ended with Code(143)";
        assert!(matches!(ended, Ended::Stopped { why, has_received: false } if why == status));
        let late = GuestError::Timeout {
            operation: "guest script",
            timeout: Duration::from_secs(60),
        };
        assert!(matches!(finished(Err(late), &idle), Ended::Stopped { .. }));
        for lost in [
            exited(ExitStatus::Lost, &idle),
            finished(Err(GuestError::Closed), &idle),
        ] {
            assert!(matches!(lost, Ended::Lost(_)));
        }
    }
}
