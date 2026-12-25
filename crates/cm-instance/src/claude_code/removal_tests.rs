//! `remove.sh` run for real with the host's `sh`, against a scratch root.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::{self, JoinHandle};

use cm_guest::ExitStatus;

use super::removal::{not_removed, script};
use crate::error::InstanceError;
use crate::store::UserRecord;

const SET_UP: &str = "var/lib/cm/provisioned";
const SET_UP_WITHOUT: &str = "var/lib/cm/provisioned-without-claude";
/// The rest is in the home folder.
const LAUNCHER: &str = ".local/bin/claude";
const RELEASES: &str = ".local/share/claude";
const PROGRAMS: [&str; 2] = [
    ".local/share/claude/versions/2.1.325",
    ".local/share/claude/versions/2.1.330",
];
const CONVERSATIONS: &str = ".claude/projects";
/// What Claude Code and Claude Desktop keep.
const RECORDS: [&str; 9] = [
    ".claude/.credentials.json",
    ".claude/CLAUDE.md",
    ".claude/projects/-home-zoe-app/session.jsonl",
    ".claude-desktop/.credentials.json",
    ".claude.json",
    ".claude.json.backup",
    ".config/Claude/Cookies",
    ".config/Claude/claude-code/2.1.330/claude",
    ".config/Claude-3p/logs/main.log",
];
const RECORD_FOLDERS: [&str; 4] = [
    ".claude",
    ".claude-desktop",
    ".config/Claude",
    ".config/Claude-3p",
];
const OTHERS: [&str; 8] = [
    ".claude-own/notes",
    ".codex/auth.json",
    ".config/google-chrome/Cookies",
    ".local/bin/codex",
    ".local/share/claude-notes/one",
    "project/.claude/settings.json",
    "project/.claude.json",
    "project/CLAUDE.md",
];
/// Names with all that a shell can stumble over.
const ROOT: &str = r"it's a \ [root] *";
const HOME: &str = "home/zoe's [own] *";

/// As in a power cut, everything ends at step `$CM_TEST_CUT`; each thing `rm` deletes is a step.
const STAND_IN: &str = r#"#!/bin/sh
step() {
    [ "$CM_TEST_CUT" != 0 ] || return 0
    steps=0
    [ ! -f "$CM_TEST_STEPS" ] || read -r steps <"$CM_TEST_STEPS"
    steps=$((steps + 1))
    echo "$steps" >"$CM_TEST_STEPS"
    [ "$steps" != "$CM_TEST_CUT" ] || kill -KILL 0
}
case "${0##*/}" in
rm)
    [ "$CM_TEST_CUT" != 0 ] || exec /bin/rm "$@"
    for path in "$@"; do
        [ -e "$path" ] || [ -L "$path" ] || continue
        find "$path" -depth | while IFS= read -r each; do
            step
            if [ -d "$each" ] && [ ! -L "$each" ]; then
                /bin/rmdir "$each"
            else
                /bin/rm -f "$each"
            fi
        done
    done
    ;;
mv | rmdir)
    step
    exec "/bin/${0##*/}" "$@"
    ;;
sleep) exec /bin/sleep 0.02 ;;
esac
"#;

/// All there is in a folder: the mode, and the content but for folders.
type Contents = BTreeMap<PathBuf, (u32, Vec<u8>)>;

fn contents(folder: &Path) -> Contents {
    let mut found = Contents::new();
    let mut left = vec![folder.to_path_buf()];
    while let Some(path) = left.pop() {
        let metadata = path.symlink_metadata().unwrap();
        let content = if metadata.is_dir() {
            let entries = fs::read_dir(&path).unwrap();
            left.extend(entries.map(|entry| entry.unwrap().path()));
            Vec::new()
        } else if metadata.is_symlink() {
            let target = fs::read_link(&path).unwrap().into_os_string();
            target.into_encoded_bytes()
        } else {
            fs::read(&path).unwrap()
        };
        found.insert(path, (metadata.mode(), content));
    }
    found
}

