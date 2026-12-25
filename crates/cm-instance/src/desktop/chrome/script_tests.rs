//! The scripts run for real with the host's `sh`, against a scratch root; apt, dpkg, curl, gpg
//! and friends are stand-ins that record what they were asked. apt's install does what the
//! Chrome package may: it adds a source and a trusted key of its own.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};

use super::super::super::script::{Line, Phase, parse};
use super::super::launcher_hash;
use super::*;
use crate::desktop::{hex, portal_hash};

const DISPLAY: &[u8] = b"\x7fELF the display program";
const OTHER_FINGERPRINT: &str = "4CCA1EAF950CEE4AB83976DCA040830F7FAC5991";

const MOCK: &str = r#"#!/bin/sh
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    systemctl) exit 3 ;;
    sleep) ;;
    flock)
        # A session that holds the lock shared to its end keeps it from being had exclusively.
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
            [ "$1" = -o ] && printf 'TWO KEYS\n' > "$2"
            shift
        done
        ;;
    gpg)
        case " $* " in
            *" --show-keys "*) printf '%s\n' "$CM_TEST_GPG" ;;
            *" --export "*) printf 'PINNED KEY\n' ;;
        esac
        ;;
    apt-get)
        case " $* " in
            *" --print-uris "*) echo "'https://dl.google.com/x.deb' x.deb 130000000 SHA256:00" ;;
            *" --download-only "*)
                [ -z "$CM_TEST_OPENS_DURING_DOWNLOAD" ] || : > "$CM_TEST_ROOT/session-open"
                [ "$CM_TEST_APT_FAILS" != download ] || exit 100
                ;;
            *" update "*) [ "$CM_TEST_APT_FAILS" != update ] || exit 100 ;;
            *" APT::Status-Fd=1 "*)
                if [ -f "$CM_TEST_ROOT/etc/default/google-chrome" ]; then
                    sed 's/^/defaults /' "$CM_TEST_ROOT/etc/default/google-chrome" >> "$CM_TEST_LOG"
                fi
                lists=$CM_TEST_ROOT/etc/apt/sources.list.d
                mkdir -p "$lists" "$CM_TEST_ROOT/etc/apt/trusted.gpg.d"
                echo 'deb [arch=arm64] https://dl.google.com/linux/chrome/deb/ stable main' > "$lists/google-chrome.list"
                echo 'URIs: https://dl.google.com/linux/chrome-stable/deb/' > "$lists/google-chrome.sources"
                echo 'KEY' > "$CM_TEST_ROOT/etc/apt/trusted.gpg.d/google-chrome.asc"
                echo "pmstatus:google-chrome-stable:50:Installing google-chrome-stable"
                [ "$CM_TEST_APT_FAILS" != install ] || exit 100
                ;;
        esac
        ;;
esac
"#;

