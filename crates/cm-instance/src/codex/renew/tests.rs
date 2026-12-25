//! `codex-renew` and `codex-busy` as Linux runs them, in a folder that stands for it.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use cm_guest::ExitStatus;

use super::*;
use crate::codex::VERSION;
use crate::codex::install_tests::MV;

/// When the service that runs was started.
const STARTED: u64 = 1_800_000_000;
const LOCALE: &str = "root/etc/default/locale";
const RELEASES: &str = "root/usr/local/lib/cm/codex";
const SOCKET: &str = "root/home/zoe/.codex/app-server-control/app-server-control.sock";
/// The release in use, unless a test says otherwise.
const OLD: &str = "0.0.9";
const NOTHING: [&str; 0] = [];
/// What asking whether something goes on comes to.
const ASKED: [&str; 2] = [
    "setpriv --reuid=1000 --regid=100 --init-groups",
    // As the user, with nothing of root's environment.
    "codex-busy /home/zoe/.codex/app-server-control/app-server-control.sock  /home/zoe ",
];

fn zoe() -> UserRecord {
    UserRecord {
        name: "zoe".into(),
        uid: 1000,
        gid: 100,
        home: "/home/zoe".into(),
    }
}

fn became(outcome: Outcome, version: &str) -> Renewal {
    Renewal {
        outcome,
        version: Some(version.into()),
    }
}

/// A scratch folder that stands for Linux, where the service runs [`OLD`] in English and nothing
/// goes on in it. What `codex-renew` calls only notes that it did.
struct Linux {
    path: PathBuf,
    _folder: tempfile::TempDir,
}

impl Linux {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        // What a process runs is told without links, and this folder can be behind one.
        let path = folder.path().canonicalize().unwrap();
        let linux = Self {
            path,
            _folder: folder,
        };
        linux.release(OLD);
        linux.uses(OLD);
        linux.set_language("LANG=en_US.UTF-8\n", STARTED - 60);
        linux.write("root/run/lock", "");
        linux.write("root/proc/net/unix", "");
        linux.write(
            "root/proc/42/environ",
            "HOME=/home/zoe\0LANG=en_US.UTF-8\0SHELL=/bin/sh\0",
        );
        linux.runs("42", OLD, "/system.slice/cm-codex.service");
        linux.serve("42", "");
        linux.answer("echo idle", "echo no");
        linux.stand_in("bin/id", "[ \"$*\" = '-g 1000' ] && echo 100");
        linux.stand_in(
            "bin/setpriv",
            "echo \"setpriv $1 $2 $3\" >>\"$log\"\nshift 3\nexec \"$@\"",
        );
        linux.stand_in("bin/flock", "[ ! -e \"${log%/*}/locked\" ]");
        linux.stand_in("bin/mv", MV);
        linux.stand_in("bin/sync", "exit 0");
        linux
    }

    fn at(&self, place: &str) -> PathBuf {
        self.path.join(place)
    }

    fn write(&self, place: &str, content: &str) {
        let path = self.at(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn stand_in(&self, place: &str, body: &str) {
        let log = cm_guest::quote(self.at("log").to_str().unwrap());
        self.write(place, &format!("#!/bin/sh\nlog={log}\n{body}\n"));
        fs::set_permissions(self.at(place), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// systemd's service has this process. `starts`: what comes of starting it, with the
    /// release in use then in `$release`; fine unless that ends it.
    fn serve(&self, pid: &str, starts: &str) {
        let current = self.at(RELEASES).join("current");
        let body = format!(
            r#"case "$*" in
show*=MainPID*) echo {pid}; exit ;;
show*=ExecMainStartTimestamp*) echo @{STARTED}; exit ;;
esac
release=$(readlink {current})
case "$1" in
start | restart) echo "systemctl $* of $release" >>"$log" ;;
*) echo "systemctl $*" >>"$log"; exit ;;
esac
{starts}"#,
            current = current.display(),
        );
        self.stand_in("bin/systemctl", &body);
    }

    /// What `codex-busy` does once it is asked: whether something goes on, and whether a turn
    /// got through.
    fn answer(&self, now: &str, since: &str) {
        let body = format!(
            "echo \"codex-busy $1 ${{2-}} $HOME ${{LC_ALL-}}\" >>\"$log\"\n\
             if [ \"${{2-}}\" = since ]; then\n{since}\nelse\n{now}\nfi"
        );
        self.stand_in("root/usr/local/libexec/cm/codex-busy", &body);
    }

    fn release(&self, version: &str) {
        self.stand_in(&format!("{RELEASES}/{version}/bin/codex"), "");
    }

    /// This one is in use from now on.
    fn uses(&self, version: &str) {
        let current = self.at(RELEASES).join("current");
        let _ = fs::remove_file(&current);
        symlink(version, current).unwrap();
    }

    fn in_use(&self) -> String {
        let release = fs::read_link(self.at(RELEASES).join("current")).unwrap();
        release.to_str().unwrap().to_owned()
    }

    /// The one there is to go back to.
    fn previous(&self) -> Option<String> {
        let name = fs::read_to_string(self.at(RELEASES).join("previous")).ok()?;
        Some(name.trim().to_owned())
    }

    /// Process `pid` runs this release, in this control group.
    fn runs(&self, pid: &str, version: &str, group: &str) {
        self.write(&format!("root/proc/{pid}/cgroup"), &format!("0::{group}\n"));
        let program = self.at(RELEASES).join(version).join("bin/codex");
        let link = self.at(&format!("root/proc/{pid}/exe"));
        let _ = fs::remove_file(&link);
        symlink(program, link).unwrap();
    }

    fn set_language(&self, line: &str, seconds: u64) {
        self.write(LOCALE, line);
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let file = fs::File::options().write(true).open(self.at(LOCALE));
        file.unwrap().set_modified(time).unwrap();
    }

    fn renew(&self) -> Result<Renewal> {
        let [renew, _] = programs(self.at("root").to_str().unwrap(), &zoe());
        self.write("codex-renew", &renew);
        let path = format!("{}:/usr/bin:/bin", self.at("bin").display());
        let mut command = Command::new("/bin/sh");
        command.arg(self.at("codex-renew")).env("PATH", path);
        let output = cm_platform::std_child_output(&mut command).unwrap();
        renewal(&Output {
            status: ExitStatus::Code(output.status.code().unwrap().try_into().unwrap()),
            stdout: output.stdout,
            stderr: output.stderr,
            truncated: false,
        })
    }

    #[track_caller]
    fn becomes(&self, outcome: Outcome, version: &str) {
        assert_eq!(self.renew().unwrap(), became(outcome, version));
    }

    /// What was called since the last look.
    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.at("log")).unwrap_or_default();
        let _ = fs::remove_file(self.at("log"));
        let root = self.at("root").display().to_string();
        log.lines().map(|line| line.replace(&root, "")).collect()
    }
}