/// What the script is asked for.
#[derive(Debug, Clone, Copy)]
struct Asked {
    only_ends: bool,
    deletes_records: bool,
}

const REMOVE: Asked = Asked {
    only_ends: false,
    deletes_records: false,
};
const REMOVE_ALL: Asked = Asked {
    only_ends: false,
    deletes_records: true,
};
const END: Asked = Asked {
    only_ends: true,
    ..REMOVE
};
/// Before everything is removed.
const END_ALL: Asked = Asked {
    only_ends: true,
    ..REMOVE_ALL
};

struct Linux {
    directory: tempfile::TempDir,
    /// Without links on the way, as in Linux.
    root: PathBuf,
}

impl Linux {
    fn empty() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for name in ["rm", "mv", "rmdir", "sleep"] {
            let path = bin.join(name);
            fs::write(&path, STAND_IN).unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
        }
        let root = directory.path().canonicalize().unwrap().join(ROOT);
        fs::create_dir_all(root.join(HOME)).unwrap();
        Self { directory, root }
    }

    fn with_claude() -> Self {
        let linux = Self::empty();
        write(&linux.root.join(SET_UP), "2026-12-24T00:00:00Z\n");
        for path in PROGRAMS.iter().chain(&RECORDS).chain(&OTHERS) {
            write(&linux.home(path), path);
        }
        symlink(linux.home(PROGRAMS[1]), linux.home(LAUNCHER)).unwrap();
        linux.mount(".claude-own");
        linux
    }

    fn home(&self, path: &str) -> PathBuf {
        self.root.join(HOME).join(path)
    }

    /// The kernel's list has something mounted at `path` in the home folder, and nothing else.
    fn mount(&self, path: &str) {
        let place = self.home(path).to_str().unwrap().to_owned();
        let place = place.replace('\\', r"\134").replace(' ', r"\040");
        let line = format!("36 31 0:54 / {place} rw,relatime shared:221 - virtiofs cm rw\n");
        write(&self.root.join("proc/self/mountinfo"), &line);
    }

    fn user(&self) -> UserRecord {
        let owner = self.root.metadata().unwrap();
        UserRecord {
            name: "zoe".into(),
            uid: owner.uid(),
            gid: owner.gid(),
            home: self.root.join(HOME).to_str().unwrap().into(),
        }
    }

    /// The way the app does it, with the script on standard input. It ends at step `cut`.
    fn run(&self, user: &UserRecord, asked: Asked, cut: usize) -> Output {
        let steps = self.directory.path().join("steps");
        let _ = fs::remove_file(&steps);
        let bin = self.directory.path().join("bin");
        let mut command = Command::new("/bin/sh");
        command
            .arg("-s")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("CM_TEST_STEPS", steps)
            .env("CM_TEST_CUT", cut.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        let root = self.root.to_str().unwrap();
        let script = script(root, user, asked.only_ends, asked.deletes_records);
        let mut input = child.stdin.take().unwrap();
        input.write_all(script.as_bytes()).unwrap();
        drop(input);
        child.wait_with_output().unwrap()
    }

    #[track_caller]
    fn succeeds(&self, asked: Asked) {
        let output = self.run(&self.user(), asked, 0);
        let is_silent = output.stdout.is_empty() && output.stderr.is_empty();
        assert!(output.status.success() && is_silent, "{output:?}");
    }

    /// What a removal leaves of `before`.
    fn left_of(&self, before: &Contents, deletes_records: bool) -> Contents {
        let mut gone = vec![self.home(LAUNCHER), self.home(RELEASES)];
        if deletes_records {
            let records = RECORDS.iter().chain(&RECORD_FOLDERS);
            gone.extend(records.map(|path| self.home(path)));
        }
        let mut left = before.clone();
        left.retain(|path, _| !gone.iter().any(|gone| path.starts_with(gone)));
        if let Some(record) = left.remove(&self.root.join(SET_UP)) {
            left.insert(self.root.join(SET_UP_WITHOUT), record);
        }
        left
    }

    /// Something runs from `path`, in a Linux whose root is `root`.
    fn program(&self, path: &Path, root: &Path, setup: &str) -> Program {
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!("{setup} echo ready; exec cat"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut String::new()).unwrap();
        let process = self.root.join(format!("proc/{}", child.id()));
        fs::create_dir_all(&process).unwrap();
        symlink(path, process.join("exe")).unwrap();
        symlink(root, process.join("root")).unwrap();
        // Its number stays taken until `signal` asks, so nothing else can get the signals.
        let end = thread::spawn(move || {
            io::copy(&mut output, &mut io::sink()).unwrap();
            fs::remove_dir_all(process).unwrap();
        });
        Program { child, end }
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Runs until its input ends.
struct Program {
    child: Child,
    end: JoinHandle<()>,
}

impl Program {
    /// The signal that ended it; none if it still ran.
    fn signal(mut self) -> Option<i32> {
        drop(self.child.stdin.take());
        self.end.join().unwrap();
        self.child.wait().unwrap().signal()
    }
}

#[test]
fn claude_code_goes_and_everything_else_stays() {
    let linux = Linux::with_claude();
    let before = contents(&linux.root);
    // Twice: the second finds nothing left to do.
    for _ in 0..2 {
        linux.succeeds(REMOVE);
        assert_eq!(contents(&linux.root), linux.left_of(&before, false));
    }
    linux.succeeds(REMOVE_ALL);
    assert_eq!(contents(&linux.root), linux.left_of(&before, true));
}

#[test]
fn asked_to_end_what_runs_it_changes_nothing() {
    let linux = Linux::with_claude();
    // This computer's conversations are still there then.
    linux.mount(CONVERSATIONS);
    let before = contents(&linux.root);
    for asked in [END, END_ALL] {
        linux.succeeds(asked);
        assert_eq!(contents(&linux.root), before);
    }
}

#[test]
fn a_claude_of_the_persons_own_stays() {
    let linux = Linux::with_claude();
    let launcher = linux.home(LAUNCHER);
    fs::remove_file(&launcher).unwrap();
    write(&launcher, "#!/bin/sh\n");
    linux.succeeds(REMOVE);
    assert_eq!(fs::read(&launcher).unwrap(), b"#!/bin/sh\n");

    fs::remove_file(&launcher).unwrap();
    symlink("../lib/node_modules/claude/cli.js", &launcher).unwrap();
    linux.succeeds(REMOVE);
    assert!(launcher.is_symlink());
}

#[test]
fn of_a_link_only_the_link_goes() {
    let linux = Linux::with_claude();
    let elsewhere = linux.root.join("disk");
    fs::rename(linux.home(RELEASES), &elsewhere).unwrap();
    symlink(&elsewhere, linux.home(RELEASES)).unwrap();
    let before = contents(&elsewhere);
    linux.succeeds(REMOVE);
    assert!(linux.home(RELEASES).symlink_metadata().is_err());
    assert_eq!(contents(&elsewhere), before);
}

#[test]
fn a_linux_without_claude_code_is_fine() {
    let linux = Linux::empty();
    let before = contents(&linux.root);
    for asked in [END_ALL, REMOVE, REMOVE_ALL] {
        linux.succeeds(asked);
        assert_eq!(contents(&linux.root), before);
    }
}

#[test]
fn what_may_be_somebody_elses_is_refused_before_anything_goes() {
    let linux = Linux::with_claude();
    let user = linux.user();
    let is_refused = |user: &UserRecord, asked: Asked, status: i32| {
        let before = contents(&linux.root);
        let output = linux.run(user, asked, 0);
        assert_eq!(output.status.code(), Some(status), "{user:?} {asked:?}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.starts_with("will not "), "{said}");
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(!said.contains("zoe") && !said.contains("disk"), "{said}");
        assert_eq!(contents(&linux.root), before);
    };
    for home in ["", "/", "//", "/usr/..", "home/zoe"] {
        let user = UserRecord {
            home: home.into(),
            ..user.clone()
        };
        is_refused(&user, END, 1);
    }
    let other = UserRecord {
        uid: user.uid + 1,
        ..user.clone()
    };
    is_refused(&other, END, 1);
    linux.mount(PROGRAMS[0]);
    is_refused(&user, END, 1);

    // This computer's conversations would go with the rest.
    linux.mount(CONVERSATIONS);
    is_refused(&user, REMOVE_ALL, 3);
    linux.mount(".claude-own");
    for folder in RECORD_FOLDERS {
        let folder = linux.home(folder);
        let elsewhere = linux.root.join("disk");
        fs::rename(&folder, &elsewhere).unwrap();
        symlink(&elsewhere, &folder).unwrap();
        for asked in [END_ALL, REMOVE_ALL] {
            is_refused(&user, asked, 3);
        }
        // What stays may be wherever the person wants it.
        linux.succeeds(END);
        fs::remove_file(&folder).unwrap();
        fs::rename(&elsewhere, &folder).unwrap();
    }
}

#[test]
fn what_cannot_be_deleted_is_told_without_its_name() {
    let linux = Linux::with_claude();
    let folder = linux.home(".claude/projects/-home-zoe-app");
    fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
    let output = linux.run(&linux.user(), REMOVE_ALL, 0);
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    if output.status.success() {
        // As root nothing is kept from it.
        return;
    }
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stderr).unwrap();
    assert_eq!(said, "cannot delete all of ~/.claude: Permission denied\n");
    linux.succeeds(REMOVE_ALL);
    assert!(!linux.home(".claude").exists());
}

#[test]
fn a_run_cut_off_anywhere_is_finished_by_the_next() {
    for cut in 1.. {
        let linux = Linux::with_claude();
        let before = contents(&linux.root);
        let output = linux.run(&linux.user(), REMOVE_ALL, cut);
        if output.status.success() {
            assert!(cut > 8, "there are more steps than {cut}");
            break;
        }
        let is_whole = linux.home(LAUNCHER).exists()
            && PROGRAMS.iter().all(|program| linux.home(program).exists());
        // The next start takes a Claude Code that is recorded for whole.
        assert!(is_whole || !linux.root.join(SET_UP).exists());
        linux.succeeds(REMOVE_ALL);
        assert_eq!(contents(&linux.root), linux.left_of(&before, true));
    }
}

#[test]
fn what_still_runs_of_it_is_ended_and_nothing_else() {
    for asked in [END, REMOVE] {
        let linux = Linux::with_claude();
        let claude = linux.home(PROGRAMS[0]);
        let deleted = PathBuf::from(format!("{} (deleted)", claude.display()));
        let desktop = linux.root.join("usr/lib/claude-desktop/claude-desktop");
        let ours = [
            linux.program(&claude, &linux.root, ""),
            linux.program(&desktop, &linux.root, ""),
            linux.program(&linux.home(RECORDS[7]), &linux.root, ""),
        ];
        let stubborn = linux.program(&deleted, &linux.root, "trap '' TERM;");
        let others = [
            linux.program(&linux.home(OTHERS[3]), &linux.root, ""),
            linux.program(Path::new("/usr/bin/node"), &linux.root, ""),
            // In a container, that is its own.
            linux.program(&claude, Path::new("/"), ""),
        ];
        linux.succeeds(asked);
        assert_eq!(ours.map(Program::signal), [Some(15); 3]);
        assert_eq!(stubborn.signal(), Some(9));
        assert_eq!(others.map(Program::signal), [None; 3]);
    }
}

#[test]
fn a_failure_says_the_last_line_and_whether_a_link_is_why() {
    for (status, said, expected) in [
        (ExitStatus::Code(3), "one\ntwo\n\n", (true, "two")),
        (ExitStatus::Code(1), "rm: no\n", (false, "rm: no")),
        (ExitStatus::Lost, "", (false, "the removal was cut off")),
    ] {
        let InstanceError::ClaudeNotRemoved { is_linked, reason } = not_removed(&status, said)
        else {
            panic!("{status:?} is another failure");
        };
        assert_eq!((is_linked, reason.as_str()), expected);
    }
}
