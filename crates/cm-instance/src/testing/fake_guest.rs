//! The fake guest: a russh server that recognises the scripts cm-instance
//! sends (the new disk's identity, assets, mounts, clock, time zone and locale,
//! cloud-init, provisioning, local SSH keys, poweroff, the export worker's
//! copier), the Claude Code installer, our MCP programs and a few session
//! commands. Nothing is ever executed on the host.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use russh::keys::PublicKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, Disconnect, Sig};
use tokio::io::DuplexStream;
use uuid::Uuid;

use super::fake_codex::FakeCodex;
use super::fake_query_helper::FakeHelper;
use super::fake_vm::FakeVm;
use super::guest_mcp::McpProgram;
use super::guest_scripts::{self, Reply, STEP_DELAY};
use crate::InstalledPlugin;

/// Claude Desktop's session launcher, as `DesktopSession::argv` runs it.
const DESKTOP_SESSION: &str = "/usr/local/libexec/cm/cm-desktop-session";
const CHROME_SESSION: &str = "/usr/local/libexec/cm/cm-chrome-session";

/// What lives on the fake disk and what the guest was asked to do.
#[derive(Debug, Default)]
pub struct GuestOs {
    /// Explicit loopback fixtures exposed through SSH direct-tcpip in tests.
    pub tcp_services: HashMap<u16, std::net::SocketAddr>,
    /// The next N disk initializers fail, as when one of Linux's tools refuses the new disk.
    pub disk_identity_failures: u32,
    pub assets_installed: bool,
    /// Recorded as set up, Claude Code included.
    pub provisioned: bool,
    /// Recorded as set up for an account without Claude.
    pub provisioned_without_claude: bool,
    /// The next N package installations from Debian fail.
    pub package_failures: u32,
    /// The next N installations of the bundled packages fail (an unexpected base image).
    pub bundled_failures: u32,
    /// git and ncurses-term are installed.
    pub packages_installed: bool,
    /// How long installing packages from Debian takes.
    pub network_install_time: Duration,
    /// apt's sources were rewritten to binary indexes only.
    pub sources_rewritten: bool,
    /// Sizes of the data sent to scripts on their stdin.
    pub uploads: Vec<usize>,
    /// How many times the installer's download was watched.
    pub download_watchers: usize,
    /// The next N Claude Code installer runs exit with an error.
    pub install_failures: u32,
    /// The next N installer runs hang (a stalled download) until killed.
    pub install_stalls: u32,
    /// Exit code of the time zone and locale script (3 and 4 mean unknown values).
    pub environment_exit: u32,
    /// The next N runs of that script fail before the time zone is set.
    pub timezone_failures: u32,
    /// The time zone Linux goes by.
    pub timezone: Option<String>,
    /// Holds the SSH reply after recording an environment change.
    pub environment_delay: Duration,
    /// The time zone and locale last asked for.
    pub environment: Option<(String, String)>,
    /// How long turning free page reporting on or off takes.
    pub reporting_delay: Duration,
    /// What `/proc/loadavg` says; an idle machine when unset.
    pub load_average: Option<String>,
    /// The host name the machine was last given.
    pub hostname: Option<String>,
    /// Where builds run, as the build guard's installer was last told; `None` until it runs.
    pub build_place: Option<String>,
    /// The next N runs of the build guard's installer fail.
    pub build_install_failures: u32,
    /// Signals sent to sessions, by name.
    pub signals: Vec<String>,
    pub scripts: Vec<String>,
    pub commands: Vec<String>,
    /// What `~/.claude.json` says the account is signed in with.
    pub signed_in_email: Option<String>,
    /// Folders of `codex --worktree` with files in them, as the export worker counts them.
    pub codex_worktrees: u32,
    /// That address is only Claude Code's copy of Claude Desktop's: it has no sign-in of its own.
    pub is_sign_in_copied: bool,
    /// The account Claude Desktop's Code tab last recorded.
    pub desktop_account: Option<String>,
    /// The account Claude Code is signed in with in its second place.
    pub second_email: Option<String>,
    /// `claude auth login` waits for somebody to agree on the official page, and nobody does.
    pub sign_ins_wait: bool,
    /// `claude` stays open, as in a terminal, until it is told to end.
    pub claudes_stay: bool,
    /// What the watcher last told of those; `None` until it looked.
    pub desktop_account_told: Option<(Option<String>, Option<String>)>,
    /// The version `claude --version` prints (`2.1.327`); the latest the fake knows, 2.1.999,
    /// when unset. A pinned installer run sets it to the release it installs.
    pub claude_version: Option<String>,
    /// Root's record of the release the account is held to (`/etc/cm/claude-version`).
    pub claude_pin: Option<String>,
    /// Releases the fake download server does not know: a pinned installer run ends as the
    /// real one does for them.
    pub unreleased_claude_versions: Vec<String>,
    /// A pinned installer run succeeds but leaves the version that ran before in place.
    pub installs_leave_version: bool,
    /// The plan fields of its `oauthAccount` (`planDisplayName`, say), printed beside the
    /// address while signed in.
    pub signed_in_plan: serde_json::Map<String, serde_json::Value>,
    /// Claude Code's stored sign-in ended (its credentials blanked): said beside the address.
    pub has_login_ended: bool,
    /// The key data last given to the `authorized_keys` helper; `None` until it runs.
    pub local_ssh_keys: Option<Vec<String>>,
    /// The SHA-256 of the monitoring hook and of its managed settings, while installed.
    pub monitor_files: Option<(String, String)>,
    /// The chat plugin's marketplace folder by its digest, as `helper.py status` reports it;
    /// the hook's removal leaves it.
    pub monitor_plugin: Option<String>,
    /// The lines of the user's monitoring event file.
    pub monitor_events: Vec<String>,
    /// The user's `renewal.json` beside it, as written.
    pub renewal_reminder: Option<String>,
    /// The receiver plugins' `state.json` records, by id: what the helper's `status` lists.
    pub receiver_plugins: BTreeMap<Uuid, InstalledPlugin>,
    /// The next N plugin installs fail as if `install.sh` exited with 1.
    pub plugin_install_failures: u32,
    /// The next N plugin removals report a failing `uninstall.sh`.
    pub plugin_uninstall_failures: u32,
    /// The plugin scripts that "ran": `install.sh <name> <sha256>`, `uninstall.sh <name>`.
    pub plugin_scripts: Vec<String>,
    /// What `conversation.py open` prints, one registration a line.
    pub open_conversations: Vec<String>,
    /// `conversation.py open` cannot read the registrations and fails.
    pub open_conversations_unreadable: bool,
    /// What `list.py` prints; an empty listing when unset.
    pub guest_listing: Option<String>,
    /// What each run of `clear.py` read, and what it prints; nothing cleared when unset.
    pub scratch_requests: Vec<String>,
    pub scratch_answer: Option<String>,
    /// Linux refuses the next N mounts, as while conversations in use are still being copied.
    pub mount_failures: u32,
    /// The conversations on Linux's own disk are still being moved into the view.
    pub is_move_held: bool,
    /// What the last such move reported; no report when unset.
    pub conversation_report: Option<String>,
    /// Conversation query helpers started and ended, and the requests they took.
    pub query_helpers: usize,
    pub query_helpers_ended: usize,
    pub query_helper_requests: usize,
    /// The next N query helpers exit as they start, as without `python3`.
    pub query_helper_failures: u32,
    /// Query helpers answer nonsense.
    pub query_helper_garbles: bool,
    /// Query helpers take requests and never answer them.
    pub query_helper_hangs: bool,
    /// How many times Linux was asked for its usage.
    pub usage_probes: u64,
    /// Claude Desktop's sessions running now, and at each poweroff request.
    pub desktops_running: usize,
    /// Google Chrome's sessions running now.
    pub chromes_running: usize,
    pub desktops_at_poweroff: Vec<usize>,
    /// How long a Claude Desktop session takes to end once its input ends.
    pub desktop_end_delay: Duration,
    /// Claude Desktop's sessions ignore the end of their input.
    pub desktops_ignore_eof: bool,
    /// How long Claude Desktop's sessions take to open.
    pub desktop_open_delay: Duration,
    /// The guest browser's wiring is in place.
    pub is_browser_wired: bool,
    /// Google Chrome is installed.
    pub is_chrome_installed: bool,
    /// The next N installations of Google Chrome fail.
    pub chrome_failures: u32,
    /// How long installing Google Chrome takes, when longer than any other step.
    pub chrome_install_time: Duration,
    /// The hashes of our files the last installation that placed them stamped, as the
    /// stamp's `display=…`, `launcher=…` and `portal=…` lines.
    pub chrome_files: Option<String>,
    /// A day went by since apt last looked for a newer Google Chrome.
    pub is_chrome_update_due: bool,
    /// How long an update of Google Chrome takes, when longer than any other step.
    pub chrome_update_time: Duration,
    /// Claude Desktop's packages are installed.
    pub is_claude_desktop_installed: bool,
    /// Its repository is gone, as after a removal.
    pub is_claude_desktop_unlisted: bool,
    /// How long installing Claude Desktop takes, when longer than any other step.
    pub claude_desktop_install_time: Duration,
    /// As `chrome_files`, for Claude Desktop.
    pub claude_desktop_files: Option<String>,
    /// A day went by since apt last looked for a newer Claude Desktop.
    pub is_claude_desktop_update_due: bool,
    /// How long an update of Claude Desktop takes, when longer than any other step.
    pub claude_desktop_update_time: Duration,
    /// The next N updates of Claude Desktop fail as a download that broke off does.
    pub claude_desktop_update_failures: u32,
    /// How long asking whether Claude Desktop is there takes.
    pub claude_desktop_status_delay: Duration,
    /// The next N removals of Claude Desktop fail, as while another apt is busy.
    pub claude_desktop_removal_failures: u32,
    /// What each removal of Claude Code was told (`only_ends`, `deletes_records`, …).
    pub claude_removals: Vec<BTreeMap<String, String>>,
    /// The next N removals of Claude Code stop half-way.
    pub claude_removal_failures: u32,
    /// `~/.claude` is a link to another folder.
    pub is_claude_folder_linked: bool,
    pub codex: FakeCodex,
}