#[test]
fn the_shell_understands_it() {
    let [renew, _] = programs("", &zoe());
    let mut command = Command::new("/bin/sh");
    command.args(["-n", "-c", &renew]);
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_service_that_started_with_what_holds_is_left_alone() {
    let linux = Linux::new();
    linux.becomes(Outcome::Current, OLD);
    // The same language, written another way.
    linux.set_language("LC_TIME=C\nLANG=\"en_US.UTF-8\"\n", STARTED + 60);
    linux.becomes(Outcome::Current, OLD);
    assert_eq!(linux.calls(), NOTHING);
}

#[test]
fn it_starts_again_for_another_language() {
    let linux = Linux::new();
    linux.set_language("LANG=ja_JP.UTF-8\n", STARTED + 60);
    linux.becomes(Outcome::Renewed, OLD);
    let mut calls = ASKED.to_vec();
    calls.push("systemctl reset-failed cm-codex.service");
    let restart = format!("systemctl restart cm-codex.service of {OLD}");
    calls.push(&restart);
    assert_eq!(linux.calls(), calls);
}

/// As when the computer went off after the change and before the start.
#[test]
fn it_starts_again_for_the_release_in_use() {
    let linux = Linux::new();
    // Its name is how the one that runs begins.
    linux.release("0.0");
    linux.uses("0.0");
    linux.becomes(Outcome::Renewed, "0.0");
    assert_eq!(linux.calls().len(), 4);
}

#[test]
fn a_language_of_the_persons_own_is_not_one_linux_got() {
    let linux = Linux::new();
    linux.write("root/proc/42/environ", "LANG=sv_SE.UTF-8\0");
    linux.becomes(Outcome::Current, OLD);
    assert_eq!(linux.calls(), NOTHING);
    // Within a second of its start, either may have been first.
    linux.set_language("LANG=ja_JP.UTF-8\n", STARTED);
    linux.becomes(Outcome::Renewed, OLD);
}

#[test]
fn a_new_release_takes_over_from_a_service_with_nothing_going_on() {
    let linux = Linux::new();
    linux.release(VERSION);
    linux.becomes(Outcome::Renewed, VERSION);
    assert_eq!(linux.in_use(), VERSION);
    assert_eq!(linux.previous().as_deref(), Some(OLD));
    assert!(linux.at(RELEASES).join(OLD).join("bin/codex").exists());
    let calls = linux.calls();
    let restart = format!("systemctl restart cm-codex.service of {VERSION}");
    assert_eq!(calls[3], restart, "{calls:?}");
    // It has to tell of the conversations before it is relied on.
    let asked = "codex-busy /home/zoe/.codex/app-server-control/app-server-control.sock since";
    assert!(calls.last().unwrap().starts_with(asked), "{calls:?}");

    linux.runs("42", VERSION, "/system.slice/cm-codex.service");
    linux.becomes(Outcome::Current, VERSION);
    assert_eq!(linux.calls(), NOTHING);
}

/// It is tried at once, so that nobody has to wait for one that does not start.
#[test]
fn without_a_service_that_runs_it_is_tried_and_ended_again() {
    let linux = Linux::new();
    linux.release(VERSION);
    fs::remove_dir_all(linux.at("root/proc/42")).unwrap();
    linux.serve("0", "");
    linux.becomes(Outcome::Renewed, VERSION);
    assert_eq!(linux.in_use(), VERSION);
    let calls = linux.calls();
    let restart = format!("systemctl restart cm-codex.service of {VERSION}");
    assert_eq!(calls[1], restart, "{calls:?}");
    assert_eq!(calls.last().unwrap(), "systemctl stop cm-codex.service");
}

/// `codex` starts one by itself, from a copy of its own.
#[test]
fn another_server_that_listens_is_left_alone() {
    let linux = Linux::new();
    linux.release(VERSION);
    fs::remove_dir_all(linux.at("root/proc/42")).unwrap();
    linux.serve("0", "");
    linux.write(SOCKET, "");
    let line = format!(
        "0000000000000000: 00000002 00000000 00010000 0001 01 7001 {}\n",
        linux.at(SOCKET).display()
    );
    linux.write("root/proc/net/unix", &line);
    linux.becomes(Outcome::Renewed, VERSION);
    assert_eq!(linux.calls(), NOTHING);
    assert_eq!(linux.in_use(), VERSION);
}

#[test]
fn while_something_goes_on_it_is_left_alone() {
    let answers = ["echo busy", "echo 'no answer' >&2; exit 1", "exit 0"];
    for answer in answers {
        let linux = Linux::new();
        linux.release(VERSION);
        linux.answer(answer, "echo no");
        linux.becomes(Outcome::Busy, OLD);
        assert_eq!(linux.calls(), ASKED, "{answer}");
        assert_eq!((linux.in_use().as_str(), linux.previous()), (OLD, None));
    }
}

#[test]
fn codex_in_a_terminal_keeps_the_release_it_is_of() {
    let changes: [fn(&Linux); 2] = [
        |_| {},
        // It is in use since, and only the service was not started again.
        |linux| linux.uses(VERSION),
    ];
    for change in changes {
        let linux = Linux::new();
        linux.release(VERSION);
        change(&linux);
        linux.runs("77", OLD, "/user.slice/user-1000.slice/session-3.scope");
        linux.becomes(Outcome::Busy, &linux.in_use());
        assert_eq!(linux.calls(), NOTHING);
        // It has just ended.
        fs::remove_file(linux.at("root/proc/77/cgroup")).unwrap();
        linux.becomes(Outcome::Renewed, VERSION);
    }
}

/// It joins the server again once that has started.
#[test]
fn codex_in_a_terminal_does_not_put_off_another_language() {
    let linux = Linux::new();
    linux.set_language("LANG=ja_JP.UTF-8\n", STARTED + 60);
    linux.runs("77", OLD, "/user.slice/user-1000.slice/session-3.scope");
    linux.becomes(Outcome::Renewed, OLD);
}

#[test]
fn whoever_was_just_told_that_it_listens_or_starts_it_comes_first() {
    let linux = Linux::new();
    linux.release(VERSION);
    linux.write("root/run/cm-codex.told", "");
    linux.becomes(Outcome::Busy, OLD);
    fs::remove_file(linux.at("root/run/cm-codex.told")).unwrap();
    linux.write("locked", "");
    linux.becomes(Outcome::Busy, OLD);
    assert_eq!(linux.calls(), NOTHING);
}

#[test]
fn a_new_release_that_does_not_work_makes_way_for_the_one_before() {
    let is_new = format!("[ \"$release\" != {VERSION} ]");
    let never = is_new.as_str();
    for (starts, tells) in [(never, "echo no"), ("", "exit 1")] {
        for is_running in [true, false] {
            let linux = Linux::new();
            linux.release(VERSION);
            linux.answer("echo idle", tells);
            linux.serve(if is_running { "42" } else { "0" }, starts);
            if !is_running {
                fs::remove_dir_all(linux.at("root/proc/42")).unwrap();
            }
            linux.becomes(Outcome::Refused, OLD);
            assert_eq!((linux.in_use().as_str(), linux.previous()), (OLD, None));
            let calls = linux.calls();
            let last = match is_running {
                true => format!("systemctl start cm-codex.service of {OLD}"),
                false => "systemctl stop cm-codex.service".to_owned(),
            };
            assert_eq!(*calls.last().unwrap(), last, "{calls:?}");

            // Not again before Linux starts anew.
            linux.becomes(Outcome::Current, OLD);
            assert_eq!(linux.calls(), NOTHING);
            fs::remove_file(linux.at("root/run/cm-codex.refused")).unwrap();
            linux.answer("echo idle", "echo no");
            linux.serve(if is_running { "42" } else { "0" }, "");
            linux.becomes(Outcome::Renewed, VERSION);
        }
    }
}

/// Whichever step a power cut comes after.
#[test]
fn a_change_that_was_cut_off_is_brought_to_its_end() {
    let cuts: [fn(&Linux); 4] = [
        |linux| linux.write(&format!("{RELEASES}/.previous"), ""),
        |linux| linux.write(&format!("{RELEASES}/previous"), OLD),
        |linux| symlink(VERSION, linux.at(RELEASES).join(".current")).unwrap(),
        |linux| {
            linux.write(&format!("{RELEASES}/previous"), OLD);
            linux.uses(VERSION);
        },
    ];
    for (at, cut) in cuts.into_iter().enumerate() {
        let linux = Linux::new();
        linux.release(VERSION);
        cut(&linux);
        linux.becomes(Outcome::Renewed, VERSION);
        assert_eq!(linux.in_use(), VERSION, "{at}");
        assert_eq!(linux.previous().as_deref(), Some(OLD), "{at}");
        let mut left: Vec<_> = fs::read_dir(linux.at(RELEASES))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort_unstable();
        assert_eq!(left, [OLD, VERSION, "current", "previous"], "{at}");
    }
}

#[test]
fn without_a_service_to_replace_nothing_happens() {
    let changes: [fn(&Linux); 5] = [
        |linux| linux.serve("0", ""),
        |linux| linux.serve("", ""),
        // It ended after systemd was asked.
        |linux| fs::remove_dir_all(linux.at("root/proc/42")).unwrap(),
        // There is nothing to start in its place.
        |linux| fs::remove_file(linux.at(RELEASES).join("current")).unwrap(),
        |linux| fs::remove_file(linux.at(RELEASES).join("current/bin/codex")).unwrap(),
    ];
    for (at, change) in changes.iter().enumerate() {
        let linux = Linux::new();
        linux.set_language("LANG=ja_JP.UTF-8\n", STARTED + 60);
        change(&linux);
        let renewal = linux.renew().unwrap();
        assert_eq!(renewal.outcome, Outcome::Current, "{at}");
        assert_eq!(renewal.version.is_some(), at < 3, "{at}");
        assert_eq!(linux.calls(), NOTHING, "{at}");
    }
}

#[test]
fn a_start_that_fails_is_told_in_one_line() {
    let linux = Linux::new();
    linux.set_language("LANG=ja_JP.UTF-8\n", STARTED + 60);
    linux.serve("42", "echo 'Job failed.' >&2; echo 'See more.' >&2; exit 1");
    assert_eq!(
        linux.renew().unwrap_err().to_string(),
        "renewing the Codex service failed inside Linux: Code(1): Job failed."
    );
}

#[test]
fn anything_but_one_of_its_words_and_a_release_is_an_error() {
    let said = |code, words: &str| {
        renewal(&Output {
            status: ExitStatus::Code(code),
            stdout: words.into(),
            stderr: Vec::new(),
            truncated: false,
        })
    };
    let nothing = said(0, "current \n").unwrap();
    assert_eq!((nothing.outcome, nothing.version), (Outcome::Current, None));
    for (code, words) in [
        (0, ""),
        (0, "idle 1.2.3\n"),
        (0, "busy"),
        (1, "renewed 1.2.3\n"),
    ] {
        let renewal = said(code, words);
        assert!(
            matches!(renewal, Err(InstanceError::GuestCommand { .. })),
            "{code} {words}: {renewal:?}"
        );
    }
}

#[test]
fn linux_gets_both_programs() {
    let files = files(&zoe());
    let heads: Vec<_> = files
        .iter()
        .map(|file| (file.path, file.mode, file.content.lines().next().unwrap()))
        .collect();
    let renew = ("/usr/local/libexec/cm/codex-renew", 0o755, "#!/bin/sh");
    let python = "#!/usr/bin/python3 -IS";
    let busy = ("/usr/local/libexec/cm/codex-busy", 0o755, python);
    assert_eq!(heads, [renew, busy]);
}

#[test]
fn codex_busy_tells_whether_something_goes_on() {
    let python = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 9))",
    ]));
    if !python.is_ok_and(|result| result.stdout.starts_with(b"True")) {
        eprintln!("skipped: no Python 3.9 or later");
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("codex-busy");
    let [_, busy] = programs("", &zoe());
    fs::write(&program, busy).unwrap();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/codex_busy_test.py");
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .args(["-I", "-B"])
            .arg(tests)
            .arg(program),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
