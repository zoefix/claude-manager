//! Takes the account's Codex out of Linux again (`remove.sh`): the service, what we put beside
//! it and OpenAI's package. The person's `~/.codex` stays unless they want that gone as well, so
//! their conversations are back once the account has a Codex again.

use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};

use crate::error::{InstanceError, Result, excerpt};
use crate::store::UserRecord;

/// Far more than a service and programs that do not want to end can take.
const TIMEOUT: Duration = Duration::from_secs(120);
/// How the script ends when `~/.codex`, which is to go too, leads to another folder.
const LINKED: ExitStatus = ExitStatus::Code(3);

pub(super) async fn remove(
    client: &GuestClient,
    user: &UserRecord,
    deletes_records: bool,
) -> Result<()> {
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::sudo()
    };
    let output = client
        .run(&script("", user, deletes_records), options)
        .await?;
    if output.status.is_success() {
        return Ok(());
    }
    Err(not_removed(&output.status, &output.stderr_text()))
}

/// The script's reason is the last it said.
fn not_removed(status: &ExitStatus, said: &str) -> InstanceError {
    let reason = said.lines().rfind(|line| !line.trim().is_empty());
    InstanceError::CodexNotRemoved {
        is_linked: *status == LINKED,
        reason: excerpt(reason.unwrap_or("the removal was cut off")),
    }
}

fn script(root: &str, user: &UserRecord, deletes_records: bool) -> String {
    let uid = user.uid.to_string();
    let variables = [
        ("root", root),
        ("uid", uid.as_str()),
        ("home", user.home.as_str()),
        ("deletes_records", if deletes_records { "yes" } else { "" }),
    ];
    let body = concat!(include_str!("common.sh"), include_str!("remove.sh"));
    super::script("remove", &variables, body)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs::{self, Permissions};
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Output, Stdio};
    use std::thread::{self, JoinHandle};

    use super::*;

    /// Ours. The first two are what starts the program.
    const FILES: [&str; 10] = [
        "etc/systemd/system/cm-codex.service",
        "usr/local/bin/codex",
        "usr/local/libexec/cm/codex-serve",
        "usr/local/libexec/cm/codex-service",
        "usr/local/libexec/cm/codex-renew",
        "usr/local/libexec/cm/codex-busy",
        "etc/codex/config.toml",
        "etc/codex/requirements.toml",
        "usr/local/libexec/cm/codex-settings",
        "etc/cm/codex-servers.json",
    ];
    const RELEASES: &str = "usr/local/lib/cm/codex";
    const RELEASE: [&str; 3] = ["bin/codex", "bin/codex-exec-server", "codex-package.json"];
    /// Not ours, but beside it: also what people unpack themselves, and their notes.
    const OTHERS: [&str; 11] = [
        "etc/cm/builds.json",
        "etc/systemd/system/own.service",
        "opt/codex/0.179.0/bin/codex",
        "opt/codex/0.179.0/codex-package.json",
        "opt/codex/notes.md",
        "usr/local/bin/claude",
        "usr/local/lib/codex/0.179.0/bin/codex",
        "usr/local/lib/codex/0.179.0/codex-package.json",
        "usr/local/lib/codex/notes.md",
        "usr/local/lib/cmake/codex",
        "usr/local/libexec/cm/session",
    ];
    const IN_HOME: [&str; 5] = [
        ".codex/auth.json",
        ".codex/sessions/2026/12/rollout.jsonl",
        ".codex/worktrees/1/app/main.rs",
        ".codex-own/notes",
        "project/.codex/config.toml",
    ];
    const WORKTREES: &str = ".codex/worktrees";
    /// Names with all that a shell can stumble over.
    const ROOT: &str = r"it's a \ [root] *";
    const HOME: &str = "home/zoe's [own] *";
    const STOPPED: &str = "stop cm-codex.service\nreset-failed cm-codex.service\n";

    /// Stands in for what the script calls. `systemctl` notes what it is told. As in a power
    /// cut, everything ends at step `$CM_TEST_CUT`; each thing `rm` deletes is a step.
    const STAND_IN: &str = r#"#!/bin/sh
step() {
    [ "$CM_TEST_CUT" != 0 ] || return 0
    steps=0
    [ ! -f "$CM_TEST_LOG.steps" ] || read -r steps <"$CM_TEST_LOG.steps"
    steps=$((steps + 1))
    echo "$steps" >"$CM_TEST_LOG.steps"
    [ "$steps" != "$CM_TEST_CUT" ] || kill -KILL 0
}
case "${0##*/}" in
systemctl)
    step
    echo "$*" >>"$CM_TEST_LOG"
    ;;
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
rmdir)
    step
    exec /bin/rmdir "$@"
    ;;
