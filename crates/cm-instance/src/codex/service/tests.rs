//! The three programs as `/bin/sh` runs them, in a folder that stands for Linux.
#![allow(clippy::unwrap_used)]

use std::fs::{self, Permissions};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::SystemTime;

use super::*;
use crate::codex::install_tests::MV;

const HOME: &str = "/home/zoe";
const SERVE: &str = "/usr/local/libexec/cm/codex-serve";
const SERVICE: &str = "/usr/local/libexec/cm/codex-service";
const LAUNCHER: &str = "/usr/local/bin/codex";
const SETTINGS: &str = "/usr/local/libexec/cm/codex-settings";
const BUSY: &str = "/usr/local/libexec/cm/codex-busy";
/// When somebody was last told that it listens.
const TOLD: &str = "/run/cm-codex.told";
const RELEASES: &str = "/usr/local/lib/cm/codex";
/// The release before [`VERSION`].
const EARLIER: &str = "0.179.0";
const SOCKET: &str = "/tmp/codex-daemon-501/0a1b2c";
const TRIED: &str = "reset-failed cm-codex.service\nstart cm-codex.service\n";
/// The service's process, when there is one.
const PID: u32 = 42;

/// What a Mac has not, or what answers as the test wants: with the files next to `bin`.
const STAND_INS: [(&str, &str); 11] = [
    (
        "systemctl",
        r#"case "$1" in
show | is-active) ;;
*) echo "$*" >>log ;;
esac
case "$*" in
is-active*install.scope) [ -e installs ] ;;
is-active*) cat state && grep -qx active state ;;
show*MainPID*) echo 42 ;;
show*InvocationID*) echo run-1 ;;
start* | restart*) . ./start ;;
stop*) echo inactive >state ;;
esac"#,
    ),
    (
        "journalctl",
        r#"case "$*" in *_SYSTEMD_INVOCATION_ID=run-1) cat journal ;; esac"#,
    ),
    ("systemd-run", "cat refusal"),
    ("sudo", r#"echo "sudo $*" >>log"#),
    ("setpriv", "shift 3\ncd \"$before\"\nexec \"$@\""),
    ("flock", "[ ! -e locked ]"),
    ("tail", "[ ! -e lives ]"),
    ("pgrep", "exit 1"),
    ("mv", MV),
    ("sync", "exit 0"),
    (
        "timeout",
        r#"[ "$1" != -k ] || shift 2
echo "$1" >limit
shift
cd "$before"
exec "$@""#,
    ),
];