impl GuestOs {
    fn end_desktop(&mut self, is_chrome: bool) {
        match is_chrome {
            true => self.chromes_running -= 1,
            false => self.desktops_running -= 1,
        }
    }

    pub fn count(&self, needle: &str) -> usize {
        self.scripts
            .iter()
            .filter(|script| script.contains(needle))
            .count()
    }

    /// How many times the monitoring helper ran `operation` (`install`, `follow`, …).
    pub fn monitor_runs(&self, operation: &str) -> usize {
        self.count(&format!("# cm-monitor: {operation}\n"))
    }

    /// How many times the receiver plugin helper ran `operation` (`status`, `install`, …).
    pub fn plugin_runs(&self, operation: &str) -> usize {
        self.count(&format!("# cm-plugins: {operation}\n"))
    }

    /// How many times the export worker's copier ran only to identify the sign-in
    /// (`identify`), or to copy the disk.
    pub fn archive_copier_runs(&self, identify: bool) -> usize {
        self.scripts
            .iter()
            .filter(|script| guest_scripts::archive_copier_mode(script) == Some(identify))
            .count()
    }

    /// How many times the Claude Code installer was started.
    pub fn installer_runs(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| command.contains("claude.ai/install.sh"))
            .count()
    }
}

pub async fn serve(vm: Arc<FakeVm>, io: DuplexStream) {
    let config = Arc::new(server::Config {
        keys: vec![vm.host_key.clone()],
        auth_rejection_time: Duration::ZERO,
        auth_rejection_time_initial: Some(Duration::ZERO),
        inactivity_timeout: None,
        ..server::Config::default()
    });
    let handler = FakeGuest {
        client_key: vm.client_key.clone(),
        vm,
        scripts: HashMap::new(),
        waiting: HashMap::new(),
        copying: HashMap::new(),
        helpers: HashMap::new(),
        mcp: HashMap::new(),
        desktops: HashMap::new(),
    };
    if let Ok(session) = server::run_stream(config, io, handler).await {
        let _ = session.await;
    }
}