sleep) exec /bin/sleep 0.02 ;;
esac
"#;

    /// All there is in a folder: the mode and, but for folders, the time and the content.
    type Contents = BTreeMap<PathBuf, (u32, i64, Vec<u8>)>;

    fn contents(folder: &Path) -> Contents {
        let mut found = Contents::new();
        let mut left = vec![folder.to_path_buf()];
        while let Some(path) = left.pop() {
            let metadata = path.symlink_metadata().unwrap();
            let (time, content) = if metadata.is_dir() {
                let entries = fs::read_dir(&path).unwrap();
                left.extend(entries.map(|entry| entry.unwrap().path()));
                (0, Vec::new())
            } else if metadata.is_symlink() {
                let target = fs::read_link(&path).unwrap().into_os_string();
                (metadata.mtime_nsec(), target.into_encoded_bytes())
            } else {
                (metadata.mtime_nsec(), fs::read(&path).unwrap())
            };
            found.insert(path, (metadata.mode(), time, content));
        }
        found
    }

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
            for name in ["systemctl", "rm", "rmdir", "sleep"] {
                let path = bin.join(name);
                fs::write(&path, STAND_IN).unwrap();
                fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
            }
            let root = directory.path().canonicalize().unwrap().join(ROOT);
            fs::create_dir(&root).unwrap();
            Self { directory, root }
        }

        fn with_codex() -> Self {
            let linux = Self::empty();
            for path in FILES {
                linux.write(path, "# Written by Claude Manager at every start\n");
            }
            for name in RELEASE {
                linux.write(&format!("{RELEASES}/0.180.0/{name}"), "official");
            }
            let part = ".download/58393b77b5b9/piece-0001.part";
            linux.write(&format!("{RELEASES}/{part}"), "half");
            symlink("0.180.0", linux.releases().join("current")).unwrap();
            for path in OTHERS {
                linux.write(path, path);
            }
            for name in IN_HOME {
                linux.write(&format!("{HOME}/{name}"), name);
            }
            symlink("/tmp/gone", linux.home().join(".codex/server.sock")).unwrap();
            linux.mount(".codex-own");
            linux
        }

        fn home(&self) -> PathBuf {
            self.root.join(HOME)
        }

        fn releases(&self) -> PathBuf {
            self.root.join(RELEASES)
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        /// The kernel's list has something mounted at `name` in the home folder.
        fn mount(&self, name: &str) {
            self.mount_at(&self.home().join(name));
        }

        fn mount_at(&self, place: &Path) {
            let place = place.to_str().unwrap();
            let place = place.replace('\\', r"\134").replace(' ', r"\040");
            let line = format!("36 31 0:54 / {place} rw,relatime shared:221 - virtiofs cm rw\n");
            self.write("proc/self/mountinfo", &line);
        }

        fn user(&self) -> UserRecord {
            let owner = self.root.metadata().unwrap();
            UserRecord {
                name: "zoe".into(),
                uid: owner.uid(),
                gid: owner.gid(),
                home: self.home().to_str().unwrap().into(),
            }
        }

        fn log(&self) -> PathBuf {
            self.directory.path().join("log")
        }

        fn told_systemd(&self) -> String {
            fs::read_to_string(self.log()).unwrap_or_default()
        }

        /// The way the app does it, with the script on standard input. It ends at step `cut`.
        fn run(&self, user: &UserRecord, deletes_records: bool, cut: usize) -> Output {
            let _ = fs::remove_file(self.log());
            let bin = self.directory.path().join("bin");
            let mut command = Command::new("/bin/sh");
            command
                .arg("-s")
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("CM_TEST_LOG", self.log())
                .env("CM_TEST_CUT", cut.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0);
            let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
            let script = script(self.root.to_str().unwrap(), user, deletes_records);
            let mut input = child.stdin.take().unwrap();
            input.write_all(script.as_bytes()).unwrap();
            drop(input);
            child.wait_with_output().unwrap()
        }

        #[track_caller]
        fn remove(&self, deletes_records: bool) {
            let output = self.run(&self.user(), deletes_records, 0);
            let is_silent = output.stdout.is_empty() && output.stderr.is_empty();
            assert!(output.status.success() && is_silent, "{output:?}");
        }

        /// What a removal leaves of `before`.
        fn left_of(&self, before: &Contents, deletes_records: bool) -> Contents {
            let mut gone: Vec<_> = FILES.iter().map(|path| self.root.join(path)).collect();
            gone.extend(["etc/codex", "usr/local/lib/cm"].map(|path| self.root.join(path)));
            if deletes_records {
                gone.push(self.home().join(".codex"));
            }
            let kept = self.home().join(WORKTREES);
            let mut left = before.clone();
            left.retain(|path, _| {
                let is_kept = path.starts_with(&kept) || kept.starts_with(path);
                is_kept || !gone.iter().any(|gone| path.starts_with(gone))
            });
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
    fn ours_goes_and_everything_else_stays() {
        let linux = Linux::with_codex();
        let before = contents(&linux.root);
        linux.remove(false);
        assert_eq!(contents(&linux.root), linux.left_of(&before, false));
        let told = format!("{STOPPED}daemon-reload\n{STOPPED}");
        assert_eq!(linux.told_systemd(), told);

        linux.remove(false);
        assert_eq!(contents(&linux.root), linux.left_of(&before, false));
        assert_eq!(linux.told_systemd(), STOPPED.repeat(2));

        linux.remove(true);
        assert_eq!(contents(&linux.root), linux.left_of(&before, true));
    }

    #[test]
    fn what_the_person_put_there_stays() {
        let linux = Linux::with_codex();
        let theirs = ["usr/local/bin/codex", "etc/codex/other.toml"];
        for path in theirs {
            linux.write(path, "theirs");
        }
        linux.remove(false);
        for path in theirs {
            assert_eq!(fs::read(linux.root.join(path)).unwrap(), b"theirs");
        }
        assert!(!linux.root.join("etc/codex/config.toml").exists());
    }

    #[test]
    fn settings_from_before_are_back() {
        let linux = Linux::with_codex();
        let [settings, requirements] = [FILES[6], FILES[7]].map(|path| linux.root.join(path));
        let earlier = |path: &str| format!("{path}.before-claude-manager");
        linux.write(&earlier(FILES[6]), "theirs");
        symlink("/tmp/gone", linux.root.join(earlier(FILES[7]))).unwrap();
        linux.remove(false);
        assert_eq!(fs::read(&settings).unwrap(), b"theirs");
        assert_eq!(
            fs::read_link(&requirements).unwrap(),
            Path::new("/tmp/gone")
        );
        assert_eq!(
            fs::read_dir(linux.root.join("etc/codex")).unwrap().count(),
            2
        );
        // The next one leaves them alone.
        linux.remove(false);
        assert_eq!(fs::read(&settings).unwrap(), b"theirs");
    }

    #[test]
    fn only_worktrees_with_files_in_them_outlive_the_records() {
        let linux = Linux::with_codex();
        let worktrees = linux.home().join(WORKTREES);
        let before = contents(&worktrees);
        linux.remove(true);
        assert_eq!(contents(&worktrees), before);
        let records = linux.home().join(".codex");
        assert_eq!(fs::read_dir(&records).unwrap().count(), 1);

        fs::remove_file(worktrees.join("1/app/main.rs")).unwrap();
        linux.remove(true);
        assert!(!records.exists());
    }

    #[test]
    fn of_a_link_only_the_link_goes() {
        let linux = Linux::with_codex();
        let elsewhere = linux.root.join("disk");
        fs::rename(linux.releases(), &elsewhere).unwrap();
        symlink(&elsewhere, linux.releases()).unwrap();
        let before = contents(&elsewhere);
        linux.remove(false);
        assert!(linux.releases().symlink_metadata().is_err());
        assert_eq!(contents(&elsewhere), before);
    }

    #[test]
    fn a_folder_of_ours_that_has_something_else_stays() {
        let linux = Linux::with_codex();
        linux.write("usr/local/lib/cm/other", "ours too");
        linux.remove(false);
        assert!(!linux.releases().exists());
        assert!(linux.root.join("usr/local/lib/cm/other").exists());
    }

    #[test]
    fn a_linux_without_codex_is_fine() {
        let linux = Linux::empty();
        for deletes_records in [false, true] {
            linux.remove(deletes_records);
            assert_eq!(linux.told_systemd(), STOPPED.repeat(2));
        }
        assert_eq!(contents(&linux.root).len(), 1);
    }

    #[test]
    fn what_may_be_somebody_elses_is_refused_before_anything_goes() {
        let linux = Linux::with_codex();
        let user = linux.user();
        let is_refused = |user: &UserRecord, deletes_records: bool, status: i32, what: &str| {
            let before = contents(&linux.root);
            let output = linux.run(user, deletes_records, 0);
            assert_eq!(output.status.code(), Some(status), "{user:?}");
            let said = String::from_utf8(output.stderr).unwrap();
            assert!(
                said.starts_with(&format!("will not delete {what}: ")),
                "{said}"
            );
            assert_eq!(said.lines().count(), 1, "{said}");
            assert!(!said.contains("zoe") && !said.contains("disk"), "{said}");
            assert_eq!(linux.told_systemd(), "");
            assert_eq!(contents(&linux.root), before);
        };
        let records = "~/.codex";
        for home in ["", "/", "//", "/usr/..", "home/zoe"] {
            let user = UserRecord {
                home: home.into(),
                ..user.clone()
            };
            is_refused(&user, true, 1, records);
        }
        let other = UserRecord {
            uid: user.uid + 1,
            ..user.clone()
        };
        is_refused(&other, true, 1, records);
        linux.mount(".codex/sessions");
        is_refused(&user, true, 3, records);
        linux.mount(".codex-own");

        for place in [linux.releases(), linux.releases().join("0.180.0")] {
            linux.mount_at(&place);
            for deletes_records in [false, true] {
                is_refused(&user, deletes_records, 1, &format!("/{RELEASES}"));
            }
        }
        linux.mount(".codex-own");

        // All of it would still be there.
        let elsewhere = linux.root.join("disk");
        fs::rename(linux.home().join(".codex"), &elsewhere).unwrap();
        symlink(&elsewhere, linux.home().join(".codex")).unwrap();
        is_refused(&user, true, 3, records);
        linux.remove(false);
        fs::remove_dir_all(&elsewhere).unwrap();
        linux.remove(true);
        assert!(linux.home().join(".codex").symlink_metadata().is_err());
    }

    #[test]
    fn what_cannot_be_deleted_is_told_without_its_name() {
        let linux = Linux::with_codex();
        let folder = linux.home().join(".codex/sessions/2026/12");
        fs::set_permissions(&folder, Permissions::from_mode(0o500)).unwrap();
        let output = linux.run(&linux.user(), true, 0);
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        if output.status.success() {
            // As root nothing is kept from it.
            return;
        }
        assert_eq!(output.status.code(), Some(1));
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(said, "cannot delete all of ~/.codex: Permission denied\n");
        linux.remove(true);
        assert!(!linux.home().join(".codex/sessions").exists());
    }

    #[test]
    fn a_run_cut_off_anywhere_is_finished_by_the_next() {
        for cut in 1.. {
            let linux = Linux::with_codex();
            let before = contents(&linux.root);
            if linux.run(&linux.user(), true, cut).status.success() {
                assert!(cut > 20, "there are more steps than {cut}");
                break;
            }
            let has = |path: &str| linux.root.join(path).exists();
            let is_whole = RELEASE
                .iter()
                .all(|name| has(&format!("{RELEASES}/0.180.0/{name}")));
            let is_started = has(FILES[0]) || has(FILES[1]);
            assert!(!is_started || (is_whole && has(&format!("{RELEASES}/current"))));
            // The installation takes one with its program for a whole one.
            assert!(is_whole || !has(&format!("{RELEASES}/0.180.0/bin/codex")));
            linux.remove(true);
            assert_eq!(contents(&linux.root), linux.left_of(&before, true));
        }
    }

    #[test]
    fn what_still_runs_from_there_is_ended_and_nothing_else() {
        let linux = Linux::with_codex();
        let codex = linux.releases().join("0.180.0/bin/codex");
        let deleted = PathBuf::from(format!("{} (deleted)", codex.display()));
        let copy = linux.home().join(".codex/packages/app-server-daemon/codex");
        let terminal = linux.program(&codex, &linux.root, "");
        let stubborn = linux.program(&deleted, &linux.root, "trap '' TERM;");
        let others = [
            linux.program(&linux.root.join(OTHERS[1]), &linux.root, ""),
            linux.program(&copy, &linux.root, ""),
            // In a container, that is its own.
            linux.program(&codex, Path::new("/"), ""),
        ];
        linux.remove(false);
        assert_eq!(terminal.signal(), Some(15));
        assert_eq!(stubborn.signal(), Some(9));
        assert_eq!(others.map(Program::signal), [None; 3]);

        let server = linux.program(&copy, &linux.root, "");
        linux.remove(true);
        assert_eq!(server.signal(), Some(15));
    }

    #[test]
    fn a_failure_says_the_last_line_and_whether_a_link_is_why() {
        for (status, said, expected) in [
            (LINKED, "one\ntwo\n\n", (true, "two")),
            (ExitStatus::Code(1), "rm: no\n", (false, "rm: no")),
            (ExitStatus::Lost, "", (false, "the removal was cut off")),
        ] {
            let InstanceError::CodexNotRemoved { is_linked, reason } = not_removed(&status, said)
            else {
                panic!("{status:?} is another failure");
            };
            assert_eq!((is_linked, reason.as_str()), expected);
        }
    }

    #[test]
    fn the_script_is_told_whose_codex_goes() {
        let user = UserRecord {
            name: "zoe".into(),
            uid: 1000,
            gid: 1000,
            home: "/home/zoe".into(),
        };
        let head = "# cm-codex: remove\nroot=''\nuid='1000'\nhome='/home/zoe'\ndeletes_records=";
        assert!(script("", &user, true).starts_with(&format!("{head}'yes'\n")));
        assert!(script("", &user, false).starts_with(&format!("{head}''\n")));
    }
}