/// The program of a release, in Linux.
fn codex(version: &str) -> String {
    format!("{RELEASES}/{version}/bin/codex")
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn program(path: &Path, text: &str) {
    write(path, &format!("#!/bin/sh\n{text}\n"));
    fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
}

/// A folder that stands for a Linux with Codex, where nobody listens and the service does
/// not run and will not start.
struct Linux {
    folder: tempfile::TempDir,
    /// Without links on the way, as in Linux.
    root: PathBuf,
}

impl Linux {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap().join("root");
        let linux = Self { folder, root };
        for (name, text) in STAND_INS {
            let text = format!("before=$PWD\ncd \"${{0%/*}}/..\"\n{text}");
            program(&linux.beside("bin").join(name), &text);
        }
        for name in ["log", "journal", "refusal"] {
            write(&linux.beside(name), "");
        }
        write(&linux.beside("state"), "inactive\n");
        write(
            &linux.beside("start"),
            "echo 'Job for it failed.' >&2\nexit 1\n",
        );
        write(&linux.path("/run/lock"), "");
        write(&linux.path("/proc/net/unix"), "");
        write(&linux.path(SOCKET), "");
        let control = linux.path(HOME).join(".codex/app-server-control");
        fs::create_dir_all(&control).unwrap();
        symlink(linux.path(SOCKET), control.join("app-server-control.sock")).unwrap();
        let session = "cd -- \"$2\"\nshift 2\nexec \"$@\"";
        program(&linux.path("/usr/local/libexec/cm/session"), session);
        linux.release(VERSION);
        program(
            &linux.path(&codex(VERSION)),
            "for word; do printf '<%s>\\n' \"$word\"; done",
        );
        symlink(VERSION, linux.path(RELEASES).join("current")).unwrap();
        linux.is_for(linux.root.metadata().unwrap().uid());
        linux
    }

    /// Our programs, for an account whose user has this number.
    fn is_for(&self, uid: u32) {
        let user = UserRecord {
            name: "zoe".into(),
            uid,
            gid: uid,
            home: HOME.into(),
        };
        let programs = programs(self.root.to_str().unwrap(), &user);
        for (path, text) in [SERVE, SERVICE, LAUNCHER].into_iter().zip(programs) {
            write(&self.path(path), &text);
        }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }

    /// One of the files the stand-ins go by.
    fn beside(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn release(&self, name: &str) {
        let folder = self.path(RELEASES).join(name);
        write(&folder.join("codex-package.json"), "{}");
    }

    /// What an earlier version of the app put there and its successor, which has been in use
    /// for a minute.
    fn has_changed(&self) {
        program(&self.path(&codex(EARLIER)), "");
        self.release(EARLIER);
        let previous = self.path(RELEASES).join("previous");
        write(&previous, &format!("{EARLIER}\n"));
        let file = fs::File::options().write(true).open(previous).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
    }

    fn in_use(&self) -> String {
        let release = fs::read_link(self.path(RELEASES).join("current")).unwrap();
        release.to_str().unwrap().to_owned()
    }

    fn releases(&self) -> Vec<String> {
        let entries = fs::read_dir(self.path(RELEASES)).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The kernel knows Codex's socket, with these flags.
    fn knows_the_socket(&self, flags: &str) {
        let socket = self.path(SOCKET);
        let line = format!(
            "0000000000000000: 00000002 00000000 {flags} 0001 01 7001 {}\n",
            socket.display()
        );
        write(&self.path("/proc/net/unix"), &line);
    }

    /// Process `pid`, which runs `program`, is the one that listens.
    fn listens(&self, pid: u32, program: &str) {
        self.knows_the_socket("00010000");
        let process = self.path(&format!("/proc/{pid}"));
        fs::create_dir_all(process.join("fd")).unwrap();
        for (link, target) in [
            ("fd/9", PathBuf::from("socket:[7001]")),
            ("exe", self.path(program)),
        ] {
            let link = process.join(link);
            let _ = fs::remove_file(&link);
            symlink(target, link).unwrap();
        }
    }

    /// Somebody is connected where Codex listens.
    fn is_joined(&self) {
        let list = self.path("/proc/net/unix");
        let socket = self.path(SOCKET);
        let line = format!(
            "0000000000000000: 00000003 00000000 00000000 0001 03 7002 {}\n",
            socket.display()
        );
        write(&list, &(fs::read_to_string(&list).unwrap() + &line));
    }

    /// The service runs and listens, says this once it is asked whether it is busy, and it is
    /// a minute since somebody was told that it listens.
    fn runs_and_says(&self, answer: &str) {
        self.listens(PID, &codex(VERSION));
        write(&self.beside("state"), "active\n");
        let answer = format!(
            "echo \"asked $*\" >>{}\n{answer}",
            self.beside("log").display()
        );
        program(&self.path(BUSY), &answer);
        write(&self.path(TOLD), "");
        self.was_told(Duration::from_secs(60));
        write(&self.beside("log"), "");
    }

    fn was_told(&self, ago: Duration) {
        let file = fs::File::options().write(true).open(self.path(TOLD));
        file.unwrap().set_modified(SystemTime::now() - ago).unwrap();
    }

    fn rest(&self) -> String {
        let (code, said) = self.run(SERVICE, &["rest"], &[]);
        assert_eq!(code, 0);
        said
    }

    /// The exit code of one of our programs, and what it printed.
    fn run(&self, name: &str, words: &[&str], more: &[(&str, &str)]) -> (i32, String) {
        let output = self.output(name, words, more);
        let said = String::from_utf8(output.stdout).unwrap();
        (output.status.code().unwrap(), said)
    }

    fn output(&self, name: &str, words: &[&str], more: &[(&str, &str)]) -> process::Output {
        let path = format!("{}:/usr/bin:/bin", self.beside("bin").display());
        let mut command = Command::new("/bin/sh");
        command
            .arg(self.path(name))
            .args(words)
            .env_clear()
            .envs([("PATH", path.as_str()), ("HOME", HOME)])
            .envs(more.iter().copied())
            .current_dir(&self.root);
        cm_platform::std_child_output(&mut command).unwrap()
    }

    fn start(&self) -> (i32, String) {
        write(&self.beside("log"), "");
        self.run(SERVICE, &["start"], &[])
    }

    /// What systemd was told, but for questions, and whether `sudo` was used.
    fn log(&self) -> String {
        fs::read_to_string(self.beside("log")).unwrap()
    }
}

#[test]
fn the_unit_keeps_to_what_codex_and_its_sandbox_bear() {
    let text = unit(501, 8);
    for option in [
        "RestrictNamespaces",
        "ProtectKernel",
        "ProcSubset",
        "SystemCallFilter",
        "PrivateTmp",
        "MemoryHigh",
        "[Install]",
    ] {
        assert!(!text.contains(option), "{option}");
    }
    assert!(text.contains("\nUser=501\n"));
    assert!(text.contains("\nOOMPolicy=continue\n"));
    assert!(text.contains("\nMemoryMax=75%\nCPUQuota=600%\n"));
    assert!(unit(501, 0).contains("\nCPUQuota=50%\n"));
    let claude = include_str!("../../builds/install.py");
    assert!(claude.contains(&format!("\nSHARE = {SHARE}\n")), "as much");
    assert!(claude.contains("\"CPUWeight=50\\n\"") && text.contains("\nCPUWeight=50\n"));
}

#[test]
fn the_shell_understands_the_programs() {
    let linux = Linux::new();
    for path in [SERVE, SERVICE, LAUNCHER] {
        let mut command = Command::new("/bin/sh");
        command.arg("-n").arg(linux.path(path));
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn the_launcher_starts_the_service_for_what_may_need_it() {
    let linux = Linux::new();
    let with_service: [&[&str]; 7] = [
        &[],
        &["it's  \"odd\"", "", "$HOME `id` \\n *", "-"],
        &["resume", "--last"],
        &["--search", "fork"],
        &["--", "--help"],
        &["app-server", "daemon", "start"],
        &["new-in-the-next-release"],
    ];
    let with_settings: [&[&str]; 5] = [
        &["exec", "resume", "it's  \"odd\"", ""],
        &["mcp", "list"],
        &["app-server", "--listen", "unix://"],
        &["--no-daemon"],
        &["fork", "--no-daemon", "--last"],
    ];
    let alone: [&[&str]; 4] = [
        &["--version"],
        &["resume", "--help"],
        &["exec", "-h"],
        &["help", "exec"],
    ];
    let here = linux.root.display();
    let start = format!("sudo -n {} start {here}\n", linux.path(SERVICE).display());
    let settings = format!("sudo -n {} {here}\n", linux.path(SETTINGS).display());
    let with_service = with_service.map(|words| (words, start.as_str()));
    let with_settings = with_settings.map(|words| (words, settings.as_str()));
    let alone = alone.map(|words| (words, ""));
    let cases = with_service.into_iter().chain(with_settings).chain(alone);
    for (words, log) in cases {
        write(&linux.beside("log"), "");
        let said: String = words.iter().map(|word| format!("<{word}>\n")).collect();
        assert_eq!(linux.run(LAUNCHER, words, &[]), (0, said));
        assert_eq!(linux.log(), log, "{words:?}");
    }
}

/// Codex goes by the name they gave the folder, where links may be on the way.
#[test]
fn the_launcher_says_where_the_conversation_is_to_work() {
    let linux = Linux::new();
    let here = linux.root.to_str().unwrap();
    let within = format!("{here}/../app");
    let cases: [(&[&str], &str); 8] = [
        (
            &["-C", "/work/it's  \"odd\" \\n"],
            "/work/it's  \"odd\" \\n",
        ),
        (&["exec", "--cd", "../app", "go on"], &within),
        (&["--cd=/work/app", "resume"], "/work/app"),
        (&["-C/work/app"], "/work/app"),
        (&["-C=../app"], &within),
        (&["-C", "/work/app", "-C", "/work/lib"], "/work/lib"),
        (&["--", "-C", "/work/app"], here),
        (&["-C"], here),
    ];
    // By a link, which Codex does not hear of.
    let link = linux.beside("link");
    symlink(&linux.root, &link).unwrap();
    let by_link = [("PWD", link.to_str().unwrap())];
    program(
        &linux.beside("bin/sudo"),
        &format!("printf %s \"$*\" >{}", linux.beside("log").display()),
    );
    for (words, folder) in cases {
        linux.run(LAUNCHER, words, &by_link);
        let log = linux.log();
        assert!(log.ends_with(&format!(" {folder}")), "{words:?}: {log}");
    }
}

#[test]
fn the_launcher_says_so_when_the_start_takes_long() {
    let linux = Linux::new();
    let said = || String::from_utf8(linux.output(LAUNCHER, &[], &[]).stderr).unwrap();
    assert_eq!(said(), "");
    // What takes two seconds elsewhere is over at once here.
    program(&linux.beside("bin/sleep"), "exit 0");
    program(&linux.beside("bin/sudo"), "/bin/sleep 1");
    assert_eq!(said(), "Starting Codex...\n");
}

#[test]
fn the_launcher_leaves_the_service_to_the_accounts_own_codex() {
    let linux = Linux::new();
    for more in [("CODEX_HOME", "/home/zoe/other"), ("HOME", "/root")] {
        assert_eq!(linux.run(LAUNCHER, &[], &[more]).0, 0);
        assert_eq!(linux.log(), "", "{more:?}");
    }
    linux.run(LAUNCHER, &[], &[("CODEX_HOME", "/home/zoe/.codex/")]);
    assert_ne!(linux.log(), "");

    write(&linux.beside("log"), "");
    linux.is_for(linux.root.metadata().unwrap().uid() + 1);
    assert_eq!(linux.run(LAUNCHER, &[], &[]).0, 0);
    assert_eq!(linux.log(), "");
}

#[test]
fn only_when_nobody_listens_is_the_service_started() {
    let linux = Linux::new();
    linux.listens(77, "/home/zoe/.codex/packages/codex");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), "");
    // One that is ending takes no conversation any more.
    write(&linux.beside("state"), "deactivating\n");
    write(&linux.beside("start"), "");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), TRIED);
    // A connection is not somebody who listens.
    write(&linux.beside("state"), "inactive\n");
    linux.knows_the_socket("00000000");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), TRIED);
    // It runs, but where nobody finds it.
    write(&linux.beside("state"), "active\n");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), TRIED.replace("\nstart", "\nrestart"));
}

