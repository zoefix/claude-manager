//! The account's Linux in miniature: a folder for its root, a download server of its own, and a
//! PATH that starts with stand-ins for what this computer does another way.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use cm_platform::ProcessTree;

use super::package::{MACHINE, PACKAGE, UNPACKED_BYTES, VERSION, package_name, place, program};
use super::server::Server;
use crate::codex::install::{Package, Source, install_script};

const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// Far more than anything here takes.
const LIMIT: Duration = Duration::from_secs(60);

/// What GNU's tools can do and a Mac's cannot, and waits that need not be as long here.
const STAND_INS: [(&str, &str); 4] = [
    (
        "sha256sum",
        r#"command -v shasum >/dev/null || exec /usr/bin/sha256sum "$@"
exec shasum -a 256 "$@"
"#,
    ),
    ("mv", MV),
    ("sync", "exit 0\n"),
    ("sleep", "exec /bin/sleep \"0.$1\"\n"),
];

/// `mv` with the `-T` of GNU's, which takes the target for what it is, even a folder or a link
/// to one.
pub(in crate::codex) const MV: &str = r#"/bin/mv --version >/dev/null 2>&1 && exec /bin/mv "$@"
is_exact=
while :; do
    case "$1" in
    --) shift; break ;;
    -*T*) is_exact=yes; shift ;;
    -*) shift ;;
    *) break ;;
    esac
done
[ -n "$is_exact" ] || exec /bin/mv -f "$@"
if [ -d "$2" ] && [ ! -L "$2" ]; then
    rmdir "$2" || exit 1
fi
exec /bin/mv -fh "$1" "$2"
"#;

/// Unpacks what gzip packed, from a file or from its input.
const ZSTD: &str = r#"file=
for argument in "$@"; do
    case "$argument" in
    -*) ;;
    *) file=$argument ;;
    esac
done
[ -z "$file" ] || exec <"$file"
exec gzip -dc
"#;

pub(super) struct Guest {
    directory: tempfile::TempDir,
    kind: &'static str,
    /// The releases that will do as well as this one.
    earlier: Vec<&'static str>,
    pub server: Server,
}

impl Guest {
    /// Without `zstd`, unless this computer has one that every script finds.
    pub(super) fn new() -> Self {
        let mut folders = SYSTEM_PATH.split(':').map(Path::new);
        Self::build(folders.any(|folder| folder.join("zstd").exists()))
    }

    pub(super) fn with_zstd() -> Self {
        Self::build(true)
    }

    fn build(has_zstd: bool) -> Self {
        let kind = if has_zstd { "tar.zst" } else { "tar.gz" };
        let guest = Self {
            directory: tempfile::tempdir().unwrap(),
            kind,
            earlier: Vec::new(),
            server: Server::start(package_name(MACHINE, kind), &PACKAGE.bytes),
        };
        for folder in ["root", "home", "tmp"] {
            fs::create_dir(guest.path(folder)).unwrap();
        }
        for (name, body) in STAND_INS {
            guest.stand_in(name, body);
        }
        if has_zstd {
            guest.stand_in("zstd", ZSTD);
        }
        guest.poses_as(MACHINE);
        guest
    }

