//! Puts our files into Linux (`files.sh`), and tells which release of Codex is there.

use std::time::Duration;

use cm_guest::{GuestClient, Output, RunOpts};

use crate::error::{InstanceError, Result, excerpt};

pub(super) const FUNCTIONS: &str = concat!(include_str!("common.sh"), include_str!("files.sh"));
/// By this line `common.sh` knows our own files.
pub(super) const NOTE: &str =
    "# Written by Claude Manager at every start; changes are overwritten.\n";
const TIMEOUT: Duration = Duration::from_secs(60);

/// One of our files in Linux; it is root's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GuestFile {
    pub path: &'static str,
    pub mode: u32,
    pub content: String,
}

/// Puts the files in place where they differ; the release `current` points to, if it is whole.
pub(super) async fn write(client: &GuestClient, files: &[GuestFile]) -> Result<Option<String>> {
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: 16 * 1024,
        ..RunOpts::sudo()
    };
    let output = client.run(&write_script("", files), options).await?;
    let installed = release(&output)?;
    let remark = excerpt(&output.stderr_text());
    if !remark.is_empty() {
        tracing::info!(%remark, "Codex's files are in place");
    }
    Ok(installed)
}

/// `root` is empty but for the tests.
fn write_script(root: &str, files: &[GuestFile]) -> String {
    let puts: String = files
        .iter()
        .map(|file| {
            let (path, content) = (cm_guest::quote(file.path), cm_guest::quote(&file.content));
            format!("put {path} '{:04o}' {content}\n", file.mode)
        })
        .collect();
    let body = format!("{FUNCTIONS}{{\n{puts}finish\n}}\n");
    super::script("files", &[("root", root)], &body)
}