/// A conversation reads them as it opens, whoever listens and for how long.
#[test]
fn every_start_has_the_settings_made_anew_first() {
    let linux = Linux::new();
    let log = linux.beside("log");
    let note = format!("echo \"settings <$*>\" | tee -a {}", log.display());
    program(&linux.path(SETTINGS), &note);
    linux.listens(77, "/home/zoe/.codex/packages/codex");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), "settings <>\n");
    write(&linux.path("/proc/net/unix"), "");
    write(&linux.beside("start"), "");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.log(), format!("settings <>\n{TRIED}"));
    // For a conversation, with the folder it is about to open in.
    write(&log, "");
    assert_eq!(linux.run(SERVICE, &["start", "/work/it's"], &[]).0, 0);
    assert_eq!(linux.log(), format!("settings </work/it's>\n{TRIED}"));
}

#[test]
fn a_failed_start_is_told_in_codex_own_words_and_not_repeated() {
    let linux = Linux::new();
    let refused = r#"{"error":{"data":{"reason":"configLoad","detail":"`a` is\n no longer"}}}"#;
    let broken = r#"{"error":{"data":{"reason":"internal","detail":"no matter"}}}"#;
    let up = "Error: of the profile\ncodex-serve: it is up to Codex now\n";
    for (journal, refusal, code, said) in [
        (
            "one\n\u{1b}[31mError: \u{1b}[0mcannot\topen  it\n\nCaused by:\n    0: C:\\new\n",
            "",
            4,
            "cannot open it Caused by: 0: C:\\new\n",
        ),
        (
            "one\n\ntwo\nnote: run with `RUST_BACKTRACE=1`\n",
            "",
            4,
            "two\n",
        ),
        ("", broken, 4, "Job for it failed.\n"),
        ("Error: other words\n", refused, 3, "`a` is no longer\n"),
    ] {
        write(&linux.beside("journal"), &format!("{up}{journal}"));
        write(&linux.beside("refusal"), &format!("hello\n{refusal}\n"));
        assert_eq!(linux.start(), (code, said.to_owned()));
        assert_eq!(linux.log(), format!("{TRIED}stop cm-codex.service\n"));
    }
    // Another one listens by then.
    linux.knows_the_socket("00010000");
    fs::rename(linux.path("/proc/net/unix"), linux.beside("list")).unwrap();
    write(&linux.path("/proc/net/unix"), "");
    write(
        &linux.beside("start"),
        "mv list root/proc/net/unix\nexit 1\n",
    );
    assert_eq!(linux.start(), (0, String::new()));
}

