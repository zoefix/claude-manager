//! The scripts run for real with the host's `sh`, against a scratch root; commands that would
//! change a system or reach the network (apt, dpkg, curl, gpg) are stand-ins that record what
//! they were asked.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};

use super::*;
use crate::desktop::{hex, status};

const DISPLAY: &[u8] = b"\x7fELF the display program";

const MOCK: &str = r#"#!/bin/sh
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    systemctl) exit 3 ;;
    sleep) ;;
    pgrep) [ -e "$CM_TEST_ROOT/desktop-running" ] || exit 1 ;;
    flock)
        # An open session holds the lock shared, so it cannot be had exclusively.
        case " $* " in
            *" -x "*) [ ! -e "$CM_TEST_ROOT/session-open" ] || exit 1 ;;
        esac
        ;;
    dpkg)
        [ "$1" = --print-architecture ] && printf '%s\n' "$CM_TEST_ARCH"
        exit 0
        ;;
    dpkg-query)
        case " $CM_TEST_INSTALLED " in *" $3 "*) printf installed ;; esac
        ;;
    sha256sum)
        while read -r digest file; do
            [ "$(shasum -a 256 "$file" | cut -d' ' -f1)" = "$digest" ] || exit 1
        done
        ;;
    curl)
        while [ "$#" -gt 0 ]; do
            [ "$1" = -o ] && printf 'KEY\n' > "$2"
            shift
        done
        ;;
    gpg) printf '%s\n' "$CM_TEST_GPG" ;;
    apt-get)
        case " $* " in
            *" --print-uris "*) echo "'https://downloads.claude.ai/x.deb' x.deb 184000000 SHA256:00" ;;
            *" --download-only "*)
                [ ! -e "$CM_TEST_ROOT/opens-during-download" ] || : > "$CM_TEST_ROOT/session-open"
                ;;
            *" APT::Status-Fd=1 "*) echo "pmstatus:claude-desktop:50:Installing claude-desktop" ;;
        esac
        ;;
esac
"#;