/// What the script's last line says.
fn release(output: &Output) -> Result<Option<String>> {
    let text = output.stdout_text();
    let last = text.lines().next_back().unwrap_or_default();
    match (output.status.is_success(), last.split_once(' ')) {
        (true, Some(("installed", version))) => Ok(Some(version.to_owned())),
        (true, None) if last == "missing" => Ok(None),
        _ => Err(InstanceError::GuestCommand {
            action: "putting Codex's files in place",
            detail: format!(
                "{:?}: {}",
                output.status,
                excerpt(&format!("{last}\n{}", output.stderr_text()))
            ),
        }),
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Write as _;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use cm_guest::ExitStatus;

    use super::*;

    const CONFIG: &str = "/etc/codex/config.toml";
    const LAUNCHER: &str = "/usr/local/bin/codex";
    const HELPER: &str = "/usr/local/libexec/cm/codex-service";
    const UNIT: &str = "/etc/systemd/system/cm-codex.service";
    const OURS: &str = "#!/bin/sh\n# Written by Claude Manager at every start\n";
    const SETTINGS: &str = "# Written by Claude Manager\na = 'it''s'\n# $HOME `id` \\n 笔记\n\n";

    fn file(path: &'static str, mode: u32, content: &str) -> GuestFile {
        GuestFile {
            path,
            mode,
            content: content.to_owned(),
        }
    }

    fn files() -> Vec<GuestFile> {
        vec![
            file(CONFIG, 0o644, SETTINGS),
            file(HELPER, 0o755, "#!/bin/sh\nexit 0"),
            file(LAUNCHER, 0o755, OURS),
            file(UNIT, 0o644, "[Service]\n"),
        ]
    }

    /// A scratch folder that stands for Linux, with a `systemctl` that notes what it is told.
    struct Linux {
        folder: tempfile::TempDir,
    }

    impl Linux {
        fn new() -> Self {
            let linux = Self {
                folder: tempfile::tempdir().unwrap(),
            };
            fs::create_dir(linux.folder.path().join("bin")).unwrap();
            linux.stand_in("systemctl", "echo \"$*\" >> \"$CM_TEST_LOG\"");
            linux
        }

        fn stand_in(&self, name: &str, body: &str) {
            program(&self.folder.path().join("bin").join(name), body);
        }

        /// The release as its package unpacks, and `current` leading to it.
        fn install(&self, version: &str) {
            let releases = self.path("/usr/local/lib/cm/codex");
            fs::create_dir_all(releases.join(version).join("bin")).unwrap();
            fs::write(releases.join(version).join("codex-package.json"), "{}").unwrap();
            program(&releases.join(version).join("bin/codex"), "");
            symlink(version, releases.join("current")).unwrap();
        }

        fn root(&self) -> PathBuf {
            self.folder.path().join("root")
        }

        fn path(&self, linux: &str) -> PathBuf {
            self.root().join(linux.trim_start_matches('/'))
        }

        fn read(&self, linux: &str) -> String {
            fs::read_to_string(self.path(linux)).unwrap()
        }

        fn script(&self, files: &[GuestFile]) -> String {
            write_script(self.root().to_str().unwrap(), files)
        }

        /// The way `GuestClient::run` does: the script comes in on standard input.
        fn run(&self, script: &str) -> Output {
            let bin = self.folder.path().join("bin");
            let mut command = Command::new("/bin/sh");
            command
                .arg("-s")
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("CM_TEST_LOG", self.folder.path().join("log"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
            // One that gives up early leaves the rest unread.
            let _ = child.stdin.take().unwrap().write_all(script.as_bytes());
            let output = child.wait_with_output().unwrap();
            Output {
                status: ExitStatus::Code(output.status.code().unwrap().try_into().unwrap()),
                stdout: output.stdout,
                stderr: output.stderr,
                truncated: false,
            }
        }

        fn write(&self, files: &[GuestFile]) -> Result<Option<String>> {
            release(&self.run(&self.script(files)))
        }

        /// Fails; the reason.
        fn refuse(&self, files: &[GuestFile]) -> String {
            match self.write(files) {
                Err(InstanceError::GuestCommand { detail, .. }) => detail,
                other => panic!("{other:?}"),
            }
        }

        /// What `systemctl` was told since the last look.
        fn told(&self) -> String {
            let log = self.folder.path().join("log");
            let told = fs::read_to_string(&log).unwrap_or_default();
            let _ = fs::remove_file(log);
            told
        }

        /// Everything there is, folders too, with what becomes another once it is written again.
        fn everything(&self) -> BTreeMap<PathBuf, (u64, u32, (i64, i64))> {
            let mut found = BTreeMap::new();
            let mut folders = vec![self.root()];
            while let Some(folder) = folders.pop() {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let info = fs::symlink_metadata(&path).unwrap();
                    if info.is_dir() {
                        folders.push(path.clone());
                    }
                    let changed = (info.ctime(), info.ctime_nsec());
                    found.insert(path, (info.ino(), info.mode(), changed));
                }
            }
            found
        }
    }

    fn program(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn everything_is_written_once_and_then_left_alone() {
        let linux = Linux::new();
        linux.install("0.180.0");
        assert_eq!(linux.write(&files()).unwrap().as_deref(), Some("0.180.0"));
        for ours in files() {
            let path = linux.path(ours.path);
            assert_eq!(linux.read(ours.path), ours.content);
            assert_eq!(mode(&path), ours.mode, "{}", ours.path);
            let folder = path.parent().unwrap();
            assert_eq!(mode(folder), 0o755, "{}", ours.path);
            assert_eq!(fs::read_dir(folder).unwrap().count(), 1, "{}", ours.path);
        }
        let before = linux.everything();
        assert_eq!(linux.write(&files()).unwrap().as_deref(), Some("0.180.0"));
        assert_eq!(linux.everything(), before);
    }

    #[test]
    fn only_what_differs_is_written_again() {
        let linux = Linux::new();
        linux.install("0.180.0");
        linux.write(&files()).unwrap();
        let mut newer = files();
        newer[0].content.push_str("b = 1\n");
        let before = linux.everything();
        linux.write(&newer).unwrap();
        assert_eq!(linux.read(CONFIG), newer[0].content);
        let mut after = linux.everything();
        for changed in [linux.path(CONFIG), linux.path("/etc/codex")] {
            let was = before[&changed];
            assert_ne!(after.insert(changed, was), Some(was));
        }
        assert_eq!(after, before);

        // Whoever changes one of ours has it back at the next boot, and what a power cut left
        // of an earlier one goes.
        let half = linux.path("/usr/local/libexec/cm/.codex-service.cm-a1B2c3");
        fs::write(&half, "#!/bin").unwrap();
        fs::write(linux.path(HELPER), "mine").unwrap();
        fs::set_permissions(linux.path(CONFIG), fs::Permissions::from_mode(0o666)).unwrap();
        linux.write(&newer).unwrap();
        assert_eq!(linux.read(HELPER), newer[1].content);
        assert_eq!(mode(&linux.path(CONFIG)), 0o644);
        assert!(!half.exists());
    }

    #[test]
    fn systemd_hears_of_a_new_service_file_alone() {
        let linux = Linux::new();
        let mut ours = files();
        linux.write(&ours).unwrap();
        assert_eq!(linux.told(), "daemon-reload\n");
        ours[0].content.push('#');
        ours[1].content.push('#');
        linux.write(&ours).unwrap();
        assert_eq!(linux.told(), "");
        ours[3].content.push('#');
        linux.write(&ours).unwrap();
        assert_eq!(linux.told(), "daemon-reload\n");

        ours[3].content.push('#');
        linux.stand_in("systemctl", "exit 1");
        assert!(linux.refuse(&ours).ends_with(UNIT));
        linux.stand_in("systemctl", "echo again >> \"$CM_TEST_LOG\"");
        linux.write(&ours).unwrap();
        assert_eq!(linux.told(), "again\n");
        assert_eq!(mode(&linux.path(UNIT)), 0o644);
    }

    #[test]
    fn codex_in_a_terminal_waits_for_the_program() {
        let linux = Linux::new();
        assert_eq!(linux.write(&files()).unwrap(), None);
        assert!(!linux.path(LAUNCHER).exists());
        linux.install("0.180.0");
        assert_eq!(linux.write(&files()).unwrap().as_deref(), Some("0.180.0"));
        assert_eq!(linux.read(LAUNCHER), OURS);

        // Ours stays while the program is away, and an empty one was ours.
        let binary = linux.path("/usr/local/lib/cm/codex/0.180.0/bin/codex");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(linux.path(LAUNCHER), "").unwrap();
        assert_eq!(linux.write(&files()).unwrap(), None);
        assert_eq!(linux.read(LAUNCHER), "");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        linux.write(&files()).unwrap();
        assert_eq!(linux.read(LAUNCHER), OURS);

        fs::remove_file(linux.path("/usr/local/lib/cm/codex/0.180.0/codex-package.json")).unwrap();
        assert_eq!(linux.write(&files()).unwrap(), None);
    }

    #[test]
    fn a_codex_that_somebody_else_put_there_stays() {
        let ways: [fn(&Path); 3] = [
            |place| program(place, "echo theirs"),
            |place| symlink("/bin/sh", place).unwrap(),
            |place| symlink("gone", place).unwrap(),
        ];
        for put in ways {
            let linux = Linux::new();
            linux.install("0.180.0");
            let theirs = linux.path(LAUNCHER);
            fs::create_dir_all(theirs.parent().unwrap()).unwrap();
            put(&theirs);
            let before = linux.everything()[&theirs];
            let output = linux.run(&linux.script(&files()));
            assert_eq!(release(&output).unwrap().as_deref(), Some("0.180.0"));
            assert!(output.stderr_text().contains(LAUNCHER), "{output:?}");
            assert_eq!(linux.everything()[&theirs], before);
        }
    }

    #[test]
    fn settings_that_somebody_had_there_are_kept_beside_ours() {
        let linux = Linux::new();
        let earlier = format!("{CONFIG}.before-claude-manager");
        linux.write(&files()).unwrap();
        // What they put there last is what they want back.
        for theirs in ["model = 'one'\n", "model = 'two'\n"] {
            fs::write(linux.path(CONFIG), theirs).unwrap();
            let output = linux.run(&linux.script(&files()));
            assert!(output.stderr_text().contains(&earlier), "{output:?}");
            assert_eq!(linux.read(CONFIG), SETTINGS);
            assert_eq!(linux.read(&earlier), theirs);
        }
        // One of ours that was changed, or that a power cut emptied, is still ours.
        for ours in [format!("{SETTINGS}b = 1\n"), String::new()] {
            fs::write(linux.path(CONFIG), ours).unwrap();
            linux.write(&files()).unwrap();
            assert_eq!(linux.read(CONFIG), SETTINGS);
            assert_eq!(linux.read(&earlier), "model = 'two'\n");
        }
        // Without room for ours, theirs is left where it is.
        fs::write(linux.path(CONFIG), "model = 'three'\n").unwrap();
        linux.stand_in("cat", "exit 1");
        assert!(linux.refuse(&files()).ends_with(CONFIG));
        assert_eq!(linux.read(CONFIG), "model = 'three'\n");
    }

    #[test]
    fn neither_a_link_nor_a_folder_takes_a_file_in() {
        let linux = Linux::new();
        let ours = files();
        let elsewhere = linux.path("/home/me");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::create_dir_all(linux.path("/etc/codex")).unwrap();
        // Just what is wanted, but for being elsewhere.
        let same = elsewhere.join("config.toml");
        fs::write(&same, &ours[0].content).unwrap();
        fs::set_permissions(&same, fs::Permissions::from_mode(0o644)).unwrap();
        for target in [&same, &elsewhere] {
            let _ = fs::remove_file(linux.path(CONFIG));
            symlink(target, linux.path(CONFIG)).unwrap();
            linux.write(&ours).unwrap();
            assert!(!linux.path(CONFIG).is_symlink());
            assert_eq!(linux.read(CONFIG), ours[0].content);
            assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
        }

        fs::remove_file(linux.path(CONFIG)).unwrap();
        fs::create_dir(linux.path(CONFIG)).unwrap();
        assert!(linux.refuse(&ours).ends_with(CONFIG));
        assert_eq!(fs::read_dir(linux.path(CONFIG)).unwrap().count(), 0);
    }

    #[test]
    fn a_full_disk_leaves_the_file_as_it_was() {
        let linux = Linux::new();
        let mut ours = files();
        linux.write(&ours).unwrap();
        let before = linux.everything();
        ours[1].content.push_str("\n# new\n");
        linux.stand_in("cat", "head -c 3; echo 'No space left' >&2; exit 1");
        let why = linux.refuse(&ours);
        assert!(why.contains("No space left"), "{why}");
        assert!(why.ends_with(HELPER), "{why}");
        let folder = linux.path("/usr/local/libexec/cm");
        let mut after = linux.everything();
        after.insert(folder.clone(), before[&folder]);
        assert_eq!(after, before);
    }

    #[test]
    fn the_machines_settings_are_made_once_all_the_others_are_there() {
        let linux = Linux::new();
        linux.install("0.180.0");
        let mut ours = files();
        // What it says is no answer to anybody here.
        let body = format!("#!/bin/sh\necho missing\n[ -s \"${{0%/usr/*}}{UNIT}\" ]\n");
        ours.insert(
            0,
            file("/usr/local/libexec/cm/codex-settings", 0o755, &body),
        );
        assert_eq!(linux.write(&ours).unwrap().as_deref(), Some("0.180.0"));
        ours[0].content = "#!/bin/sh\nexit 1\n".into();
        assert!(linux.refuse(&ours).ends_with(CONFIG));
    }

    #[test]
    fn a_script_cut_short_does_nothing() {
        let linux = Linux::new();
        fs::create_dir(linux.root()).unwrap();
        let script = linux.script(&files());
        for end in ["put '/usr/local/libexec", "[Service]", "finish\n}", "}\n"] {
            let cut = script.rfind(end).unwrap();
            let output = linux.run(&script[..cut]);
            assert!(release(&output).is_err(), "{output:?}");
            assert!(linux.everything().is_empty(), "cut before {end:?}");
        }
    }

    #[test]
    fn the_last_line_names_the_release() {
        let said = |code, stdout: &str| {
            release(&Output {
                status: ExitStatus::Code(code),
                stdout: stdout.into(),
                stderr: "cannot write it\n".into(),
                truncated: false,
            })
        };
        let version = said(0, "a word before\ninstalled 0.180.0\n").unwrap();
        assert_eq!(version.as_deref(), Some("0.180.0"));
        assert_eq!(said(0, "missing\n").unwrap(), None);
        for (code, stdout) in [(1, "missing\n"), (0, ""), (0, "installed\n"), (0, "what\n")] {
            let error = said(code, stdout).unwrap_err().to_string();
            assert!(error.ends_with("cannot write it"), "{error}");
        }
    }
}