#[test]
fn a_new_release_that_does_not_start_makes_way_for_the_one_before() {
    let linux = Linux::new();
    linux.has_changed();
    let start = format!(
        "case $(readlink root{RELEASES}/current) in\n\
         {EARLIER}) ;;\n*) echo 'Job for it failed.' >&2; exit 1 ;;\nesac"
    );
    write(&linux.beside("start"), &start);
    assert_eq!(linux.start(), (0, format!("{EARLIER}\n")));
    let twice = format!("{TRIED}stop cm-codex.service\n{TRIED}");
    assert_eq!(linux.log(), twice);
    assert_eq!(linux.in_use(), EARLIER);
    // It is there to be tried again, but not before Linux starts anew.
    assert_eq!(linux.releases(), [EARLIER, VERSION, "current"]);
    let refused = fs::read_to_string(linux.path("/run/cm-codex.refused")).unwrap();
    assert_eq!(refused, format!("{VERSION}\n"));
    assert_eq!(linux.start(), (0, format!("{EARLIER}\n")));
    assert_eq!(linux.log(), TRIED);
}

#[test]
fn when_the_one_before_does_not_start_either_its_reason_is_told() {
    let linux = Linux::new();
    linux.has_changed();
    let start =
        format!("echo \"Error: $(readlink root{RELEASES}/current) is broken\" >journal\nexit 1");
    write(&linux.beside("start"), &start);
    let is_broken = (4, format!("{EARLIER} is broken\n"));
    assert_eq!(linux.start(), is_broken);
    let twice = format!("{TRIED}stop cm-codex.service\n");
    assert_eq!(linux.log(), twice.repeat(2));
    // There is none before that one.
    assert_eq!(linux.start(), is_broken);
    assert_eq!(linux.log(), twice);
}