/// What `gpg --with-colons --show-keys` says of keys with these primary fingerprints.
fn keys(fingerprints: &[&str]) -> String {
    fingerprints
        .iter()
        .map(|fingerprint| {
            format!("pub:-:4096:1:7721F63BD38B4796:1:::-:::scESC::::::23::0:\nfpr:::::::::{fingerprint}:\nsub:-:4096:1:0000000000000001:1::::::s::::::23:\nfpr:::::::::0000000000000000000000000000000000000001:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What apt keeps of an update it downloaded.
const DOWNLOAD: &str = "/var/cache/apt/archives/google-chrome-stable_159.0.0.1-1_arm64.deb";

struct Scratch {
    directory: tempfile::TempDir,
    installed: String,
    arch: &'static str,
    gpg: String,
    /// A session of an earlier launcher opens while an update downloads.
    opens_during_download: bool,
    /// What of an update apt fails at: `update`, `download` or `install`.
    apt_fails: &'static str,
}

struct Run {
    output: Output,
    log: String,
}

impl Run {
    fn code(&self) -> Option<i32> {
        self.output.status.code()
    }

    fn lines(&self) -> Vec<Line> {
        String::from_utf8_lossy(&self.output.stdout)
            .lines()
            .map(parse)
            .collect()
    }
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
        Self {
            directory,
            installed: String::new(),
            arch: "arm64",
            gpg: keys(&[KEY_FINGERPRINT]),
            opens_during_download: false,
            apt_fails: "",
        }
    }

    fn root(&self) -> PathBuf {
        self.directory.path().join("root")
    }

    fn path(&self, linux: &str) -> PathBuf {
        self.root().join(linux.trim_start_matches('/'))
    }

    fn read(&self, linux: &str) -> String {
        std::fs::read_to_string(self.path(linux)).unwrap()
    }

    fn write(&self, linux: &str, text: &str) {
        let path = self.path(linux);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn run(&self, script: &str, input: &[u8]) -> Run {
        let log = self.directory.path().join("log");
        let _ = std::fs::remove_file(&log);
        let child = self.start(script, input);
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            std::fs::read_dir(self.directory.path().join("tmp"))
                .unwrap()
                .count(),
            0,
            "the work folder is removed"
        );
        Run {
            output,
            log: std::fs::read_to_string(log).unwrap_or_default(),
        }
    }

    /// `script` running with `input` on its stdin, which it has whole.
    fn start(&self, script: &str, input: &[u8]) -> std::process::Child {
        let log = self.directory.path().join("log");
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
            .env("CM_TEST_INSTALLED", &self.installed)
            .env("CM_TEST_ARCH", self.arch)
            .env("CM_TEST_GPG", &self.gpg)
            .env(
                "CM_TEST_OPENS_DURING_DOWNLOAD",
                if self.opens_during_download { "1" } else { "" },
            )
            .env("CM_TEST_APT_FAILS", self.apt_fails)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child
    }

    /// With our files, as for a session.
    fn install(&self) -> Run {
        let script = install(self.root().to_str().unwrap(), Some(&hashes()));
        self.run(&script, DISPLAY)
    }

    /// The packages alone, as setup installs them.
    fn install_packages(&self) -> Run {
        let script = install(self.root().to_str().unwrap(), None);
        self.run(&script, b"")
    }

    /// The repository as an installation leaves it.
    fn set_up_repository(&self) {
        self.write(KEYRING_PATH, "PINNED KEY\n");
        self.write(
            LIST_PATH,
            "deb ... https://dl.google.com/linux/chrome/deb/\n",
        );
    }

    fn assert_only_our_source_is_left(&self) {
        let lists = self.path("/etc/apt/sources.list.d");
        let names: Vec<_> = std::fs::read_dir(lists)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["cm-google-chrome.list"]);
        assert!(
            !self
                .path("/etc/apt/trusted.gpg.d/google-chrome.asc")
                .exists()
        );
    }
}

fn hashes() -> Hashes {
    Hashes {
        display: hex(&Sha256::digest(DISPLAY)),
        launcher: launcher_hash(),
        portal: portal_hash(),
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn stamp(scratch: &Scratch) -> crate::desktop::status::Found {
    let stamp = scratch.read(STATE_PATH);
    crate::desktop::status::Found::parse(
        &stamp
            .lines()
            .map(|line| format!("stamp {line}\n"))
            .collect::<String>(),
    )
}

#[test]
fn installs_chrome_from_googles_repository_trusting_the_pinned_key_alone() {
    let scratch = Scratch::new();
    let run = scratch.install();
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    let log = &run.log;
    let position = |needle: &str| {
        log.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {log}"))
    };
    assert!(position("dpkg <--configure> <-a>") < position(&format!("<{KEY_URL}>")));
    // Out of everything the file holds, only the pinned key is taken.
    assert!(position("<--import>") < position(&format!("<--export> <{KEY_FINGERPRINT}>")));
    assert_eq!(scratch.read(KEYRING_PATH), "PINNED KEY\n");
    assert_eq!(mode(&scratch.path(KEYRING_PATH)), 0o644);
    assert_eq!(
        scratch.read(LIST_PATH),
        "deb [arch=arm64 signed-by=/usr/share/keyrings/cm-google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main\n"
    );
    let apt = log
        .lines()
        .find(|line| line.contains("<APT::Status-Fd=1> <install>"))
        .unwrap();
    assert!(
        apt.ends_with(
            "<-y> <--no-install-recommends> <libglib2.0-bin> <gnome-keyring> <dbus-user-session> <xdg-desktop-portal-gtk> <fonts-dejavu-core> <fonts-noto-cjk> <fonts-noto-color-emoji> <google-chrome-stable>"
        ),
        "{apt}"
    );
    assert!(!log.contains("claude"), "{log}");
    // The package was told before it ran not to add its repository; what it added anyway went.
    assert!(log.contains("defaults repo_add_once=\"false\""), "{log}");
    scratch.assert_only_our_source_is_left();

    for (linux, content) in [
        (CHROME_LAUNCHER_PATH, LAUNCHER.as_bytes()),
        (DISPLAY_PATH, DISPLAY),
    ] {
        assert_eq!(std::fs::read(scratch.path(linux)).unwrap(), content);
        assert_eq!(mode(&scratch.path(linux)), 0o755);
    }
    assert_eq!(scratch.read(PORTAL_PATH), PORTAL);
    assert_eq!(scratch.read(PORTALS_CONF_PATH), PORTALS_CONF);
    let found = stamp(&scratch);
    assert_eq!(found.display, Some(hashes().display));
    assert_eq!(found.launcher, Some(hashes().launcher));
    assert_eq!(found.portal, Some(hashes().portal));
    assert!(found.checked.is_some());

    let lines = run.lines();
    let at = |wanted: Line| lines.iter().position(|line| *line == wanted);
    let network = at(Line::Phase(Phase::Network));
    let size = at(Line::Size(130_000_000));
    let unpacking = at(Line::Phase(Phase::Unpacking));
    let files = at(Line::Phase(Phase::Files));
    assert!(
        network.is_some() && network < size && size < unpacking && unpacking < files,
        "{lines:?}"
    );
}

#[test]
fn a_key_file_without_the_pinned_primary_key_is_refused() {
    for gpg in [
        keys(&[OTHER_FINGERPRINT]),
        keys(&[KEY_FINGERPRINT, OTHER_FINGERPRINT]),
        String::new(),
    ] {
        let mut scratch = Scratch::new();
        scratch.gpg = gpg;
        let run = scratch.install();
        assert_eq!(run.code(), Some(EXIT_SIGNING_KEY as i32), "{}", run.log);
        for linux in [KEYRING_PATH, LIST_PATH, DISPLAY_PATH, STATE_PATH] {
            assert!(!scratch.path(linux).exists(), "{linux}");
        }
        assert!(!run.log.contains("<APT::Status-Fd=1>"), "{}", run.log);
    }
}

#[test]
fn setup_installs_the_packages_alone_and_keeps_what_the_stamp_knows_of_our_files() {
    let scratch = Scratch::new();
    let run = scratch.install_packages();
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    assert!(
        run.log.contains("<APT::Status-Fd=1> <install>"),
        "{}",
        run.log
    );
    assert!(!run.log.contains("sha256sum"), "{}", run.log);
    assert!(!scratch.path(DISPLAY_PATH).exists());
    assert!(!scratch.path(CHROME_LAUNCHER_PATH).exists());
    let found = stamp(&scratch);
    assert!(found.checked.is_some() && found.display.is_none());

    scratch.write(
        STATE_PATH,
        "display=abc\nlauncher=def\nportal=123\nchecked=1\n",
    );
    let run = scratch.install_packages();
    assert_eq!(run.code(), Some(0), "{}", run.log);
    let found = stamp(&scratch);
    assert_eq!(found.display.as_deref(), Some("abc"));
    assert_eq!(found.portal.as_deref(), Some("123"));
    assert_ne!(found.checked, Some(1));
    assert_eq!(scratch.read(STATE_PATH).matches("checked=").count(), 1);
}

#[test]
fn with_everything_installed_only_our_files_change() {
    let mut scratch = Scratch::new();
    scratch.installed = PACKAGES.join(" ");
    scratch.set_up_repository();
    scratch.write(
        "/etc/apt/sources.list.d/google-chrome.list",
        "deb https://dl.google.com/linux/chrome/deb/ stable main\n",
    );
    let run = scratch.install();
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert!(
        !run.log.contains("apt-get") && !run.log.contains("curl"),
        "{}",
        run.log
    );
    assert_eq!(std::fs::read(scratch.path(DISPLAY_PATH)).unwrap(), DISPLAY);
    scratch.assert_only_our_source_is_left();
    assert!(!run.lines().contains(&Line::Phase(Phase::Network)));
}

/// What the folders our files go to hold beside those files.
fn leftovers(scratch: &Scratch) -> Vec<String> {
    let ours = [
        DISPLAY_PATH,
        CHROME_LAUNCHER_PATH,
        crate::desktop::LAUNCHER_PATH,
        PORTAL_PATH,
        PORTALS_CONF_PATH,
        folder_of(PORTAL_PATH),
    ];
    let mut left = Vec::new();
    for folder in [
        folder_of(DISPLAY_PATH),
        folder_of(PORTALS_CONF_PATH),
        folder_of(PORTAL_PATH),
    ] {
        let Ok(entries) = std::fs::read_dir(scratch.path(folder)) else {
            continue;
        };
        for entry in entries {
            let linux = format!("{folder}/{}", entry.unwrap().file_name().to_string_lossy());
            if !ours.contains(&linux.as_str()) {
                left.push(linux);
            }
        }
    }
    left.sort();
    left
}

/// Claude Desktop's installer places the display program and the portal's files too: a name
/// it may be writing at the time is never taken.
#[test]
fn files_are_placed_through_names_of_the_runs_own() {
    let mut scratch = Scratch::new();
    scratch.installed = PACKAGES.join(" ");
    scratch.set_up_repository();
    let others: Vec<String> = [DISPLAY_PATH, PORTAL_PATH, PORTALS_CONF_PATH]
        .iter()
        .map(|linux| format!("{linux}.tmp"))
        .collect();
    for other in &others {
        scratch.write(other, "half of what the other installer writes");
    }
    let run = scratch.install();
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert_eq!(std::fs::read(scratch.path(DISPLAY_PATH)).unwrap(), DISPLAY);
    assert_eq!(scratch.read(CHROME_LAUNCHER_PATH), LAUNCHER);
    assert_eq!(scratch.read(PORTAL_PATH), PORTAL);
    assert_eq!(scratch.read(PORTALS_CONF_PATH), PORTALS_CONF);
    for other in &others {
        assert_eq!(
            scratch.read(other),
            "half of what the other installer writes"
        );
    }
    let mut expected = others.clone();
    expected.sort();
    assert_eq!(
        leftovers(&scratch),
        expected,
        "nothing of this run's is left"
    );
}

#[test]
fn both_installers_at_once_leave_whole_files() {
    let mut scratch = Scratch::new();
    scratch.installed = format!(
        "{} {}",
        PACKAGES.join(" "),
        crate::desktop::PACKAGES.join(" ")
    );
    scratch.set_up_repository();
    for claudes in [
        crate::desktop::script::KEYRING_PATH,
        crate::desktop::script::LIST_PATH,
    ] {
        scratch.write(claudes, "as an installation leaves it\n");
    }
    let claude = crate::desktop::script::install(
        scratch.root().to_str().unwrap(),
        &Hashes {
            launcher: hex(&Sha256::digest(crate::desktop::LAUNCHER.as_bytes())),
            ..hashes()
        },
    );
    let chrome = install(scratch.root().to_str().unwrap(), Some(&hashes()));
    for _ in 0..8 {
        let both = [
            scratch.start(&claude, DISPLAY),
            scratch.start(&chrome, DISPLAY),
        ];
        for child in both {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        assert_eq!(std::fs::read(scratch.path(DISPLAY_PATH)).unwrap(), DISPLAY);
        assert_eq!(scratch.read(PORTAL_PATH), PORTAL);
        assert_eq!(scratch.read(PORTALS_CONF_PATH), PORTALS_CONF);
        assert_eq!(leftovers(&scratch), Vec::<String>::new());
    }
}

/// A file someone wrote themselves may hold other repositories: only the entries for Chrome
/// are taken out of it.
#[test]
fn only_the_chrome_entries_leave_someone_elses_source_files() {
    let mut scratch = Scratch::new();
    scratch.installed = PACKAGES.join(" ");
    scratch.set_up_repository();
    let list = "deb https://download.docker.com/linux/debian bookworm stable\n\
                deb [arch=arm64] https://dl.google.com/linux/chrome/deb/ stable main\n\
                # deb https://dl.google.com/linux/chrome/deb/ stable main\n";
    scratch.write("/etc/apt/sources.list.d/tools.list", list);
    let sources = "Types: deb\nURIs: https://example.com/apt\nSuites: stable\n\n\
                   Types: deb\nURIs: https://dl.google.com/linux/chrome/deb/\nSuites: stable\n";
    scratch.write("/etc/apt/sources.list.d/tools.sources", sources);
    let commented = "# deb https://dl.google.com/linux/chrome/deb/ stable main\n";
    scratch.write("/etc/apt/sources.list.d/old.list", commented);
    let run = scratch.install();
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert_eq!(
        scratch.read("/etc/apt/sources.list.d/tools.list"),
        "deb https://download.docker.com/linux/debian bookworm stable\n\
         # deb [arch=arm64] https://dl.google.com/linux/chrome/deb/ stable main\n\
         # deb https://dl.google.com/linux/chrome/deb/ stable main\n"
    );
    assert_eq!(
        scratch.read("/etc/apt/sources.list.d/tools.list.save"),
        list
    );
    assert_eq!(
        scratch.read("/etc/apt/sources.list.d/tools.sources"),
        "Types: deb\nURIs: https://example.com/apt\nSuites: stable\n\n\
         # Types: deb\n# URIs: https://dl.google.com/linux/chrome/deb/\n# Suites: stable\n"
    );
    assert_eq!(scratch.read("/etc/apt/sources.list.d/old.list"), commented);
    assert!(
        !scratch
            .path("/etc/apt/sources.list.d/old.list.save")
            .exists()
    );
}

/// A Chrome installed by hand has no repository of ours, so updates would never come.
#[test]
fn a_missing_repository_is_set_up_even_with_every_package_installed() {
    let mut scratch = Scratch::new();
    scratch.installed = PACKAGES.join(" ");
    let run = scratch.install_packages();
    assert_eq!(run.code(), Some(0), "{}", run.log);
    assert!(scratch.path(KEYRING_PATH).is_file() && scratch.path(LIST_PATH).is_file());
}

#[test]
fn a_damaged_display_program_or_another_architecture_stops_everything() {
    let scratch = Scratch::new();
    let script = install(scratch.root().to_str().unwrap(), Some(&hashes()));
    let damaged = scratch.run(&script, b"\x7fELF something else");
    assert_eq!(damaged.code(), Some(EXIT_DAMAGED as i32), "{}", damaged.log);
    assert!(!damaged.log.contains("apt-get") && !damaged.log.contains("curl"));
    let mut scratch = Scratch::new();
    scratch.arch = "armhf";
    let other = scratch.install();
    assert_eq!(other.code(), Some(EXIT_UNSUPPORTED as i32), "{}", other.log);
    assert!(!other.log.contains("apt-get") && !other.log.contains("curl"));
    assert!(
        String::from_utf8_lossy(&other.output.stderr)
            .trim_end()
            .ends_with("armhf")
    );
}

#[test]
fn updates_ask_googles_repository_alone_with_a_fresh_key() {
    let mut scratch = Scratch::new();
    scratch.installed = PACKAGES.join(" ");
    scratch.set_up_repository();
    scratch.write(STATE_PATH, "display=abc\nchecked=1\n");
    let others = "/var/cache/apt/archives/ripgrep_14.1.1-1_arm64.deb";
    scratch.write(DOWNLOAD, "");
    scratch.write(others, "");
    let script = update(scratch.root().to_str().unwrap());
    let run = scratch.run(&script, b"");
    assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
    assert!(!scratch.path(DOWNLOAD).exists(), "it is installed");
    assert!(scratch.path(others).exists());
    assert!(run.log.contains(&format!("<{KEY_URL}>")), "{}", run.log);
    let refresh = run
        .log
        .lines()
        .find(|line| line.ends_with("<update>"))
        .unwrap();
    assert!(
        refresh.contains("<Dir::Etc::sourcelist=sources.list.d/cm-google-chrome.list> <-o> <Dir::Etc::sourceparts=->"),
        "{refresh}"
    );
    assert!(
        run.log.contains(
            "<install> <--only-upgrade> <-y> <--no-install-recommends> <google-chrome-stable>"
        ),
        "{}",
        run.log
    );
    scratch.assert_only_our_source_is_left();
    let found = stamp(&scratch);
    assert_eq!(found.display.as_deref(), Some("abc"));
    assert_ne!(found.checked, Some(1));
    // Downloaded first; the lock keeps Chrome from starting only while its files change.
    let position = |needle: &str| {
        run.log
            .find(needle)
            .unwrap_or_else(|| panic!("{needle}: {}", run.log))
    };
    let locked = position(&format!("flock <-x> <-w> <{START_WAIT_S}> <9>\n"));
    assert!(position("<install> <--only-upgrade> <--download-only>") < locked);
    assert!(locked < position("<APT::Status-Fd=1> <install> <--only-upgrade>"));
    assert_eq!(scratch.read(LOCK_PATH), "");
    assert_eq!(mode(&scratch.path(LOCK_PATH)), 0o644);
}

/// Chrome runs all the time in many accounts: only a start may hold an update up, and only for
/// a moment.
#[test]
fn an_update_installs_whether_or_not_chrome_is_open() {
    let script = update("");
    let start_holds: u32 = LAUNCHER
        .lines()
        .find_map(|line| line.trim().strip_prefix("sleep ")?.split(' ').next())
        .and_then(|seconds| seconds.parse().ok())
        .unwrap();
    assert!(start_holds < START_WAIT_S);
    // Nothing in it looks for a Chrome that runs, and nothing ends one.
    for word in ["pgrep", "pidof", "/proc", "kill", "/opt/google"] {
        assert!(!script.contains(word), "{word}");
    }
}

/// The launcher before held the lock for as long as its session was open, and the display
/// program that came with it does not know a Chrome whose files were replaced. apt keeps what
/// it downloaded, so the run after the session installs it at once.
#[test]
fn a_session_of_the_launcher_before_keeps_its_chrome_until_it_ends() {
    for opens_during_download in [false, true] {
        let mut scratch = Scratch::new();
        scratch.installed = PACKAGES.join(" ");
        scratch.set_up_repository();
        scratch.opens_during_download = opens_during_download;
        if !opens_during_download {
            scratch.write("/session-open", "");
        }
        scratch.write(STATE_PATH, "checked=1\n");
        scratch.write(DOWNLOAD, "");
        let script = update(scratch.root().to_str().unwrap());
        let run = scratch.run(&script, b"");
        assert_eq!(run.code(), Some(0), "{:?}\n{}", run.output, run.log);
        assert!(run.log.contains("<--download-only>"), "{}", run.log);
        assert!(!run.log.contains("<APT::Status-Fd=1>"), "{}", run.log);
        assert!(run.lines().contains(&Line::Pending));
        assert_eq!(
            scratch.read(STATE_PATH),
            "checked=1\n",
            "looked at again once it is closed"
        );
        assert!(scratch.path(DOWNLOAD).exists(), "for the run after it");
        scratch.assert_only_our_source_is_left();
    }
}

/// Without a network, with a full disk, or with a package dpkg refuses.
#[test]
fn an_update_that_fails_says_so_and_counts_as_no_look() {
    for (apt_fails, phase) in [
        ("update", Phase::Network),
        ("download", Phase::Network),
        ("install", Phase::Unpacking),
    ] {
        let mut scratch = Scratch::new();
        scratch.installed = PACKAGES.join(" ");
        scratch.set_up_repository();
        scratch.apt_fails = apt_fails;
        scratch.write(STATE_PATH, "display=abc\nchecked=1\n");
        scratch.write(DOWNLOAD, "");
        let script = update(scratch.root().to_str().unwrap());
        let run = scratch.run(&script, b"");
        assert_ne!(run.code(), Some(0), "{apt_fails}: {}", run.log);
        assert_eq!(
            run.log.contains("<APT::Status-Fd=1>"),
            apt_fails == "install",
            "{}",
            run.log
        );
        let last = run.lines().into_iter().rev().find_map(|line| match line {
            Line::Phase(phase) => Some(phase),
            _ => None,
        });
        assert_eq!(last, Some(phase), "{apt_fails}");
        assert_eq!(scratch.read(STATE_PATH), "display=abc\nchecked=1\n");
        assert!(scratch.path(DOWNLOAD).exists(), "for the next day");
        // Nothing takes Chrome away to put a newer one in its place.
        for word in ["<remove>", "<purge>", "<--reinstall>", "<--allow-"] {
            assert!(!run.log.contains(word), "{word}: {}", run.log);
        }
        scratch.assert_only_our_source_is_left();
    }
}

#[test]
fn the_status_asks_without_root_or_apt() {
    let script = status();
    assert!(script.starts_with("# cm-browser: status\n"));
    for needle in PACKAGES.into_iter().chain([
        KEYRING_PATH,
        LIST_PATH,
        DISPLAY_PATH,
        CHROME_LAUNCHER_PATH,
        STATE_PATH,
    ]) {
        assert!(script.contains(needle), "{needle}");
    }
    assert!(!script.contains("sudo") && !script.contains("apt-get"));
}

#[test]
fn the_launcher_hands_the_keyring_password_over_and_runs_chromes_session() {
    assert!(LAUNCHER.ends_with(" --stderr-fd 3 --stdin-fd 4 --stdout-fd 5 \"$@\"\n"));
    assert!(!LAUNCHER.lines().any(|line| line == DELIMITER));
    assert!(
        install("", Some(&hashes())).contains(LAUNCHER),
        "installed with the display program"
    );
    assert!(LAUNCHER.contains(&format!("\nlock={LOCK_PATH}\n")));

    // Run it, with the session bus replaced by one that reads the password as the display
    // program would.
    let directory = tempfile::tempdir().unwrap();
    let bin = directory.path().join("bin");
    let runtime = directory.path().join("runtime");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&runtime).unwrap();
    let said = directory.path().join("said");
    let unlocked = directory.path().join("unlocked");
    std::fs::write(
        bin.join("dbus-run-session"),
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nwhile [ \"$1\" != --dir ]; do shift; done\ncat \"$2/unlock\" > '{}'\n",
            said.display(),
            unlocked.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        bin.join("dbus-run-session"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    let launcher = directory.path().join("cm-chrome-session");
    std::fs::write(&launcher, LAUNCHER).unwrap();
    let mut command = Command::new("/bin/sh");
    command
        .arg(&launcher)
        .args(["--buttons", "hidden"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("XDG_RUNTIME_DIR", &runtime)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"0123abcd\ndisplay protocol")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read(&unlocked).unwrap(), b"0123abcd");
    let words: Vec<String> = std::fs::read_to_string(&said)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        words[..6],
        ["--", DISPLAY_PATH, "session", "--app", "chrome", "--dir"]
    );
    assert!(
        words[6].starts_with(runtime.join("cm-chrome.").to_str().unwrap()),
        "{}",
        words[6]
    );
    assert_eq!(words[words.len() - 2..], ["--buttons", "hidden"]);
}