    pub(super) fn works_with(mut self, version: &'static str) -> Self {
        self.earlier.push(version);
        self
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn stand_in(&self, name: &str, body: &str) {
        place(&self.path("bin").join(name), &program(body));
    }

    /// `uname -m` says `machine`.
    pub(super) fn poses_as(&self, machine: &str) {
        self.stand_in("uname", &format!("echo {machine}\n"));
    }

    /// `df` says that so much is free.
    pub(super) fn leaves_free(&self, kilobytes: u64) {
        let body = format!(
            "echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'\n\
             echo '/dev/vda1 99999999 1 {kilobytes} 1% /'\n"
        );
        self.stand_in("df", &body);
    }

    /// Has had `version` installed and in use.
    pub(super) fn had(&self, version: &str) {
        let codex = program(&format!("echo {version}\n"));
        place(&self.codex(version).join("bin/codex"), &codex);
        let _ = fs::remove_file(self.codex("current"));
        symlink(version, self.codex("current")).unwrap();
    }

    /// The kernel's list has something mounted at `name`, which has notes in it.
    pub(super) fn has_mounted(&self, name: &str) {
        place(&self.codex(name).join("notes"), b"theirs");
        let mounted = self.codex(name).canonicalize().unwrap();
        let line = format!("36 31 0:54 / {} rw - virtiofs cm rw\n", mounted.display());
        place(&self.path("root/proc/self/mountinfo"), line.as_bytes());
    }

    /// Something in `/usr/local/lib/cm/codex`.
    pub(super) fn codex(&self, name: &str) -> PathBuf {
        self.path("root/usr/local/lib/cm/codex").join(name)
    }

    /// Something in the folder this package is received in.
    pub(super) fn received(&self, name: &str) -> PathBuf {
        let folder = self.codex(".download").join(&PACKAGE.sha256[..12]);
        folder.join(name)
    }

    /// Every file and link in `/usr/local/lib/cm/codex`.
    pub(super) fn files(&self) -> Vec<String> {
        names_in(&self.codex(""))
    }

    /// [`Self::files`] without what was received only.
    pub(super) fn unpacked(&self) -> Vec<String> {
        let mut names = self.files();
        names.retain(|name| !name.starts_with(".download/"));
        names
    }

    /// The link to the release in use, word for word.
    pub(super) fn current(&self) -> Option<String> {
        let target = fs::read_link(self.codex("current")).ok()?;
        Some(target.into_os_string().into_string().unwrap())
    }

    /// The release is in place whole and in use, and nothing is left of the work. Next to it
    /// there are only the releases `others`.
    #[track_caller]
    pub(super) fn assert_installed(&self, others: &[&str]) {
        self.assert_whole(others);
        assert_eq!(self.current().as_deref(), Some(VERSION));
        let mut codex = Command::new(self.codex("current/bin/codex"));
        let output = cm_platform::std_child_output(&mut codex).unwrap();
        assert_eq!(output.stdout, format!("{VERSION}\n").as_bytes());
    }

    /// The release is in place whole, beside `other`, which is still the one in use.
    #[track_caller]
    pub(super) fn assert_installed_beside(&self, other: &str) {
        self.assert_whole(&[other]);
        assert_eq!(self.current().as_deref(), Some(other));
    }

    #[track_caller]
    fn assert_whole(&self, others: &[&str]) {
        let mut expected = vec![VERSION, "current"];
        expected.extend(others);
        expected.sort_unstable();
        let mut found: Vec<_> = fs::read_dir(self.codex(""))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        found.sort_unstable();
        assert_eq!(found, expected);

        let release = self.codex(VERSION);
        let names: Vec<_> = PACKAGE.files.iter().map(|(name, _)| *name).collect();
        assert_eq!(names_in(&release), names);
        for (name, content) in &PACKAGE.files {
            assert!(fs::read(release.join(name)).unwrap() == *content, "{name}");
        }
    }

    pub(super) fn install(&self) -> Run {
        self.start().finish()
    }

    pub(super) fn start(&self) -> Running {
        self.start_from(&self.server.downloads())
    }

    /// Runs the script with `downloads` for the address of the packages.
    pub(super) fn start_from(&self, downloads: &str) -> Running {
        let (stdout, stderr) = (self.path("stdout"), self.path("stderr"));
        let path = format!("{}:{SYSTEM_PATH}", self.path("bin").display());
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(self.script(downloads))
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("TMPDIR", self.path("tmp"))
            .stdin(Stdio::null())
            .stdout(File::create(&stdout).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .process_group(0);
        let child = cm_platform::spawn_std_child(&mut command).unwrap();
        Running {
            tree: ProcessTree::of(child.id()),
            child,
            stdout,
            stderr,
        }
    }

    fn script(&self, downloads: &str) -> String {
        let root = self.path("root");
        // What is not for this Linux; the server does not have it either.
        let nothing = "0".repeat(64);
        let foreign = |machine, kind| Package {
            machine,
            kind,
            bytes: 1,
            sha256: &nothing,
        };
        let other_kind = match self.kind {
            "tar.gz" => "tar.zst",
            _ => "tar.gz",
        };
        let packages = [
            foreign("x86_64", self.kind),
            foreign("x86_64", other_kind),
            foreign(MACHINE, other_kind),
            Package {
                machine: MACHINE,
                kind: self.kind,
                bytes: PACKAGE.bytes.len() as u64,
                sha256: &PACKAGE.sha256,
            },
        ];
        install_script(&Source {
            root: root.to_str().unwrap(),
            version: VERSION,
            earlier: self.earlier.clone(),
            downloads,
            protocols: "=http",
            unpacked_bytes: UNPACKED_BYTES,
            packages: &packages,
        })
    }
}

/// The script while it runs. Dropped, it ends with everything it started.
pub(super) struct Running {
    child: Child,
    tree: ProcessTree,
    stdout: PathBuf,
    stderr: PathBuf,
}

impl Running {
    /// As when the computer loses its power: all of it is gone at once.
    pub(super) fn cut_off(mut self) {
        self.tree.kill();
        self.child.wait().unwrap();
        assert!(wait_until(|| self.is_all_over()), "something goes on");
    }

    pub(super) fn finish(mut self) -> Run {
        let mut status = None;
        let has_ended = wait_until(|| {
            status = self.child.try_wait().unwrap();
            status.is_some()
        });
        let run = Run {
            code: status.and_then(|status| status.code()),
            stdout: fs::read_to_string(&self.stdout).unwrap(),
            stderr: fs::read_to_string(&self.stderr).unwrap(),
        };
        assert!(has_ended, "it does not end: {run:?}");
        assert!(
            wait_until(|| self.is_all_over()),
            "something it started goes on: {run:?}"
        );
        run
    }

    fn is_all_over(&mut self) -> bool {
        self.tree.follow_in_group();
        self.tree.marks().is_empty()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tree.kill();
        let _ = self.child.wait();
    }
}

/// How a run ended, and what it said.
#[derive(Debug)]
pub(super) struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    /// The last it said about why it failed.
    pub(super) fn reason(&self) -> &str {
        self.stderr.lines().next_back().unwrap_or_default()
    }

    /// It failed, and another attempt may not.
    pub(super) fn is_worth_another(&self) -> bool {
        !matches!(self.code, None | Some(0 | 20..=22))
    }
}

/// Whether `condition` was met before it took too long.
pub(super) fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + LIMIT;
    while !condition() {
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Every file and link below `folder`, by its path from there.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).into_iter().flatten() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let path = entry.path();
            let name = path.strip_prefix(folder).unwrap();
            names.push(name.to_str().unwrap().to_owned());
        }
    }
    names.sort_unstable();
    names
}