struct Script {
    /// Given to `sh -c`; `None` for `sh -s`, where stdin is the script.
    text: Option<String>,
    input: Vec<u8>,
    is_root: bool,
}

struct FakeGuest {
    vm: Arc<FakeVm>,
    client_key: PublicKey,
    /// Script channels: the script (`sh -c`) or the input so far (`sh -s`), and whether it
    /// runs under sudo.
    scripts: HashMap<ChannelId, Script>,
    /// Sessions running `wait`, ended by a signal or Ctrl+C.
    waiting: HashMap<ChannelId, ()>,
    /// Sessions running `copy`, with the text they copy whenever input arrives.
    copying: HashMap<ChannelId, String>,
    /// Sessions running the conversation query helper.
    helpers: HashMap<ChannelId, FakeHelper>,
    /// Sessions running one of our MCP programs, until their input ends.
    mcp: HashMap<ChannelId, McpProgram>,
    /// Desktop sessions, which end some time after their input does, and whether each is
    /// Google Chrome's.
    desktops: HashMap<ChannelId, bool>,
}

impl FakeGuest {
    fn launch_session(
        &mut self,
        channel: ChannelId,
        command: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let words = unquote(command.strip_prefix("exec ").unwrap_or(command));
        let token = words
            .iter()
            .position(|word| word == "-t")
            .map(|index| words[index + 1].clone());
        let separator = words.iter().position(|word| word == "--").unwrap();
        let argv = &words[separator + 2..];
        if crate::guest_queries::is_helper(argv) {
            return self.start_helper(channel, session);
        }
        if let Some(program) = McpProgram::start(argv, &self.vm.user) {
            let greeting = program.greeting();
            self.mcp.insert(channel, program);
            if !greeting.is_empty() {
                session.data(channel, greeting.to_vec())?;
            }
            return Ok(());
        }
        let is_installer =
            argv.len() == 3 && argv[0] == "sh" && argv[2].contains("claude.ai/install.sh");
        if is_installer {
            let script = argv[2].clone();
            return self.install(channel, session, &script);
        }
        // The installer's download watcher: a file a fifth of the way, until its channel closes.
        if argv.len() == 3 && argv[0] == "sh" && argv[2].contains("claude-code-releases") {
            self.vm.os.lock().unwrap().download_watchers += 1;
            session.data(channel, b"download-none\ndownload 200 1000\n".to_vec())?;
            return Ok(());
        }
        match argv.first().map(String::as_str) {
            None => finish(session, channel, b"login shell\n", Some(0)),
            Some("claude")
                if argv.get(1).is_some_and(|word| word == "auth")
                    && self.vm.os.lock().unwrap().sign_ins_wait =>
            {
                self.waiting.insert(channel, ());
                Ok(())
            }
            Some("claude") if self.vm.os.lock().unwrap().claudes_stay => {
                self.waiting.insert(channel, ());
                Ok(())
            }
            Some("claude") => {
                let line = format!("claude {}\n", argv[1..].join(" "));
                finish(session, channel, line.as_bytes(), Some(0))
            }
            Some("echo") => finish(session, channel, argv[1].as_bytes(), Some(0)),
            Some("fail") => finish(session, channel, b"", Some(argv[1].parse().unwrap())),
            Some("osc") => {
                let token = token.expect("terminal sessions carry a token");
                let sequence = format!(
                    "before\x1b]7701;open-url;t={token};u={}\x07after",
                    URL_SAFE_NO_PAD.encode(&argv[1])
                );
                finish(session, channel, sequence.as_bytes(), Some(0))
            }
            // Like Claude Code's sign-in: asks to open the page, then waits for the redirect.
            Some("osc-wait") => {
                let token = token.expect("terminal sessions carry a token");
                let sequence = format!(
                    "\x1b]7701;open-url;t={token};u={}\x07waiting\r\n",
                    URL_SAFE_NO_PAD.encode(&argv[1])
                );
                session.data(channel, sequence.into_bytes())?;
                self.waiting.insert(channel, ());
                Ok(())
            }
            Some("wait") => {
                self.waiting.insert(channel, ());
                Ok(())
            }
            Some(DESKTOP_SESSION) => {
                self.desktops.insert(channel, false);
                self.vm.os.lock().unwrap().desktops_running += 1;
                Ok(())
            }
            Some(CHROME_SESSION) => {
                self.desktops.insert(channel, true);
                self.vm.os.lock().unwrap().chromes_running += 1;
                Ok(())
            }
            // Like Claude Code copying a selection: each input (a key, a mouse release) copies
            // the text with OSC 52. Ctrl+C or a signal ends it.
            Some("copy") => {
                self.waiting.insert(channel, ());
                self.copying.insert(channel, argv[1].clone());
                session.data(channel, b"ready\r\n".to_vec())
            }
            Some(_) => {
                session.extended_data(channel, 1, b"command not found\n".to_vec())?;
                finish(session, channel, b"", Some(127))
            }
        }
    }
}

