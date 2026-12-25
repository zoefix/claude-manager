//! The account's Codex in the fake Linux: what its scripts (`# cm-codex: …`) find there, change
//! and answer. Nothing is downloaded and nothing runs.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::Instant;

use super::fake_guest::GuestOs;
use super::guest_scripts::{Reply, STEP_DELAY};
use crate::provision::{MARKER_CHECK, MARKER_CHECK_WITHOUT_CLAUDE};

/// The release this app installs.
pub const CODEX_VERSION: &str = crate::codex::VERSION;
/// One from before that the app works with as well.
pub const EARLIER_CODEX_VERSION: &str = "0.179.0";

/// Before the name of each script; not always on the first line, as `install` is wrapped in
/// another script.
const MARK: &str = "# cm-codex: ";
const PACKAGE_BYTES: u64 = 150_000_000;

/// The account's Codex: its program, its service and what is left of a download.
#[derive(Debug, Default)]
pub struct FakeCodex {
    /// The release `/usr/local/lib/cm/codex/current` leads to.
    pub installed: Option<String>,
    /// The one beside it, until nobody needs the other any more.
    pub waiting: Option<String>,
    /// The one there is to go back to.
    pub previous: Option<String>,
    /// `/usr/local/bin/codex` is there.
    pub has_launcher: bool,
    /// The service while it listens; it ends with Linux.
    pub service: Option<CodexService>,
    /// Where the conversations were about to open that it was to listen for.
    pub opens_in: Vec<String>,
    /// Somebody is connected to the service.
    pub is_in_use: bool,
    /// Somebody has `codex` open in a terminal.
    pub is_in_a_terminal: bool,
    /// The service does not start with the release this app installs.
    pub is_broken: bool,
    /// `~/.codex`, which Codex makes as it first runs.
    pub has_records: bool,
    /// The account's MCP servers as the app last left them in Linux: by name, the piece of the
    /// settings each is.
    pub servers: BTreeMap<String, String>,
    /// The next N times our files cannot be put in place.
    pub file_failures: u32,
    /// The next N installs end before anything arrived, as without a network.
    pub install_failures: u32,
    /// The next N installs after those end with more of the package here than before.
    pub cut_downloads: u32,
    /// The next N installs after those lose their connection and go on in Linux.
    pub lost_connections: u32,
    /// Installs find too little room on the disk.
    pub is_disk_full: bool,
    /// How long an install takes, when longer than any other step.
    pub install_time: Duration,
    /// What Codex says of the person's own settings, which keep its service from starting.
    pub refused_settings: Option<String>,
    /// The last the service says when something else keeps it from starting.
    pub service_failure: Option<String>,
    /// The next N times a service that is out of date has a turn under way.
    pub busy_renewals: u32,
    /// What each removal was told.
    pub removals: Vec<BTreeMap<String, String>>,
    /// The new release did not start since Linux did.
    is_refused: bool,
    /// How much of the package is there, until an install is through.
    downloaded: u64,
    /// It goes on without whoever started it.
    installing: Option<Install>,
    /// The boot that `service` and `installing` are of.
    boot: usize,
}

/// An install under way.
#[derive(Debug)]
struct Install {
    version: String,
    done_at: Instant,
    /// The releases that stay in use, with this one beside them.
    earlier: Vec<String>,
}

/// What the service that listens was started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexService {
    pub version: String,
    pub locale: String,
}

impl GuestOs {
    /// Codex's scripts so far, by name (`files`, `install`, …).
    pub fn codex_scripts(&self) -> Vec<&str> {
        self.scripts
            .iter()
            .filter_map(|script| Some(parts(script)?.0))
            .collect()
    }

    /// How many times Codex's script `name` ran.
    pub fn codex_runs(&self, name: &str) -> usize {
        self.count(&format!("{MARK}{name}\n"))
    }
}

/// The name of one of Codex's scripts, and what follows that line.
fn parts(script: &str) -> Option<(&str, &str)> {
    script.split_once(MARK)?.1.split_once('\n')
}