#[test]
fn a_start_that_is_not_possible_is_not_tried() {
    let linux = Linux::new();
    write(&linux.beside("locked"), "");
    let (code, said) = linux.start();
    assert_eq!((code, said.lines().count()), (4, 1));
    fs::remove_file(linux.path("/usr/local/lib/cm/codex/current")).unwrap();
    assert_eq!(linux.start(), (5, String::new()));
    assert_eq!(linux.log(), "");
}

#[test]
fn a_service_nobody_uses_ends() {
    let linux = Linux::new();
    linux.runs_and_says("echo idle");
    let socket = linux
        .path(HOME)
        .join(".codex/app-server-control/app-server-control.sock");
    assert_eq!(linux.rest(), "resting\n");
    let log = format!("asked {}\nstop cm-codex.service\n", socket.display());
    assert_eq!(linux.log(), log);
    // Then there is nothing to end, nor in a Linux where it never ran.
    write(&linux.beside("log"), "");
    assert_eq!(linux.rest(), "resting\n");
    assert_eq!(Linux::new().rest(), "resting\n");
    // Another server than the service is not ours to end.
    linux.runs_and_says("echo idle");
    fs::remove_dir_all(linux.path(&format!("/proc/{PID}"))).unwrap();
    linux.listens(77, "/home/zoe/.codex/packages/codex");
    assert_eq!(linux.rest(), "resting\n");
    assert_eq!(linux.log(), "");
}

