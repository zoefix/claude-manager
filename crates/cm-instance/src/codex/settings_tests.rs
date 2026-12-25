//! `codex-settings` as `/bin/sh` runs it, in a folder that stands for Linux, and the part of it
//! that reads the person's settings.
#![allow(clippy::unwrap_used)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{Duration, Instant};

use super::settings;
use crate::store::UserRecord;

const HOME: &str = "/home/zoe";
const FILE: &str = "/etc/codex/config.toml";
const LIST: &str = "/etc/cm/codex-servers.json";
const PROGRAM: &str = "/usr/local/libexec/cm/codex-settings";
const BUSY: &str = "/usr/local/libexec/cm/codex-busy";
const DEFAULTS: &str = r#"# Written by Claude Manager at every start; changes are overwritten. Your own settings belong in ~/.codex/config.toml.
check_for_update_on_startup = false
# Only read where there is no AGENTS.md.
project_doc_fallback_filenames = ["CLAUDE.md"]
# Claude Code reads them whole, and Codex would stop after 32 KiB.
project_doc_max_bytes = 262144

[tools.update_plan]
enabled = true
"#;
const NOTES: &str = "\n[mcp_servers.\"it's $HOME\"]\ncommand = \"notes\"\n";

/// What a Mac has not, or what answers as the test wants: with the files next to `bin`.
const STAND_INS: [(&str, &str); 4] = [
    ("flock", "[ ! -e locked ]"),
    // Also over what is the environment of the account's user in Linux.
    ("setpriv", "shift 7\nexec \"$@\""),
    ("timeout", "shift 3\nexec \"$@\""),
    // It has the place to wait in (8), and not the lock (9).
    (
        "python3",
        "(: >&8) 2>/dev/null && ! (: >&9) 2>/dev/null || exit 1\ncat \"$6\" >lately 2>/dev/null\ncat >given\n[ ! -e broken ] && cat found",
    ),
];

struct Linux {
    folder: tempfile::TempDir,
}