/// What the guest answers to `script`, if it is one of Codex's.
pub(super) fn answer(os: &mut GuestOs, script: &str, is_root: bool) -> Option<Reply> {
    let (name, text) = parts(script)?;
    if !is_root {
        let said = format!("fake guest: {MARK}{name} must run as root: true");
        return Some(failure(99, &said));
    }
    // Each boot asks one of the two once, before anything of Codex's.
    let boot = os.count(MARKER_CHECK) + os.count(MARKER_CHECK_WITHOUT_CLAUDE);
    let (_, locale) = os.environment.clone().unwrap_or_default();
    let codex = &mut os.codex;
    codex.catch_up(boot);
    Some(match name {
        "files" => codex.files(text),
        "install" => codex.install(variables(text)),
        "stop" => {
            codex.installing = None;
            Reply::ok("stopped\n")
        }
        "start" => codex.start(variables(text), locale),
        "renew" => codex.renew(locale),
        "rest" => codex.rest(),
        "remove" => codex.remove(variables(text)),
        _ => failure(1, &format!("fake guest: unknown script {MARK}{name}")),
    })
}

impl FakeCodex {
    /// What went by since the last script: Linux started again, or an install came to its end.
    fn catch_up(&mut self, boot: usize) {
        if self.boot != boot {
            self.boot = boot;
            self.service = None;
            self.installing = None;
            self.is_refused = false;
        }
        let done = self
            .installing
            .take_if(|install| install.done_at <= Instant::now());
        if let Some(install) = done {
            self.downloaded = 0;
            let current = self.installed.as_ref();
            if current.is_some_and(|it| install.earlier.contains(it)) {
                self.waiting = Some(install.version);
            } else {
                self.installed = Some(install.version);
            }
        }
    }

    /// The launcher only goes with a program.
    fn files(&mut self, script: &str) -> Reply {
        if self.file_failures > 0 {
            self.file_failures -= 1;
            return failure(1, "cannot write /etc/codex/config.toml");
        }
        if let Some(list) = put(script, "/etc/cm/codex-servers.json") {
            let Ok(servers) = serde_json::from_str(&list) else {
                return failure(99, "fake guest: Codex's MCP servers are not JSON");
            };
            self.servers = servers;
        }
        match &self.installed {
            Some(version) => {
                self.has_launcher = true;
                Reply::ok(format!("installed {version}\n"))
            }
            None => Reply::ok("missing\n"),
        }
    }

    fn install(&mut self, mut told: BTreeMap<String, String>) -> Reply {
        let Some(version) = told.remove("version") else {
            return failure(99, "fake guest: Codex's installer was told no version");
        };
        if self.installing.is_some() {
            return failure(99, "fake guest: an earlier installer of Codex still runs");
        }
        if [&self.installed, &self.waiting].contains(&&Some(version.clone())) {
            return Reply::ok(format!("installed {version}\n"));
        }
        if self.is_disk_full {
            let why = "not enough disk space for Codex: it needs 700 MB, 300 MB are free";
            return failure(20, why);
        }
        let before = self.downloaded;
        if self.install_failures > 0 {
            self.install_failures -= 1;
            return Reply {
                stdout: progress(before, before),
                ..failure(1, "curl: (6) Could not resolve host: github.com")
            };
        }
        if self.cut_downloads > 0 {
            self.cut_downloads -= 1;
            self.downloaded += (PACKAGE_BYTES - before) / 4;
            return Reply {
                stdout: progress(before, self.downloaded),
                ..failure(1, "curl: (18) transfer closed with data remaining")
            };
        }
        let mut delay = STEP_DELAY.max(self.install_time);
        let stdout = format!(
            "{}unpacking\ninstalled {version}\n",
            progress(before, PACKAGE_BYTES)
        );
        self.downloaded = PACKAGE_BYTES;
        let earlier = told.remove("earlier").unwrap_or_default();
        self.installing = Some(Install {
            version,
            done_at: Instant::now() + delay,
            earlier: earlier.split(' ').map(str::to_owned).collect(),
        });
        let loses_connection = self.lost_connections > 0;
        if loses_connection {
            self.lost_connections -= 1;
            delay = STEP_DELAY;
        }
        Reply {
            delay,
            loses_connection,
            ..Reply::ok(stdout)
        }
    }