#[test]
fn a_service_somebody_uses_goes_on() {
    let linux = Linux::new();
    // The question itself is a connection, and one that stays is somebody else's.
    let joins = format!(
        "echo idle\nsed 's/ 00010000 / 00000000 /' {0} >more\ncat more >>{0}",
        linux.path("/proc/net/unix").display()
    );
    for answer in ["echo busy", "exit 1", joins.as_str()] {
        linux.runs_and_says(answer);
        assert_eq!(linux.rest(), "in use\n", "{answer}");
        assert_eq!(linux.log().lines().count(), 1, "{answer}");
    }
    linux.runs_and_says("echo idle");
    linux.is_joined();
    assert_eq!(linux.rest(), "in use\n");
    // Whoever was told that it listens is about to join.
    linux.runs_and_says("echo idle");
    assert_eq!(linux.start(), (0, String::new()));
    assert_eq!(linux.rest(), "in use\n");
    // Somebody starts it right now.
    linux.was_told(Duration::from_secs(60));
    write(&linux.beside("locked"), "");
    assert_eq!(linux.rest(), "in use\n");
    assert_eq!(linux.log(), "");
}

#[test]
fn the_service_waits_until_its_own_process_listens() {
    let linux = Linux::new();
    linux.listens(PID, &codex(VERSION));
    assert_eq!(linux.run(SERVICE, &["await", "42"], &[]).0, 0);
    assert_eq!(linux.run(SERVICE, &["await", "77"], &[]).0, 1);
}

#[test]
fn a_process_that_does_not_end_when_told_is_killed() {
    let linux = Linux::new();
    for (setup, signal) in [("", 15), ("trap '' TERM;", 9)] {
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!("{setup} echo ready; exec sleep 60"))
            .stdout(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut String::new()).unwrap();
        let pid = child.id().to_string();
        assert_eq!(linux.run(SERVICE, &["finish", &pid], &[]).0, 0);
        assert_eq!(child.wait().unwrap().signal(), Some(signal));
        write(&linux.beside("lives"), "");
    }
    assert_eq!(linux.run(SERVICE, &["finish"], &[]).0, 0);
}

#[test]
fn releases_go_once_nothing_needs_them() {
    let linux = Linux::new();
    for name in ["0.178.0", EARLIER, ".old"] {
        linux.release(name);
    }
    write(&linux.path(&format!("{RELEASES}/own/notes")), "");
    // What people unpack themselves, and their notes beside it.
    let theirs = ["/opt/codex", "/usr/local/lib/codex"].map(|place| linux.path(place));
    for place in &theirs {
        write(&place.join(EARLIER).join("codex-package.json"), "{}");
        write(&place.join("notes"), "");
    }
    let mut left = vec!["0.178.0", EARLIER, VERSION, "current", "own"];
    // Somebody else's server says nothing about the current release.
    linux.listens(77, &codex("0.178.0"));
    linux.start();
    assert_eq!(linux.releases(), left);
    // The service runs with it, but another one is being installed.
    fs::remove_dir_all(linux.path("/proc/77/fd")).unwrap();
    linux.listens(PID, &codex(VERSION));
    write(&linux.beside("installs"), "");
    linux.start();
    assert_eq!(linux.releases(), left);
    fs::remove_file(linux.beside("installs")).unwrap();
    linux.start();
    left.remove(1);
    assert_eq!(linux.releases(), left);
    for place in &theirs {
        assert!(place.join(EARLIER).join("codex-package.json").exists());
        assert!(place.join("notes").exists());
    }
}

#[test]
fn the_release_before_stays_until_its_successor_got_through_a_turn() {
    let linux = Linux::new();
    linux.has_changed();
    linux.release("0.178.0");
    let before = [EARLIER, VERSION, "current", "previous"];
    for answer in ["echo no", "exit 1"] {
        linux.runs_and_says(answer);
        assert_eq!(linux.start(), (0, String::new()));
        assert_eq!(linux.releases(), before, "{answer}");
    }
    let asked = linux.log();
    let since: u64 = asked.trim().rsplit(' ').next().unwrap().parse().unwrap();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let ago = now.unwrap().as_secs() - since;
    assert!(
        asked.contains(" since ") && (60..90).contains(&ago),
        "{asked}"
    );

    linux.runs_and_says("echo yes");
    linux.start();
    assert_eq!(linux.releases(), [VERSION, "current"]);
}