impl Linux {
    fn new() -> Self {
        let linux = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        for (name, text) in STAND_INS {
            let text = format!("cd \"${{0%/*}}/..\"\n{text}");
            write_program(&linux.beside("bin").join(name), &text);
        }
        write(&linux.beside("found"), "");
        let owner = linux.folder.path().metadata().unwrap();
        let user = UserRecord {
            name: "zoe".into(),
            uid: owner.uid(),
            gid: owner.gid(),
            home: HOME.into(),
        };
        let root = linux.beside("root");
        write(
            &linux.path(PROGRAM),
            &settings::program(root.to_str().unwrap(), &user),
        );
        fs::create_dir_all(linux.path("/run")).unwrap();
        let log = format!("echo \"$*\" >>{}", linux.beside("log").display());
        write_program(&linux.path(BUSY), &log);
        linux
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn path(&self, path: &str) -> PathBuf {
        self.beside("root").join(path.trim_start_matches('/'))
    }

    fn run(&self) -> process::Output {
        self.run_with(&[])
    }

    fn run_with(&self, words: &[&str]) -> process::Output {
        let path = format!("{}:/usr/bin:/bin", self.beside("bin").display());
        let mut command = Command::new("/bin/sh");
        command
            .arg(self.path(PROGRAM))
            .args(words)
            .env("PATH", path);
        cm_platform::std_child_output(&mut command).unwrap()
    }

    /// The settings it makes, and the mode of the file.
    fn make(&self) -> (String, u32) {
        let output = self.run();
        assert!(output.status.success(), "{output:?}");
        let file = self.path(FILE);
        let mode = file.metadata().unwrap().permissions().mode() & 0o7777;
        (fs::read_to_string(file).unwrap(), mode)
    }

    /// What the service was told, once it was told something: that happens on the side.
    fn told(&self) -> String {
        let log = self.beside("log");
        let since = Instant::now();
        loop {
            let told = fs::read_to_string(&log).unwrap_or_default();
            if told.ends_with('\n') || since.elapsed() > Duration::from_secs(20) {
                let _ = fs::remove_file(&log);
                return told;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn reload(&self) -> String {
        let socket = ".codex/app-server-control/app-server-control.sock";
        format!("{} reload\n", self.path(HOME).join(socket).display())
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_program(path: &Path, text: &str) {
    write(path, &format!("#!/bin/sh\n{text}\n"));
    fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn linux_gets_the_program_and_the_file_nobody_overrules() {
    let user = UserRecord {
        name: "zoe".into(),
        uid: 501,
        gid: 501,
        home: HOME.into(),
    };
    let [program, requirements]: [_; 2] = settings::files(&user).try_into().unwrap();
    assert_eq!((program.path, program.mode), (PROGRAM, 0o755));
    assert_eq!(
        (requirements.path, requirements.mode),
        ("/etc/codex/requirements.toml", 0o644)
    );
    assert_eq!(
        requirements.content,
        r#"# Written by Claude Manager at every start; changes are overwritten. Your own settings belong in ~/.codex/config.toml.
allowed_approvals_reviewers = ["user"]
allow_remote_control = false

[features]
# Without effect in config.toml.
daemon_updates = false

[hooks]
PreToolUse = [{hooks = [{command = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard bash codex || true", timeout = 10, type = "command"}], matcher = "Bash"}]
SessionStart = [{hooks = [{command = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard session codex || true", timeout = 10, type = "command"}]}]
UserPromptSubmit = [{hooks = [{command = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard prompt codex || true", timeout = 10, type = "command"}]}]
"#
    );
}

#[test]
fn the_defaults_come_first_and_only_what_differs_is_written() {
    let linux = Linux::new();
    assert_eq!(linux.make(), (DEFAULTS.to_owned(), 0o644));
    assert_eq!(linux.told(), linux.reload());
    assert_eq!(fs::read_to_string(linux.beside("given")).unwrap(), "");

    write(&linux.path(LIST), "{\"what\": \"it is given\"}\n");
    write(&linux.beside("found"), NOTES);
    let made = (format!("{DEFAULTS}{NOTES}"), 0o640);
    assert_eq!(linux.make(), made);
    assert_eq!(linux.told(), linux.reload());
    let given = fs::read_to_string(linux.beside("given")).unwrap();
    assert_eq!(given, "{\"what\": \"it is given\"}\n");

    let before = linux.path(FILE).metadata().unwrap();
    assert_eq!(linux.make(), made);
    let after = linux.path(FILE).metadata().unwrap();
    assert_eq!(after.ino(), before.ino());
    assert!(!linux.beside("log").exists());
    let entries = fs::read_dir(linux.path("/etc/codex")).unwrap();
    assert_eq!(entries.count(), 1);
}

/// Most who have the settings made know of no folder, and may do so just before a conversation
/// opens in one.
#[test]
fn where_conversations_were_about_to_open_counts_from_then_on() {
    let linux = Linux::new();
    let opens_in = |words: &[&str]| {
        let output = linux.run_with(words);
        assert!(output.status.success(), "{output:?}");
        fs::read_to_string(linux.beside("lately")).unwrap()
    };
    assert_eq!(opens_in(&[]), "");
    assert_eq!(opens_in(&["/work/it's  $HOME"]), "/work/it's  $HOME\n");
    let both = "/work/.*\n/work/it's  $HOME\n";
    assert_eq!(opens_in(&["/work/.*"]), both);
    for none in [&[] as &[&str], &[""]] {
        assert_eq!(opens_in(none), both);
    }
    assert_eq!(
        opens_in(&["/work/it's  $HOME"]),
        "/work/it's  $HOME\n/work/.*\n"
    );
    for number in 0..20 {
        opens_in(&[&format!("/work/{number}")]);
    }
    let lately = opens_in(&[]);
    assert!(lately.starts_with("/work/19\n/work/18\n"), "{lately}");
    assert_eq!(lately.lines().count(), 16);
}

#[test]
fn without_a_look_at_theirs_what_is_there_stays() {
    let linux = Linux::new();
    write(&linux.beside("found"), NOTES);
    let made = linux.make();
    write(&linux.beside("broken"), "");
    assert_eq!(linux.make(), made);

    // Nothing of ours to keep: Codex starts all the same.
    fs::remove_file(linux.path(FILE)).unwrap();
    assert_eq!(linux.make(), (DEFAULTS.to_owned(), 0o644));
    write(&linux.path(FILE), "theirs = true\n");
    assert_eq!(linux.make(), (DEFAULTS.to_owned(), 0o644));
    let earlier = linux.path(&format!("{FILE}.before-claude-manager"));
    assert_eq!(fs::read_to_string(earlier).unwrap(), "theirs = true\n");
}

#[test]
fn it_never_writes_through_a_link_nor_next_to_another() {
    let linux = Linux::new();
    let elsewhere = linux.beside("elsewhere");
    write(&elsewhere, "theirs = true\n");
    fs::create_dir_all(linux.path("/etc/codex")).unwrap();
    symlink(&elsewhere, linux.path(FILE)).unwrap();
    assert_eq!(linux.make(), (DEFAULTS.to_owned(), 0o644));
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "theirs = true\n");

    write(&linux.beside("found"), NOTES);
    write(&linux.beside("locked"), "");
    let output = linux.run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(fs::read_to_string(linux.path(FILE)).unwrap(), DEFAULTS);
}

#[test]
fn their_settings_keep_their_names() {
    let python = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 11))",
    ]));
    if !python.is_ok_and(|result| result.stdout.starts_with(b"True")) {
        eprintln!("skipped: no Python 3.11 or later");
        return;
    }
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .args(["-I", "-B"])
            .arg(crate_root.join("tests/python/codex_settings_test.py"))
            .arg(crate_root.join("src/codex/settings.py")),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