fn keys(fingerprints: &[&str]) -> String {
    fingerprints
        .iter()
        .map(|fingerprint| {
            format!("pub:-:4096:1:BAA929FF1A7ECACE:1:::-:::scESC::::::23::0:\nfpr:::::::::{fingerprint}:\nsub:-:4096:1:0000000000000001:1::::::e::::::23:\nfpr:::::::::0000000000000000000000000000000000000001:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Scratch {
    directory: tempfile::TempDir,
}

impl Scratch {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(directory.path().join("tmp")).unwrap();
        for name in [
            "systemctl",
            "sleep",
            "pgrep",
            "flock",
            "dpkg",
            "dpkg-query",
            "sha256sum",
            "curl",
            "gpg",
            "apt-get",
        ] {
            let path = bin.join(name);
            std::fs::write(&path, MOCK).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self { directory }
    }

    fn root(&self) -> PathBuf {
        self.directory.path().join("root")
    }

    fn path(&self, linux: &str) -> PathBuf {
        self.root().join(linux.trim_start_matches('/'))
    }

    fn run(&self, script: &str, input: &[u8], installed: &str, arch: &str, gpg: &str) -> Run {
        use std::io::Write;
        let log = self.directory.path().join("log");
        let _ = std::fs::remove_file(&log);
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script)
            .env(
                "PATH",
                format!(
                    "{}:/usr/bin:/bin",
                    self.directory.path().join("bin").display()
                ),
            )
            .env("TMPDIR", self.directory.path().join("tmp"))
            .env("CM_TEST_LOG", &log)
            .env("CM_TEST_ROOT", self.root())
            .env("CM_TEST_INSTALLED", installed)
            .env("CM_TEST_ARCH", arch)
            .env("CM_TEST_GPG", gpg)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        let tmp = self.directory.path().join("tmp");
        assert_eq!(
            std::fs::read_dir(&tmp).unwrap().count(),
            0,
            "the work folder is removed"
        );
        Run {
            output,
            log: std::fs::read_to_string(log).unwrap_or_default(),
        }
    }

    /// The repository as an installation leaves it.
    fn set_up_repository(&self) {
        for (path, content) in [(KEYRING_PATH, "PINNED KEY\n"), (LIST_PATH, "deb ...\n")] {
            let path = self.path(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    fn install(&self, installed: &str, arch: &str, gpg: &str) -> Run {
        let script = install(self.root().to_str().unwrap(), &hashes());
        self.run(&script, DISPLAY, installed, arch, gpg)
    }
}

struct Run {
    output: Output,
    log: String,
}

impl Run {
    fn code(&self) -> Option<i32> {
        self.output.status.code()
    }

    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.output.stdout).into_owned()
    }
}

fn hashes() -> Hashes {
    Hashes {
        display: hex(&Sha256::digest(DISPLAY)),
        launcher: hex(&Sha256::digest(LAUNCHER.as_bytes())),
        portal: crate::desktop::portal_hash(),
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn installs_from_anthropics_repository_once_the_key_is_the_pinned_one() {
    let scratch = Scratch::new();
    let run = scratch.install("", "arm64", &keys(&[KEY_FINGERPRINT]));
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    let log = &run.log;
    let position = |needle: &str| {
        log.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {log}"))
    };
    assert!(position("sha256sum") < position("dpkg <--configure> <-a>"));
    assert!(position("dpkg <--configure> <-a>") < position(&format!("<{KEY_URL}>")));
    assert!(position(&format!("<{KEY_URL}>")) < position("gpg"));
    let install = log
        .lines()
        .find(|line| line.contains("<APT::Status-Fd=1> <install>"))
        .unwrap();
    assert!(
        install.ends_with(
            "<-y> <--no-install-recommends> <libglib2.0-bin> <gnome-keyring> <dbus-user-session> <xdg-desktop-portal-gtk> <fonts-noto-cjk> <claude-desktop>"
        ),
        "{install}"
    );
    assert!(position("gpg") < position("<APT::Status-Fd=1> <install>"));
    assert_eq!(
        std::fs::read_to_string(scratch.path("/etc/apt/sources.list.d/claude-desktop.list"))
            .unwrap(),
        "deb [arch=amd64,arm64 signed-by=/usr/share/keyrings/claude-desktop-archive-keyring.asc] https://downloads.claude.ai/claude-desktop/apt/stable stable main\n"
    );
    let keyring = scratch.path("/usr/share/keyrings/claude-desktop-archive-keyring.asc");
    assert_eq!(std::fs::read_to_string(&keyring).unwrap(), "KEY\n");
    assert_eq!(mode(&keyring), 0o644);
    let display = scratch.path(DISPLAY_PATH);
    assert_eq!(std::fs::read(&display).unwrap(), DISPLAY);
    assert_eq!(mode(&display), 0o755);
    assert!(scratch.path(LOCK_PATH).is_file(), "for the launcher");
    let launcher = scratch.path(LAUNCHER_PATH);
    assert_eq!(std::fs::read_to_string(&launcher).unwrap(), LAUNCHER);
    assert_eq!(mode(&launcher), 0o755);
    assert_portal_files(&scratch);
    let stamp = std::fs::read_to_string(scratch.path(STATE_PATH)).unwrap();
    let found = status::Found::parse(
        &stamp
            .lines()
            .map(|line| format!("stamp {line}\n"))
            .collect::<String>(),
    );
    assert_eq!(found.display.as_deref(), Some(hashes().display.as_str()));
    assert_eq!(found.launcher.as_deref(), Some(hashes().launcher.as_str()));
    assert_eq!(found.portal.as_deref(), Some(hashes().portal.as_str()));
    assert!(found.checked.is_some());
    let lines: Vec<Line> = run.stdout().lines().map(parse).collect();
    let network = lines
        .iter()
        .position(|line| *line == Line::Phase(Phase::Network));
    let size = lines
        .iter()
        .position(|line| *line == Line::Size(184_000_000));
    let unpacking = lines
        .iter()
        .position(|line| *line == Line::Phase(Phase::Unpacking));
    let files = lines
        .iter()
        .position(|line| *line == Line::Phase(Phase::Files));
    assert!(
        network < size && size < unpacking && unpacking < files,
        "{lines:?}"
    );
}

#[test]
fn any_other_signing_key_is_refused_before_apt_hears_of_the_repository() {
    let other = "0123456789ABCDEF0123456789ABCDEF01234567";
    for gpg in [
        keys(&[other]),
        keys(&[KEY_FINGERPRINT, other]),
        keys(&[other, KEY_FINGERPRINT]),
        String::new(),
    ] {
        let scratch = Scratch::new();
        let run = scratch.install("", "amd64", &gpg);
        assert_eq!(
            run.code(),
            Some(EXIT_SIGNING_KEY as i32),
            "{gpg}\n{}",
            run.log
        );
        assert!(
            !scratch
                .path("/usr/share/keyrings")
                .join("claude-desktop-archive-keyring.asc")
                .exists()
        );
        assert!(
            !scratch
                .path("/etc/apt/sources.list.d/claude-desktop.list")
                .exists()
        );
        assert!(!scratch.path(DISPLAY_PATH).exists());
        assert!(
            !run.log.contains("<APT::Status-Fd=1> <install>"),
            "{}",
            run.log
        );
    }
}

#[test]
fn a_damaged_display_program_or_another_architecture_stops_everything() {
    let scratch = Scratch::new();
    let script = install(scratch.root().to_str().unwrap(), &hashes());
    let damaged = scratch.run(&script, b"\x7fELF something else", "", "arm64", "");
    assert_eq!(damaged.code(), Some(EXIT_DAMAGED as i32), "{}", damaged.log);
    assert!(!damaged.log.contains("apt-get") && !damaged.log.contains("curl"));
    let other = scratch.install("", "armhf", &keys(&[KEY_FINGERPRINT]));
    assert_eq!(other.code(), Some(EXIT_UNSUPPORTED as i32), "{}", other.log);
    assert!(!other.log.contains("apt-get") && !other.log.contains("curl"));
    assert!(!scratch.path(DISPLAY_PATH).exists());
}

#[test]
fn with_every_package_installed_only_our_files_change() {
    let scratch = Scratch::new();
    scratch.set_up_repository();
    let run = scratch.install(&PACKAGES.join(" "), "arm64", "");
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert!(
        !run.log.contains("apt-get") && !run.log.contains("curl"),
        "{}",
        run.log
    );
    assert_eq!(std::fs::read(scratch.path(DISPLAY_PATH)).unwrap(), DISPLAY);
    assert_portal_files(&scratch);
    assert!(scratch.path(STATE_PATH).is_file());
    assert!(!run.stdout().contains("cm-desktop-phase network"));
}

/// As after a removal that could not take the package out: updates would never come again.
#[test]
fn a_missing_repository_is_set_up_even_with_every_package_installed() {
    for missing in [KEYRING_PATH, LIST_PATH] {
        let scratch = Scratch::new();
        scratch.set_up_repository();
        std::fs::remove_file(scratch.path(missing)).unwrap();
        let installed = PACKAGES.join(" ");
        let run = scratch.install(&installed, "arm64", &keys(&[KEY_FINGERPRINT]));
        assert_eq!(run.code(), Some(0), "{missing}: {}", run.log);
        let read = |path| std::fs::read_to_string(scratch.path(path)).unwrap();
        assert_eq!(read(KEYRING_PATH), "KEY\n", "{missing}");
        assert_eq!(read(LIST_PATH), format!("{REPOSITORY}\n"), "{missing}");
        assert!(run.log.contains("<update>"), "{missing}: {}", run.log);
    }
}

/// Google Chrome's installer places the display program and the portal's files too: a name
/// it may be writing at the time is never taken, and nothing of this run's is left.
#[test]
fn files_are_placed_through_names_of_the_runs_own() {
    let scratch = Scratch::new();
    let others = [DISPLAY_PATH, PORTAL_PATH, PORTALS_CONF_PATH].map(|linux| {
        let other = scratch.path(&format!("{linux}.tmp"));
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "half of what the other installer writes").unwrap();
        other
    });
    scratch.set_up_repository();
    let run = scratch.install(&PACKAGES.join(" "), "arm64", "");
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert_eq!(std::fs::read(scratch.path(DISPLAY_PATH)).unwrap(), DISPLAY);
    assert_eq!(
        std::fs::read_to_string(scratch.path(PORTAL_PATH)).unwrap(),
        PORTAL
    );
    let mut names = Vec::new();
    for (other, target) in others
        .iter()
        .zip([DISPLAY_PATH, PORTAL_PATH, PORTALS_CONF_PATH])
    {
        assert_eq!(
            std::fs::read_to_string(other).unwrap(),
            "half of what the other installer writes"
        );
        for entry in std::fs::read_dir(other.parent().unwrap()).unwrap() {
            names.push(entry.unwrap().path());
        }
        assert!(scratch.path(target).is_file());
    }
    names.sort();
    names.dedup();
    let mut expected = vec![
        scratch.path(DISPLAY_PATH),
        scratch.path(LAUNCHER_PATH),
        scratch.path(PORTAL_PATH),
        scratch.path(PORTALS_CONF_PATH),
        scratch.path(folder_of(PORTAL_PATH)),
    ];
    expected.extend(others);
    expected.sort();
    assert_eq!(names, expected);
}

/// xdg-desktop-portal reads both files as root left them: the portal for the file chooser,
/// and the session desktop's choice of it for that interface alone.
fn assert_portal_files(scratch: &Scratch) {
    let portal = scratch.path("/usr/share/xdg-desktop-portal/portals/claudemanager.portal");
    assert_eq!(
        std::fs::read_to_string(&portal).unwrap(),
        "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.claudemanager\nInterfaces=org.freedesktop.impl.portal.FileChooser;\n"
    );
    assert_eq!(mode(&portal), 0o644);
    let conf = scratch.path("/usr/share/xdg-desktop-portal/claudemanager-portals.conf");
    assert_eq!(
        std::fs::read_to_string(&conf).unwrap(),
        "[preferred]\norg.freedesktop.impl.portal.FileChooser=claudemanager\n"
    );
    assert_eq!(mode(&conf), 0o644);
    assert!(
        !scratch
            .path(PORTAL_PATH)
            .with_extension("portal.tmp")
            .exists()
            && !scratch
                .path(PORTALS_CONF_PATH)
                .with_extension("conf.tmp")
                .exists(),
        "no temporary files are left"
    );
}

#[test]
fn updates_ask_claude_desktops_repository_alone_then_record_the_check() {
    let scratch = Scratch::new();
    write_old_stamp(&scratch);
    let script = update(scratch.root().to_str().unwrap());
    let run = scratch.run(&script, b"", &PACKAGES.join(" "), "arm64", "");
    assert_eq!(run.code(), Some(0), "{}", run.log);
    let refresh = run
        .log
        .lines()
        .find(|line| line.ends_with("<update>"))
        .unwrap();
    assert!(
        refresh.contains("<Dir::Etc::sourcelist=sources.list.d/claude-desktop.list> <-o> <Dir::Etc::sourceparts=->"),
        "{refresh}"
    );
    assert!(
        run.log
            .contains("<install> <--only-upgrade> <-y> <--no-install-recommends> <claude-desktop>"),
        "{}",
        run.log
    );
    assert!(run.stdout().contains("cm-download-size 184000000"));
    // Downloaded first; installed only once no session holds the lock, which stays for them.
    let position = |needle: &str| {
        run.log
            .find(needle)
            .unwrap_or_else(|| panic!("{needle}: {}", run.log))
    };
    let download = position("<install> <--only-upgrade> <--download-only>");
    let locked = run.log[download..]
        .find("flock <-n> <-x> <9>")
        .map(|at| at + download);
    assert!(locked.is_some(), "{}", run.log);
    assert!(locked < Some(position("<APT::Status-Fd=1> <install> <--only-upgrade>")));
    assert_eq!(std::fs::read(scratch.path(LOCK_PATH)).unwrap(), b"");
    assert_eq!(mode(&scratch.path(LOCK_PATH)), 0o644);
    // The check is recorded; what the stamp said of our files stays.
    let stamp = std::fs::read_to_string(scratch.path(STATE_PATH)).unwrap();
    assert!(
        stamp.starts_with("display=abc\nlauncher=def\nportal=123\nchecked="),
        "{stamp}"
    );
    assert!(!stamp.contains("checked=1\n"), "{stamp}");
}

/// The stamp a first installation left, a day ago.
fn write_old_stamp(scratch: &Scratch) {
    let stamp = scratch.path(STATE_PATH);
    std::fs::create_dir_all(stamp.parent().unwrap()).unwrap();
    std::fs::write(&stamp, "display=abc\nlauncher=def\nportal=123\nchecked=1\n").unwrap();
}

#[test]
fn while_claude_desktop_is_open_the_update_downloads_and_leaves_the_install_for_later() {
    for marker in ["session-open", "desktop-running"] {
        let scratch = Scratch::new();
        write_old_stamp(&scratch);
        std::fs::write(scratch.root().join(marker), "").unwrap();
        let script = update(scratch.root().to_str().unwrap());
        let run = scratch.run(&script, b"", &PACKAGES.join(" "), "arm64", "");
        assert_eq!(run.code(), Some(0), "{marker}: {}", run.log);
        assert!(
            run.log.contains("<--download-only>"),
            "{marker}: {}",
            run.log
        );
        assert!(
            !run.log.contains("<APT::Status-Fd=1>"),
            "{marker}: {}",
            run.log
        );
        assert!(
            run.stdout()
                .lines()
                .any(|line| parse(line) == Line::Pending)
        );
        assert_eq!(
            std::fs::read_to_string(scratch.path(STATE_PATH)).unwrap(),
            "display=abc\nlauncher=def\nportal=123\nchecked=1\n",
            "{marker}: looked at again once it is closed"
        );
    }
}

/// apt keeps what it downloaded, so the run after the session installs it at once.
#[test]
fn a_session_that_opens_while_the_update_downloads_keeps_the_claude_desktop_it_has() {
    let scratch = Scratch::new();
    write_old_stamp(&scratch);
    std::fs::write(scratch.root().join("opens-during-download"), "").unwrap();
    let script = update(scratch.root().to_str().unwrap());
    let run = scratch.run(&script, b"", &PACKAGES.join(" "), "arm64", "");
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    assert!(run.log.contains("<--download-only>"), "{}", run.log);
    assert!(!run.log.contains("<APT::Status-Fd=1>"), "{}", run.log);
    assert!(
        std::fs::read_to_string(scratch.path(STATE_PATH))
            .unwrap()
            .ends_with("checked=1\n")
    );
}

#[test]
fn reads_the_phases_and_the_download_size() {
    assert_eq!(
        parse("cm-desktop-phase network"),
        Line::Phase(Phase::Network)
    );
    assert_eq!(parse("cm-desktop-phase files"), Line::Phase(Phase::Files));
    assert_eq!(parse("cm-desktop-phase other"), Line::Other);
    assert_eq!(parse("cm-desktop-pending"), Line::Pending);
    assert_eq!(
        parse("pmstatus:fonts-noto-cjk:12.5:Unpacking fonts-noto-cjk"),
        Line::Phase(Phase::Unpacking)
    );
    assert_eq!(parse("cm-download-size 184000000"), Line::Size(184_000_000));
    assert_eq!(parse("dlstatus:1:20:Retrieving file 1 of 9"), Line::Other);
    assert_eq!(
        parse("Get:1 https://downloads.claude.ai stable/main"),
        Line::Other
    );
}

#[test]
fn the_launcher_fits_in_its_heredoc_and_the_scripts_name_themselves() {
    for text in [LAUNCHER, PORTAL, PORTALS_CONF] {
        assert!(text.ends_with('\n'));
        assert!(!text.lines().any(|line| line == DELIMITER));
    }
    let script = install("", &hashes());
    assert!(script.starts_with("# cm-desktop: install\n"));
    assert!(script.contains("\nroot=''\n"));
    assert!(update("").starts_with("# cm-desktop: update\n"));
}

/// Holds dpkg's frontend lock under `root` for `seconds`, as an apt that an ended attempt left
/// running would; returns once it is held.
fn hold_dpkg_lock(root: &Path, seconds: f64) -> std::process::Child {
    use std::io::BufRead;
    let folder = root.join("var/lib/dpkg");
    std::fs::create_dir_all(&folder).unwrap();
    let mut command = Command::new("python3");
    command
        .arg("-IS")
        .arg("-c")
        .arg("import fcntl, os, sys, time\ndescriptor = os.open(sys.argv[1], os.O_RDWR | os.O_CREAT, 0o640)\nfcntl.lockf(descriptor, fcntl.LOCK_EX)\nprint('held', flush=True)\ntime.sleep(float(sys.argv[2]))\n")
        .arg(folder.join("lock-frontend"))
        .arg(seconds.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut holder = cm_platform::spawn_std_child(&mut command).unwrap();
    let mut line = String::new();
    std::io::BufReader::new(holder.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "held\n");
    holder
}

#[test]
fn waits_for_the_dpkg_lock_an_ended_attempt_left_behind() {
    let scratch = Scratch::new();
    let mut holder = hold_dpkg_lock(&scratch.root(), 1.5);
    let started = std::time::Instant::now();
    let script = update(scratch.root().to_str().unwrap());
    let run = scratch.run(&script, b"", &PACKAGES.join(" "), "arm64", "");
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(1),
        "dpkg ran only once the lock was free"
    );
    assert!(run.log.contains("dpkg <--configure> <-a>"), "{}", run.log);
    holder.wait().unwrap();
}

#[test]
fn a_dpkg_lock_held_too_long_ends_the_script_with_its_own_code() {
    let scratch = Scratch::new();
    let mut holder = hold_dpkg_lock(&scratch.root(), 30.0);
    let script = install(scratch.root().to_str().unwrap(), &hashes())
        .replace("dpkg_unlocked 600", "dpkg_unlocked 1");
    let run = scratch.run(&script, DISPLAY, "", "arm64", &keys(&[KEY_FINGERPRINT]));
    holder.kill().unwrap();
    holder.wait().unwrap();
    assert_eq!(
        run.code(),
        Some(i32::try_from(crate::packages::scripts::EXIT_LOCKED).unwrap()),
        "{:?}\n{}",
        run.output,
        run.log
    );
    assert!(
        String::from_utf8_lossy(&run.output.stderr).contains("still holds the dpkg lock"),
        "{:?}",
        run.output
    );
    assert!(!run.log.contains("<--configure>"), "{}", run.log);
    assert!(!run.log.contains("apt-get"), "{}", run.log);
}