/// Nobody could change to it so far.
#[test]
fn the_release_that_waits_to_be_the_one_in_use_stays() {
    let linux = Linux::new();
    linux.release("0.178.0");
    linux.release(EARLIER);
    program(&linux.path(&codex(EARLIER)), "");
    let current = linux.path(RELEASES).join("current");
    fs::remove_file(&current).unwrap();
    symlink(EARLIER, &current).unwrap();
    linux.listens(PID, &codex(EARLIER));
    linux.start();
    assert_eq!(linux.releases(), [EARLIER, VERSION, "current"]);
}

#[test]
fn codex_gets_the_profile_unless_that_does_not_get_through() {
    let linux = Linux::new();
    let text = r#"echo "$*|$PROFILE|$HOME|$PWD|${CODEX_HOME-}${TERM_PROGRAM-}${INVOCATION_ID-}""#;
    program(&linux.path(&codex(VERSION)), text);
    let home = linux.path(HOME);
    let home = home.to_str().unwrap();
    for (profile, shell, seen) in [
        (
            "HOME=/ CODEX_HOME=/ TERM_PROGRAM=x; export CODEX_HOME TERM_PROGRAM; cd /",
            "/bin/bash",
            "yes",
        ),
        ("echo hello >&2", "/usr/bin/fish", "yes"),
        ("exit 0", "/bin/bash", ""),
        ("exec true", "/bin/bash", ""),
        ("set -e; false", "/bin/bash", ""),
    ] {
        let profile = format!("export PROFILE=yes\n{profile}\n");
        write(&linux.path("/home/zoe/.profile"), &profile);
        let more = [("HOME", home), ("SHELL", shell), ("INVOCATION_ID", "1")];
        let run = linux.run(SERVE, &["--listen", "unix://"], &more);
        let said = format!("app-server --listen unix://|{seen}|{home}|{home}|\n");
        assert_eq!(run, (0, said), "{profile}");
    }
}

#[test]
fn a_slow_profile_leaves_codex_time_to_start() {
    let linux = Linux::new();
    linux.run(SERVE, &[], &[]);
    let limit = fs::read_to_string(linux.beside("limit")).unwrap();
    let limit: u32 = limit.trim().parse().unwrap();
    let unit = unit(501, 8);
    let (_, all) = unit.split_once("\nTimeoutStartSec=").unwrap();
    let all: u32 = all.lines().next().unwrap().parse().unwrap();
    // It runs once to be tried and once more for Codex.
    assert!(2 * limit + 5 < all, "{limit} of {all}");
}

#[test]
fn whether_it_rests_is_what_it_said() {
    let said = |code, words: &str| {
        rested(&Output {
            status: ExitStatus::Code(code),
            stdout: words.into(),
            stderr: Vec::new(),
            truncated: false,
        })
    };
    assert!(said(0, "resting\n").unwrap());
    assert!(!said(0, "in use\n").unwrap());
    for (code, words) in [(0, ""), (2, "resting\n")] {
        let refused = said(code, words);
        assert!(matches!(refused, Err(InstanceError::GuestCommand { .. })));
    }
}

#[test]
fn its_exit_code_becomes_the_error() {
    let ended = |code| {
        started(&Output {
            status: ExitStatus::Code(code),
            stdout: b"its words\n".to_vec(),
            stderr: Vec::new(),
            truncated: false,
        })
    };
    let words = "its words".to_owned();
    assert_eq!(ended(0).unwrap().as_ref(), Some(&words));
    for (code, expected) in [
        (3, CodexError::Settings(words.clone())),
        (4, CodexError::Service(words)),
    ] {
        assert!(matches!(ended(code), Err(InstanceError::Codex(error)) if error == expected));
    }
    let is_missing = |error| matches!(error, InstanceError::Codex(CodexError::NotInstalled(_)));
    assert!(ended(5).is_err_and(is_missing));
    assert!(matches!(
        ended(127),
        Err(InstanceError::GuestCommand { .. })
    ));
}