    fn start(&mut self, mut told: BTreeMap<String, String>, locale: String) -> Reply {
        let folder = told.remove("folder").filter(|folder| !folder.is_empty());
        self.opens_in.extend(folder);
        if self.service.is_some() {
            return self.listens();
        }
        let Some(mut version) = self.installed.clone() else {
            return Reply::code(5);
        };
        if self.is_broken && version == CODEX_VERSION {
            let Some(earlier) = self.previous.take() else {
                return Reply::code(4);
            };
            self.is_refused = true;
            self.waiting = self.installed.replace(earlier.clone());
            version = earlier;
        }
        if let Some(sentence) = &self.refused_settings {
            return Reply {
                stdout: format!("{sentence}\n"),
                ..Reply::code(3)
            };
        }
        if let Some(words) = &self.service_failure {
            return Reply {
                stdout: format!("{words}\n"),
                ..Reply::code(4)
            };
        }
        self.service = Some(CodexService { version, locale });
        self.has_records = true;
        self.listens()
    }

    /// It names the release in use where that is another one than this app installs.
    fn listens(&self) -> Reply {
        let other = self.installed.iter().find(|it| *it != CODEX_VERSION);
        Reply::ok(other.map(|it| format!("{it}\n")).unwrap_or_default())
    }

    fn renew(&mut self, locale: String) -> Reply {
        let word = self.renewal(locale);
        let version = self.installed.as_deref().unwrap_or_default();
        Reply::ok(format!("{word} {version}\n"))
    }

    fn renewal(&mut self, locale: String) -> &'static str {
        // With nothing to start in its place, there is nothing to do.
        let Some(installed) = self.installed.clone() else {
            return "current";
        };
        let is_outdated = self
            .service
            .as_ref()
            .is_some_and(|it| it.version != installed || it.locale != locale);
        let has_new = self.waiting.is_some() && !self.is_refused;
        if !has_new && !is_outdated {
            return "current";
        }
        if self.is_in_a_terminal {
            return "busy";
        }
        if self.service.is_some() && self.busy_renewals > 0 {
            self.busy_renewals -= 1;
            return "busy";
        }
        if has_new && self.is_broken {
            self.is_refused = true;
            return "refused";
        }
        if has_new {
            self.previous = self.installed.take();
            self.installed = self.waiting.take();
        }
        if let (Some(service), Some(version)) = (&mut self.service, &self.installed) {
            *service = CodexService {
                version: version.clone(),
                locale,
            };
        }
        "renewed"
    }

    fn rest(&mut self) -> Reply {
        if self.service.is_some() && self.is_in_use {
            return Reply::ok("in use\n");
        }
        self.service = None;
        Reply::ok("resting\n")
    }

    /// An install under way is not its business: whoever forgets to stop it first finds the
    /// program there again.
    fn remove(&mut self, told: BTreeMap<String, String>) -> Reply {
        if told.get("deletes_records").is_some_and(|it| it == "yes") {
            self.has_records = false;
        }
        self.removals.push(told);
        self.installed = None;
        self.waiting = None;
        self.previous = None;
        self.has_launcher = false;
        self.servers.clear();
        self.service = None;
        self.downloaded = 0;
        Reply::ok("")
    }
}

/// What an install says of the download: how much was there at first, and in the end.
fn progress(first: u64, last: u64) -> String {
    format!("bytes {first} {PACKAGE_BYTES}\nbytes {last} {PACKAGE_BYTES}\n")
}

fn failure(code: u32, said: &str) -> Reply {
    Reply {
        stderr: format!("{said}\n"),
        ..Reply::code(code)
    }
}

/// What `script` puts into the file at `path`, if it does.
fn put(script: &str, path: &str) -> Option<String> {
    let (_, rest) = script.split_once(&format!("\nput {} ", cm_guest::quote(path)))?;
    // After the mode.
    let (_, mut rest) = rest.split_once(" '")?;
    let mut content = String::new();
    loop {
        let (text, after) = rest.split_once('\'')?;
        content.push_str(text);
        // A quote in it is written as `'\''`.
        let Some(more) = after.strip_prefix("\\''") else {
            return Some(content);
        };
        content.push('\'');
        rest = more;
    }
}

/// What a script is told: the assignments before its first comment, whose quotes are quoted once
/// more where the script is wrapped in another.
pub(super) fn variables(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| {
            let value = value.trim_matches(['\'', '\\']);
            (name.to_owned(), value.to_owned())
        })
        .collect()
}