impl FakeGuest {
    fn start_helper(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let mut os = self.vm.os.lock().unwrap();
        os.query_helpers += 1;
        if os.query_helper_failures > 0 {
            os.query_helper_failures -= 1;
            os.query_helpers_ended += 1;
            drop(os);
            session.extended_data(channel, 1, b"sh: 1: exec: python3: not found\n".to_vec())?;
            return finish(session, channel, b"", Some(127));
        }
        self.helpers.insert(channel, FakeHelper::default());
        Ok(())
    }

    /// A query helper's channel went, and with it the process in Linux.
    fn end_helper(&mut self, channel: ChannelId) -> bool {
        let is_helper = self.helpers.remove(&channel).is_some();
        if is_helper {
            self.vm.os.lock().unwrap().query_helpers_ended += 1;
        }
        is_helper
    }

    /// The official installer: succeeds, fails, or hangs until a signal ends it. One held to a
    /// release (`want='…'`) installs that release, or refuses one that was never released.
    fn install(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
        script: &str,
    ) -> Result<(), russh::Error> {
        let mut os = self.vm.os.lock().unwrap();
        let wanted = script
            .lines()
            .find_map(|line| line.strip_prefix("want='"))
            .and_then(|rest| rest.strip_suffix('\''))
            .map(str::to_owned);
        if let Some(wanted) = &wanted
            && os.unreleased_claude_versions.contains(wanted)
        {
            let line = format!("Claude Code {wanted} has not been released\n");
            session.extended_data(channel, 1, line.into_bytes())?;
            return finish(
                session,
                channel,
                b"",
                Some(crate::claude_code::UNRELEASED_EXIT),
            );
        }
        if os.install_stalls > 0 {
            os.install_stalls -= 1;
            session.data(channel, b"Setting up Claude Code...\n".to_vec())?;
            self.waiting.insert(channel, ());
            return Ok(());
        }
        if os.install_failures > 0 {
            os.install_failures -= 1;
            session.extended_data(
                channel,
                1,
                b"Download timed out: exceeded the total deadline\n".to_vec(),
            )?;
            return finish(session, channel, b"", Some(1));
        }
        if wanted.is_some() && !os.installs_leave_version {
            os.claude_version = wanted;
        }
        drop(os);
        let handle = session.handle();
        tokio::spawn(async move {
            tokio::time::sleep(STEP_DELAY).await;
            let _ = handle
                .data(channel, b"Claude Code successfully installed!\n".to_vec())
                .await;
            let _ = handle.exit_status_request(channel, 0).await;
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }
}

impl server::Handler for FakeGuest {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if user == self.vm.user && key.public_key.key_data() == self.client_key.key_data() {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let address = u16::try_from(port_to_connect)
            .ok()
            .and_then(|port| self.vm.os.lock().unwrap().tcp_services.get(&port).copied())
            .filter(|address| {
                matches!(host_to_connect, "localhost" | "127.0.0.1") && address.ip().is_loopback()
            });
        let Some(address) = address else {
            return Ok(());
        };
        let Ok(mut service) = tokio::net::TcpStream::connect(address).await else {
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut service).await;
        });
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cols: u32,
        _rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        let open_delay = {
            let mut os = self.vm.os.lock().unwrap();
            os.commands.push(command.clone());
            Some(os.desktop_open_delay)
                .filter(|delay| !delay.is_zero() && command.contains(DESKTOP_SESSION))
        };
        match open_delay {
            Some(delay) => {
                let handle = session.handle();
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let _ = handle.channel_success(channel).await;
                });
            }
            None => session.channel_success(channel)?,
        }
        if command == "sh -s" || command == "sudo -n sh -s" {
            self.scripts.insert(
                channel,
                Script {
                    text: None,
                    input: Vec::new(),
                    is_root: command.starts_with("sudo"),
                },
            );
            return Ok(());
        }
        if let Some(quoted) = command
            .strip_prefix("sudo -n sh -c ")
            .or_else(|| command.strip_prefix("sh -c "))
        {
            self.scripts.insert(
                channel,
                Script {
                    text: Some(unquote(quoted).concat()),
                    input: Vec::new(),
                    is_root: command.starts_with("sudo"),
                },
            );
            return Ok(());
        }
        self.launch_session(channel, &command, session)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(helper) = self.helpers.get_mut(&channel) {
            let is_stuck = self.vm.is_stuck();
            let written = helper.hear(&mut self.vm.os.lock().unwrap(), data, is_stuck);
            if !written.is_empty() {
                session.data(channel, written)?;
            }
        } else if let Some(program) = self.mcp.get(&channel) {
            let written = program.hear(data);
            if !written.is_empty() {
                session.data(channel, written)?;
            }
        } else if let Some(script) = self.scripts.get_mut(&channel) {
            script.input.extend_from_slice(data);
        } else if self.waiting.contains_key(&channel) && data.contains(&0x03) {
            self.waiting.remove(&channel);
            self.copying.remove(&channel);
            session.exit_signal_request(channel, Sig::INT, false, "", "")?;
            session.eof(channel)?;
            session.close(channel)?;
        } else if let Some(text) = self.copying.get(&channel) {
            let sequence = format!("\x1b]52;c;{}\x07copied\r\n", STANDARD.encode(text));
            session.data(channel, sequence.into_bytes())?;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // The query helper ends when its stdin does.
        if self.end_helper(channel) {
            return finish(session, channel, b"", Some(0));
        }
        if let Some(program) = self.mcp.remove(&channel) {
            return finish(session, channel, program.end().as_bytes(), Some(0));
        }
        if self.desktops.contains_key(&channel) {
            let (ignores, delay) = {
                let os = self.vm.os.lock().unwrap();
                (os.desktops_ignore_eof, os.desktop_end_delay)
            };
            if !ignores {
                let is_chrome = self.desktops.remove(&channel).unwrap_or(false);
                let (vm, handle) = (Arc::clone(&self.vm), session.handle());
                // Like the display program: the app stops, then the session exits.
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    vm.os.lock().unwrap().end_desktop(is_chrome);
                    let _ = handle.exit_status_request(channel, 0).await;
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                });
            }
            return Ok(());
        }
        let Some(script) = self.scripts.remove(&channel) else {
            return Ok(());
        };
        let (text, input) = match script.text {
            Some(text) => (text, script.input),
            None => (
                String::from_utf8_lossy(&script.input).into_owned(),
                Vec::new(),
            ),
        };
        let reply = guest_scripts::respond(
            &mut self.vm.os.lock().unwrap(),
            &text,
            &input,
            script.is_root,
            self.vm.is_stuck(),
        );
        if !reply.delay.is_zero() {
            let handle = session.handle();
            // Output first, like a long command that prints as it goes.
            tokio::spawn(async move {
                let _ = handle.data(channel, reply.stdout.into_bytes()).await;
                tokio::time::sleep(reply.delay).await;
                if reply.loses_connection {
                    let (reason, none) = (Disconnect::ConnectionLost, String::new());
                    let _ = handle.disconnect(reason, none.clone(), none).await;
                    return;
                }
                let _ = handle.exit_status_request(channel, reply.code).await;
                let _ = handle.eof(channel).await;
                let _ = handle.close(channel).await;
            });
            return Ok(());
        }
        finish_script(session, channel, &reply)?;
        if reply.powers_off {
            let vm = Arc::clone(&self.vm);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                vm.power_off();
            });
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.end_helper(channel);
        self.mcp.remove(&channel);
        if let Some(is_chrome) = self.desktops.remove(&channel) {
            self.vm.os.lock().unwrap().end_desktop(is_chrome);
        }
        Ok(())
    }

    async fn signal(
        &mut self,
        channel: ChannelId,
        signal: Sig,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.vm
            .os
            .lock()
            .unwrap()
            .signals
            .push(format!("{signal:?}"));
        self.copying.remove(&channel);
        if self.waiting.remove(&channel).is_some()
            || self.mcp.remove(&channel).is_some()
            || self.end_helper(channel)
        {
            session.exit_signal_request(channel, signal, false, "", "")?;
            session.eof(channel)?;
            session.close(channel)?;
        }
        Ok(())
    }
}

fn finish_script(
    session: &mut Session,
    channel: ChannelId,
    reply: &Reply,
) -> Result<(), russh::Error> {
    if !reply.stdout.is_empty() {
        session.data(channel, reply.stdout.clone().into_bytes())?;
    }
    if !reply.stderr.is_empty() {
        session.extended_data(channel, 1, reply.stderr.clone().into_bytes())?;
    }
    session.exit_status_request(channel, reply.code)?;
    session.eof(channel)?;
    session.close(channel)
}

fn finish(
    session: &mut Session,
    channel: ChannelId,
    stdout: &[u8],
    code: Option<u32>,
) -> Result<(), russh::Error> {
    if !stdout.is_empty() {
        session.data(channel, stdout.to_vec())?;
    }
    if let Some(code) = code {
        session.exit_status_request(channel, code)?;
    }
    session.eof(channel)?;
    session.close(channel)
}

/// Splits our own single-quoted command lines back into words.
fn unquote(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\'' => in_quotes = !in_quotes,
            '\\' if !in_quotes => current.push(chars.next().unwrap()),
            ' ' if !in_quotes => words.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    words.push(current);
    words
}
