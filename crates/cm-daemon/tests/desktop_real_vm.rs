//! `desktop.open` end to end through a real daemon on a throwaway VM (docs/claude-desktop.md).
//! The daemon runs in this process with the real runtime (the installed app's VM helper and
//! QEMU, through links), unchecked membership and secrets in memory; the display program comes
//! from the guest build; the account's proxy is cm-instance's dev SOCKS server, which dials out
//! from this Mac. Everything lives in `$CM_CHAIN_HOME`, never in the app's own data. Manual and
//! slow (a first run downloads Claude Code and Claude Desktop), so ignored:
//!
//! ```text
//! export CARGO_TARGET_DIR=$PWD/target/agent-shell CARGO_BUILD_JOBS=4 TMPDIR=/private/tmp/cmch/
//! export CM_CHAIN_HOME=/Volumes/Data/Developer/.cache/cmdesk-chain
//! export CM_VMHELPER=$CM_CHAIN_HOME/chain/vm/MacOS/cm-vmhelper
//! cargo build -p cm-instance --example dev_socks
//! # a fresh account, Claude Desktop installed through the daemon, opened, closed, opened again
//! cargo test -p cm-daemon --features fake --test desktop_real_vm -- --ignored --nocapture opens
//! # Google Chrome as that account's browser (`chrome.rs`); without CM_CHAIN_REUSE on a fresh one
//! CM_CHAIN_REUSE=1 cargo test -p cm-daemon --features fake --test desktop_real_vm -- --ignored --nocapture google_chrome
//! # that account's daemon for the app (CM_HOME=$CM_CHAIN_HOME CM_PROFILE=dev), until Ctrl-C or
//! # `touch $CM_CHAIN_HOME/chain/stop`; without an account the person makes theirs in the app
//! cargo test -p cm-daemon --features fake --test desktop_real_vm -- --ignored --nocapture serve
//! ```
//!
//! OpenAI's Codex in an account has its own tests in `codex/mod.rs`.
//!
//! `scripts/macos/guest-chrome-e2e.sh` runs these steps with their settings.
//!
//! The base image must already be in `$CM_CHAIN_HOME/components/linux` (cloned with `cp -c`).
//! `CM_CHAIN_DISPLAY` names another display program, `CM_CHAIN_APP` another app to take the
//! VM programs from, `CM_CHAIN_SOCKS_PORT` another proxy port (21095), `CM_CHAIN_LOG` the log
//! filter of `chain/daemon-*.log`. `CM_CHAIN_REUSE=1` keeps the last run's account.
//!
//! `CM_CHAIN_STALL_REPRO="--bandwidth 16000"` checks the retry after a stalled download: the
//! fresh account finishes its first-time setup at full speed, then the proxy gets that shaping
//! until the daemon logs that Claude Desktop's download stalled, and runs unshaped from then
//! on, so the next attempt must finish the installation.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

#[path = "desktop_real_vm/chrome.rs"]
mod chrome;
#[path = "desktop_real_vm/codex/mod.rs"]
mod codex;
mod common;
#[path = "desktop_real_vm/daemon.rs"]
mod daemon;
#[path = "desktop_real_vm/features.rs"]
mod features;
#[path = "desktop_real_vm/home.rs"]
mod home;
#[path = "desktop_real_vm/keyrings.rs"]
mod keyrings;
#[path = "desktop_real_vm/linux.rs"]
mod linux;
#[path = "desktop_real_vm/report.rs"]
mod report;
#[path = "desktop_real_vm/screen.rs"]
mod screen;
#[path = "desktop_real_vm/socks.rs"]
mod socks;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_client::{Client, ConnectOptions, DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_model::InstanceId;
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::{
    AddFolder, BootPhase, CredentialsChange, DeleteInstance, DesktopApp, DesktopInstallProgress,
    ErrorCode, Event, FrontChange, InstanceState, NewInstance, NewProxy, ProxyPatch,
    ResourcesPatch, SetupProgress, SetupState, SetupStep, StartInstance, StopInstance, UpdateProxy,
    method,
};

use crate::daemon::ChainDaemon;
use crate::home::{ACCOUNT_NAME, Home, Saved};
use crate::keyrings::Keyrings;
use crate::report::{Report, megabytes, rate};
use crate::screen::Screen;
use crate::socks::DevSocks;

/// Booting, first-time setup and the installation together; the install alone may take two
/// hours before cm-instance gives up.
const OPEN_LIMIT: Duration = Duration::from_secs(3 * 60 * 60);
const FIRST_FRAME_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long frames keep coming and being acknowledged after the first, so the pictures show
/// what Claude Desktop drew rather than its first blank frame.
const SETTLE: Duration = Duration::from_secs(30);
const CLOSE_LIMIT: Duration = Duration::from_secs(20);
/// An installed Claude Desktop on a running account opens without downloading.
const REOPEN_LIMIT: Duration = Duration::from_secs(60);
/// The same on a stopped account, which boots first.
const COLD_LIMIT: Duration = Duration::from_secs(3 * 60);
const STOP_LIMIT: Duration = Duration::from_secs(90);
const PROGRESS_EVERY: Duration = Duration::from_secs(15);
const MADE_PASSWORD: &str = "made a keyring password for Claude Desktop";
const STALLED: &str = "the Claude Desktop download stalled";
/// First-time setup before the shaped installation, at full speed.
const SETUP_LIMIT: Duration = Duration::from_secs(30 * 60);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Claude Desktop; see the module docs"]
async fn opens_claude_desktop_from_scratch_then_reuses_it() {
    let home = Home::from_env();
    let report = Arc::new(Report::create(
        &home.aux.join("chain-report.txt"),
        "desktop.open through a real daemon",
    ));
    let log = home.aux.join("daemon-chain.log");
    logging(&log);
    let socks = prepare(&home, &report).await;
    let secrets = Arc::new(MemoryStore::new());
    let is_reused = std::env::var_os("CM_CHAIN_REUSE").is_some();
    // A reused account's Linux keyring may exist already, made with the saved password.
    let given = is_reused && give_saved_password(&home, &secrets);
    let daemon = ChainDaemon::launch(&home, Arc::clone(&secrets)).await;
    let client = daemon.client().await;
    report.line(format!(
        "daemon listening at {}",
        daemon.paths.socket().display()
    ));
    let account = if is_reused {
        reused_account(&home, &client, &socks, &report).await
    } else {
        fresh_account(&home, &client, &socks, &report).await
    };
    let setup = Arc::new(Mutex::new(Vec::new()));
    let watcher = tokio::spawn(watch_account(
        daemon.options(),
        account,
        Arc::clone(&report),
        Arc::clone(&setup),
    ));
    let key = account.to_string();
    let frames = home.aux.join("frames");
    let repro = std::env::var("CM_CHAIN_STALL_REPRO")
        .ok()
        .filter(|shaping| !shaping.trim().is_empty());
    let unshaping = match &repro {
        Some(shaping) => {
            set_up_first(&client, &report).await;
            socks.restart(shaping).await;
            report.line(format!(
                "dev proxy shaped with {shaping:?} for the installation"
            ));
            Some(tokio::spawn(unshape_after_stall(
                Arc::clone(&socks),
                log.clone(),
                Arc::clone(&report),
            )))
        }
        None => None,
    };

    // From scratch: the account starts, Claude Desktop installs, its first window shows.
    let opened = open(&daemon, &report, "first").await;
    if let Some(unshaping) = unshaping {
        unshaping.abort();
        let stalled = count_in(&log, STALLED);
        let refused = count_in(&log, "lock was locked");
        report.check(
            "after a stalled download the next attempt installs Claude Desktop",
            opened.is_ok() && stalled >= 1 && refused == 0,
            format!(
                "{stalled} stalls, {refused} dpkg lock refusals, opened: {}",
                opened.is_ok()
            ),
        );
        if let Ok(first) = &opened {
            report.line(install_timeline(first, &log));
        }
    }
    match opened {
        Ok(first) => {
            check_first(
                &report,
                &first,
                &setup.lock().unwrap(),
                &frames,
                is_reused,
                repro.is_some(),
                count_in(&log, STALLED),
            );
            let password = secrets.desktop_keyring(&key).unwrap();
            let is_password = password
                .as_deref()
                .is_some_and(|password| is_hex_password(password));
            report.check(
                "the keyring password is made in the secret store",
                is_password,
                format!(
                    "{} bytes",
                    password.as_deref().map_or(0, |password| password.len())
                ),
            );
            if let Some(password) = &password {
                home.save_password(password);
            }
            linux_processes(&daemon, &home, &report, "first session", true).await;
            features::inspect(
                &daemon.options(),
                &home.share(),
                &report,
                &home.aux.join("linux-features.txt"),
            )
            .await;
            close(first, &report, "first").await;
            linux_processes(&daemon, &home, &report, "after the first session", false).await;

            // Installed now: no download, the same password; at once on the running account,
            // then after a cold start as a click on a stopped account would do it.
            open_installed(&daemon, &home, &report, &secrets, account, "second", false).await;
            stop_account(&client, &report).await;
            open_installed(&daemon, &home, &report, &secrets, account, "cold", true).await;
        }
        Err(error) => {
            report.check("the first opening", false, error);
            apt_processes(&daemon, &home, &report).await;
        }
    }

    watcher.abort();
    drop(client);
    let stopped = daemon.stop().await;
    report.check(
        "the daemon stops with its account",
        stopped.is_ok(),
        format!("{stopped:?}"),
    );
    let made = count_in(&log, MADE_PASSWORD);
    let expected = usize::from(!given);
    report.check(
        "the keyring password was made once at most",
        made == expected,
        format!("{made} times (expected {expected}) in {}", log.display()),
    );
    finish(&report, &socks, &log).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Google Chrome; see the module docs"]
async fn google_chrome_is_the_accounts_browser() {
    let home = Home::from_env();
    let report = Arc::new(Report::create(
        &home.aux.join("chrome-report.txt"),
        "Google Chrome in the account's Linux",
    ));
    let log = home.aux.join("daemon-chrome.log");
    logging(&log);
    let socks = prepare(&home, &report).await;
    let secrets = Arc::new(MemoryStore::new());
    let is_reused = std::env::var_os("CM_CHAIN_REUSE").is_some();
    if is_reused {
        give_saved_password(&home, &secrets);
    }
    let daemon = ChainDaemon::launch(&home, Arc::clone(&secrets)).await;
    let client = daemon.client().await;
    let account = if is_reused {
        reused_account(&home, &client, &socks, &report).await
    } else {
        fresh_account(&home, &client, &socks, &report).await
    };
    let setup = Arc::new(Mutex::new(Vec::new()));
    let watcher = tokio::spawn(watch_account(
        daemon.options(),
        account,
        Arc::clone(&report),
        Arc::clone(&setup),
    ));
    if is_reused {
        // Linux set up before: starting it is enough.
        let started = client
            .call::<method::InstanceStart>(StartInstance {
                instance: ACCOUNT_NAME.into(),
                wait: true,
            })
            .await;
        report.check(
            "the account starts",
            started.is_ok(),
            format!("{:?}", started.map(|_| "running")),
        );
    } else {
        set_up_first(&client, &report).await;
    }
    chrome::check(&daemon, &client, &home, &report, account).await;
    report.line(format!(
        "Chrome install warnings in the daemon log: {}",
        count_in(&log, "cannot install Google Chrome")
    ));
    watcher.abort();
    drop(client);
    let stopped = daemon.stop().await;
    report.check(
        "the daemon stops with its account",
        stopped.is_ok(),
        format!("{stopped:?}"),
    );
    finish(&report, &socks, &log).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "keeps a real daemon running for the app until stopped; see the module docs"]
async fn serve_for_the_app() {
    let home = Home::from_env();
    let report = Arc::new(Report::create(
        &home.aux.join("serve-report.txt"),
        "a real daemon for the app",
    ));
    let log = home.aux.join("daemon-serve.log");
    logging(&log);
    let saved = home.saved();
    let socks = prepare(&home, &report).await;
    let secrets = Arc::new(MemoryStore::new());
    let password = home.saved_password();
    give_saved_password(&home, &secrets);
    let keyrings = Keyrings::new(&home);
    let given = keyrings.give(&secrets);
    report.line(format!("keyring passwords kept by an earlier run: {given}"));
    let daemon = ChainDaemon::launch(&home, Arc::clone(&secrets)).await;
    let client = daemon.client().await;
    let keeper = tokio::spawn(keyrings.keep(daemon.client().await, Arc::clone(&secrets)));
    let stop_file = home.aux.join("stop");
    let _ = std::fs::remove_file(&stop_file);
    let socket = daemon.paths.socket();
    let watcher = match &saved {
        Some(saved) => {
            client
                .call::<method::ProxyUpdate>(UpdateProxy {
                    id: saved.proxy,
                    // A copy of a home may run its proxy on another port (`CM_CHAIN_SOCKS_PORT`).
                    patch: ProxyPatch {
                        port: Some(socks.port),
                        ..ProxyPatch::default()
                    },
                    credentials: CredentialsChange::Set(socks.credentials()),
                    front: FrontChange::Keep,
                })
                .await
                .unwrap();
            report.line(format!(
                "ready: account {} ({ACCOUNT_NAME}) on {}; keyring password {}",
                saved.command,
                socket.display(),
                if password.is_some() {
                    "given"
                } else {
                    "not saved yet"
                }
            ));
            Some(tokio::spawn(watch_account(
                daemon.options(),
                saved.account,
                Arc::clone(&report),
                Arc::default(),
            )))
        }
        None => {
            report.line(format!(
                "ready: no account of this tool's on {}; make one in the app",
                socket.display()
            ));
            None
        }
    };
    report.line(format!(
        "app: CM_HOME={} CM_PROFILE=dev CM_DAEMON_BIN=/usr/bin/false <target folder>/debug/claude-manager",
        home.root.display()
    ));
    report.line(format!("stop: Ctrl-C or touch {}", stop_file.display()));
    let limit = std::env::var("CM_CHAIN_SERVE_MINUTES")
        .ok()
        .and_then(|minutes| minutes.parse::<u64>().ok())
        .map_or(Duration::MAX, |minutes| Duration::from_secs(minutes * 60));
    let why = tokio::select! {
        _ = tokio::signal::ctrl_c() => "Ctrl-C",
        () = until_exists(&stop_file) => "the stop file",
        () = daemon.until_ended() => "the app stopped it",
        () = tokio::time::sleep(limit) => "the time limit",
    };
    report.line(format!("stopping after {why}"));
    let _ = std::fs::remove_file(&stop_file);
    if let Some(saved) = &saved {
        let now = secrets.desktop_keyring(&saved.account.to_string()).unwrap();
        report.check(
            "the keyring password stayed the one Linux knows",
            password.is_none() || now.as_deref().map(Vec::as_slice) == password.as_deref(),
            if now.is_none() { "none yet" } else { "present" },
        );
    }
    if let Some(watcher) = watcher {
        watcher.abort();
    }
    keeper.abort();
    drop(client);
    let stopped = daemon.stop().await;
    report.check(
        "the daemon stops with its account",
        stopped.is_ok(),
        format!("{stopped:?}"),
    );
    finish(&report, &socks, &log).await;
}

/// The image, the VM programs and the proxy, as both tests need them.
async fn prepare(home: &Home, report: &Report) -> Arc<DevSocks> {
    let image = home.check_image();
    let (display, digest) = home.prepare_programs();
    report.line(format!(
        "base image {image}; display program {} (sha256 {digest})",
        display.display()
    ));
    let socks = DevSocks::start(&home.aux).await;
    report.line(format!(
        "dev proxy on 127.0.0.1:{} (pid {:?}, DNS over HTTPS: {})",
        socks.port,
        socks.pid().await,
        socks.is_dns_over_https
    ));
    Arc::new(socks)
}

async fn finish(report: &Report, socks: &DevSocks, log: &Path) {
    let destinations = socks.destinations();
    report.line(format!(
        "the dev proxy was asked for {} connections; daemon log {}",
        destinations.len(),
        log.display()
    ));
    socks.stop().await;
    let ours = child_processes();
    report.check(
        "no helper, QEMU or proxy of this run is left",
        ours.is_empty(),
        if ours.is_empty() {
            "none".to_owned()
        } else {
            ours.join("; ")
        },
    );
    report.finish();
}

/// The previous run's account (and only it) goes; a new one gets the dev proxy and a shared
/// folder, through which the checks run commands in Linux.
async fn fresh_account(
    home: &Home,
    client: &Client,
    socks: &DevSocks,
    report: &Report,
) -> InstanceId {
    let existing = client.call::<method::InstanceList>(()).await.unwrap();
    for view in existing
        .iter()
        .filter(|view| view.instance.name.as_str() == ACCOUNT_NAME)
    {
        let command = view.instance.command();
        let deleted = client
            .call::<method::InstanceDelete>(DeleteInstance {
                id: view.instance.id,
                confirm: command.clone(),
                delete_proxy: true,
            })
            .await;
        report.line(format!(
            "removed the previous run's account {command}: {:?}",
            deleted.map(|()| "ok")
        ));
    }
    home.forget();
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Chain dev proxy".into(),
            host: "127.0.0.1".into(),
            port: socks.port,
            credentials: Some(socks.credentials()),
            link: None,
            front: None,
        })
        .await
        .unwrap()
        .id;
    let created = client
        .call::<method::InstanceCreate>(NewInstance {
            name: ACCOUNT_NAME.into(),
            proxy_id: Some(proxy),
            color: None,
            timezone: Some("UTC".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
    let account = created.instance.id;
    client
        .call::<method::FolderAdd>(AddFolder {
            path: home.share().to_str().unwrap().into(),
            instances: vec![account.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    let command = created.instance.command();
    report.line(format!(
        "new account {command} ({account}), {} MiB, {} CPUs",
        created.instance.resources.memory_mib, created.instance.resources.cpus
    ));
    home.save(&Saved {
        account,
        command,
        proxy,
    });
    account
}

/// The keychain keeps the keyring password across daemon runs; memory secrets need the saved
/// one given again. True when there was one.
fn give_saved_password(home: &Home, secrets: &MemoryStore) -> bool {
    let (Some(saved), Some(password)) = (home.saved(), home.saved_password()) else {
        return false;
    };
    secrets
        .set_desktop_keyring(&saved.account.to_string(), &password)
        .unwrap();
    true
}

/// The last run's account as it was left, with this run's proxy password; for continuing an
/// installation that did not finish (`CM_CHAIN_REUSE`).
async fn reused_account(
    home: &Home,
    client: &Client,
    socks: &DevSocks,
    report: &Report,
) -> InstanceId {
    let saved = home
        .saved()
        .expect("CM_CHAIN_REUSE needs an account from an earlier run");
    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id: saved.proxy,
            patch: ProxyPatch {
                port: Some(socks.port),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Set(socks.credentials()),
            front: FrontChange::Keep,
        })
        .await
        .unwrap();
    report.line(format!(
        "reusing account {} ({})",
        saved.command, saved.account
    ));
    saved.account
}

/// apt and dpkg processes in Linux with their parents, after an installation failed.
async fn apt_processes(daemon: &ChainDaemon, home: &Home, report: &Report) {
    // The names are put together at run time so the script never matches itself.
    let script = r#"a="ap"; a="${a}t-get"; d="dp"; d="${d}kg"
for p in /proc/[0-9]*; do
  c=$(tr '\0' ' ' 2>/dev/null <"$p/cmdline") || continue
  case "$c" in
    *"$a"*|*"$d"*)
      parent=$(cut -d' ' -f4 "$p/stat")
      printf '%s (parent %s) %.120s\n' "${p#/proc/}" "$parent" "$c";;
  esac
done
ls -l /var/cache/apt/archives/partial 2>/dev/null | tail -n +2 | awk '{ print $5, $9 }'"#;
    let ran = linux::sh(&daemon.options(), &home.share(), script).await;
    report.line(format!(
        "apt and dpkg in Linux after the failure ({:?}):\n{}",
        ran.status, ran.output
    ));
}

/// Starts the account and waits for its first-time setup (Claude Code among it) to end.
async fn set_up_first(client: &Client, report: &Report) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: ACCOUNT_NAME.into(),
            wait: true,
        })
        .await
        .unwrap();
    let setup = tokio::time::timeout(SETUP_LIMIT, async {
        loop {
            let views = client.call::<method::InstanceList>(()).await.unwrap();
            let setup = views
                .into_iter()
                .find(|view| view.instance.name.as_str() == ACCOUNT_NAME)
                .and_then(|view| view.status.setup);
            if let Some(found @ (SetupState::Done | SetupState::Failed { .. })) = setup {
                return found;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await;
    report.line(format!(
        "first-time setup before the installation: {setup:?}"
    ));
}

/// Takes the shaping off the proxy as soon as the daemon gives up on a stalled download, so
/// the attempt after it can finish.
async fn unshape_after_stall(socks: Arc<DevSocks>, log: std::path::PathBuf, report: Arc<Report>) {
    while count_in(&log, STALLED) == 0 {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    socks.restart("").await;
    report.line("the daemon logged a stalled download; the dev proxy runs unshaped from now on");
}

/// The installation as `Installing` events and the daemon's log tell it: each attempt's start,
/// how far it got, and the stall.
fn install_timeline(first: &Opened, log: &Path) -> String {
    let mut lines = vec!["installation timeline (since the request):".to_owned()];
    let mut previous: Option<&DesktopInstallProgress> = None;
    let mut attempt = 0;
    for (at, progress) in &first.installing {
        let is_new = previous.is_none_or(|before| progress.received < before.received);
        if is_new {
            if let Some(before) = previous {
                lines.push(format!(
                    "    attempt {attempt} reached {}",
                    megabytes(before.received)
                ));
            }
            attempt += 1;
            lines.push(format!(
                "  {:>7.1} s attempt {attempt} starts",
                at.as_secs_f64()
            ));
        }
        previous = Some(progress);
    }
    if let (Some(last), Some((at, _))) = (previous, first.installing.last()) {
        lines.push(format!(
            "  {:>7.1} s attempt {attempt} at {} of {}",
            at.as_secs_f64(),
            megabytes(last.received),
            last.total.map_or_else(|| "?".to_owned(), megabytes)
        ));
    }
    lines.push(format!(
        "  {:>7.1} s Ready",
        first.ready_after.as_secs_f64()
    ));
    let text = std::fs::read_to_string(log).unwrap_or_default();
    for line in text.lines().filter(|line| {
        line.contains(STALLED)
            || line.contains("trying again")
            || line.contains("cm-desktop-apt")
            || line.contains("Claude Desktop is installed")
    }) {
        lines.push(format!(
            "  log: {}",
            line.chars().take(260).collect::<String>()
        ));
    }
    lines.join("\n")
}

/// What one `desktop.open` showed.
struct Opened {
    tunnel: DesktopTunnel,
    phases: Vec<BootPhase>,
    /// Since the request, with what the download had reached.
    installing: Vec<(Duration, DesktopInstallProgress)>,
    ready_after: Duration,
    screen: Screen,
}

/// Opens Claude Desktop as the app does, then plays the app's windows until the first
/// toplevel frame and a while after it.
async fn open(daemon: &ChainDaemon, report: &Report, label: &str) -> Result<Opened, String> {
    let started = Instant::now();
    let mut tunnel = request(&daemon.options()).await?;
    report.line(format!("{label}: desktop.open accepted"));
    let mut phases = Vec::new();
    let mut installing: Vec<(Duration, DesktopInstallProgress)> = Vec::new();
    let mut printed: Option<(Instant, u64)> = None;
    let ready = tokio::time::timeout(OPEN_LIMIT, async {
        loop {
            match tunnel.next_event().await {
                Some(DesktopEvent::Progress(phase)) => {
                    report.line(format!("{label}: starting, {phase:?}"));
                    phases.push(phase);
                }
                Some(DesktopEvent::Installing(progress)) => {
                    installing.push((started.elapsed(), progress));
                    let now = Instant::now();
                    if printed.is_none_or(|(at, _)| now - at >= PROGRESS_EVERY) {
                        let speed = printed.map_or_else(String::new, |(at, bytes)| {
                            format!(
                                ", {}",
                                rate(progress.received.saturating_sub(bytes), now - at)
                            )
                        });
                        report.line(format!(
                            "{label}: installing, {} of {}{speed}",
                            megabytes(progress.received),
                            progress.total.map_or_else(|| "?".to_owned(), megabytes)
                        ));
                        printed = Some((now, progress.received));
                    }
                }
                Some(DesktopEvent::Ready) => return Ok(()),
                Some(DesktopEvent::Bytes(bytes)) if bytes.is_empty() => {}
                Some(DesktopEvent::Bytes(_)) => return Err("bytes before Ready".to_owned()),
                Some(DesktopEvent::OpenUri(_) | DesktopEvent::GuestUri(_)) => {}
                Some(DesktopEvent::Exit(status)) => {
                    return Err(format!("ended before Ready: {status:?}"));
                }
                Some(DesktopEvent::Failed(error)) => {
                    return Err(format!("failed before Ready: {} {error}", error.code));
                }
                None => return Err("the stream ended before Ready".to_owned()),
            }
        }
    })
    .await
    .map_err(|_| format!("not Ready within {} minutes", OPEN_LIMIT.as_secs() / 60))?;
    if let Some((at, last)) = installing.last() {
        report.line(format!(
            "{label}: installing, last {} of {} at {:.1} s",
            megabytes(last.received),
            last.total.map_or_else(|| "?".to_owned(), megabytes),
            at.as_secs_f64()
        ));
    }
    ready?;
    let ready_after = started.elapsed();
    report.line(format!(
        "{label}: Ready after {:.1} s",
        ready_after.as_secs_f64()
    ));
    let mut screen = Screen::default();
    let control = tunnel.control();
    control
        .send_input(Screen::hello())
        .await
        .map_err(|error| format!("sending hello: {error}"))?;
    let shown = play(&mut tunnel, &mut screen, FIRST_FRAME_LIMIT, true).await;
    if let Err(error) = shown {
        return Err(format!(
            "{error}; seen {:?}, windows {}",
            screen.kinds,
            screen.describe()
        ));
    }
    report.line(format!(
        "{label}: first toplevel frame {:.1} s after Ready ({:.1} s after the request); hello {:?}",
        screen
            .first_frame
            .map_or(0.0, |at| (at - started).as_secs_f64()
                - ready_after.as_secs_f64()),
        screen
            .first_frame
            .map_or(0.0, |at| (at - started).as_secs_f64()),
        screen.hello
    ));
    let settled = play(&mut tunnel, &mut screen, SETTLE, false).await;
    if let Err(error) = settled {
        return Err(format!("after the first frame: {error}"));
    }
    Ok(Opened {
        tunnel,
        phases,
        installing,
        ready_after,
        screen,
    })
}

/// Opens Claude Desktop again once it is installed: nothing downloads, the keyring password
/// stays, and its processes in Linux end with the session. `is_cold` when the account is
/// stopped and boots first.
async fn open_installed(
    daemon: &ChainDaemon,
    home: &Home,
    report: &Report,
    secrets: &MemoryStore,
    account: InstanceId,
    label: &str,
    is_cold: bool,
) {
    let key = account.to_string();
    let before = secrets.desktop_keyring(&key).unwrap();
    let opened = match open(daemon, report, label).await {
        Ok(opened) => opened,
        Err(error) => {
            report.check(&format!("{label}: opening"), false, error);
            return;
        }
    };
    report.check(
        &format!("{label}: installs nothing"),
        opened.installing.is_empty(),
        format!("{} progress events", opened.installing.len()),
    );
    if is_cold {
        report.check(
            &format!("{label}: the account starts first"),
            !opened.phases.is_empty(),
            format!("{:?}", opened.phases),
        );
    }
    let limit = if is_cold { COLD_LIMIT } else { REOPEN_LIMIT };
    report.check(
        &format!("{label}: Ready in time"),
        opened.ready_after < limit,
        format!(
            "Ready after {:.1} s (limit {} s)",
            opened.ready_after.as_secs_f64(),
            limit.as_secs()
        ),
    );
    check_screen(report, label, &opened, &home.aux.join("frames"));
    let after = secrets.desktop_keyring(&key).unwrap();
    report.check(
        &format!("{label}: reuses the keyring password"),
        after.is_some() && after == before,
        "the stored value is unchanged",
    );
    close(opened, report, label).await;
    let when = format!("after the {label} session");
    linux_processes(daemon, home, report, &when, false).await;
}

/// Stops the account as the app's stop button does and waits until it is down.
async fn stop_account(client: &Client, report: &Report) {
    let started = Instant::now();
    let asked = client
        .call::<method::InstanceStop>(StopInstance {
            instance: ACCOUNT_NAME.into(),
            force: false,
        })
        .await;
    let stopped = tokio::time::timeout(STOP_LIMIT, async {
        loop {
            let views = client.call::<method::InstanceList>(()).await.unwrap();
            let is_stopped = views.iter().any(|view| {
                view.instance.name.as_str() == ACCOUNT_NAME
                    && matches!(view.status.state, InstanceState::Stopped)
            });
            if is_stopped {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await;
    report.check(
        "the account stops",
        asked.is_ok() && stopped.is_ok(),
        format!(
            "{:?} after {:.1} s",
            asked.map(|_| "asked"),
            started.elapsed().as_secs_f64()
        ),
    );
}

/// `desktop.open`, waiting while the daemon still holds the account's previous one.
async fn request(options: &ConnectOptions) -> Result<DesktopTunnel, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match open_desktop_app(options, ACCOUNT_NAME, DesktopApp::Claude).await {
            Ok(tunnel) => return Ok(tunnel),
            Err(error) if error.code == ErrorCode::Busy && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(error) => return Err(format!("desktop.open refused: {} {error}", error.code)),
        }
    }
}

/// Answers Linux as the app would, until the first toplevel frame (`until_frame`) or `limit`.
async fn play(
    tunnel: &mut DesktopTunnel,
    screen: &mut Screen,
    limit: Duration,
    until_frame: bool,
) -> Result<(), String> {
    let control = tunnel.control();
    let playing = async {
        loop {
            match tunnel.next_event().await {
                Some(DesktopEvent::Bytes(bytes)) => {
                    for answer in screen.receive(&bytes)? {
                        control
                            .send_input(answer)
                            .await
                            .map_err(|error| format!("answering Linux: {error}"))?;
                    }
                    if until_frame && screen.first_frame.is_some() {
                        return Ok(());
                    }
                }
                Some(DesktopEvent::Exit(status)) => {
                    return Err(format!("the session ended: {status:?}"));
                }
                Some(DesktopEvent::Failed(error)) => {
                    return Err(format!("the session failed: {} {error}", error.code));
                }
                None => return Err("the stream ended".to_owned()),
                Some(_) => {}
            }
        }
    };
    match tokio::time::timeout(limit, playing).await {
        Ok(result) => result,
        Err(_) if until_frame => Err(format!("no toplevel frame within {} s", limit.as_secs())),
        Err(_) => Ok(()),
    }
}

fn check_first(
    report: &Report,
    first: &Opened,
    setup: &[(Duration, SetupStep, SetupProgress)],
    frames: &Path,
    is_reused: bool,
    was_running: bool,
    stalls: usize,
) {
    report.check(
        "Progress events while the account starts",
        was_running || !first.phases.is_empty(),
        format!("{:?}", first.phases),
    );
    let downloaded: Vec<&(Duration, DesktopInstallProgress)> = first
        .installing
        .iter()
        .filter(|(_, progress)| progress.received > 0)
        .collect();
    // Each attempt counts from zero again; only an attempt after a stall may start over.
    let restarts = downloaded
        .windows(2)
        .filter(|pair| pair[1].1.received < pair[0].1.received)
        .count();
    let grows = restarts <= stalls;
    let total = first
        .installing
        .iter()
        .find_map(|(_, progress)| progress.total);
    let speed = match (downloaded.first(), downloaded.last()) {
        (Some((from, first_seen)), Some((to, last_seen))) if to > from => {
            rate(last_seen.received - first_seen.received, *to - *from)
        }
        _ => "n/a".to_owned(),
    };
    let install_time = match (first.installing.first(), first.installing.last()) {
        (Some((from, _)), Some((to, _))) => {
            format!("{:.1} min", (*to - *from).as_secs_f64() / 60.0)
        }
        _ => "n/a".to_owned(),
    };
    // A reused account may have finished its installation in an earlier run.
    let is_installed = is_reused && first.installing.is_empty();
    report.check(
        "Installing progress with growing byte counts",
        is_installed || (downloaded.len() >= 2 && grows && total.is_some()),
        format!(
            "{} events, {} with bytes, {restarts} restarts after {stalls} stalls, last {} of {}, total known: {}, average {speed}, installing for {install_time}",
            first.installing.len(),
            downloaded.len(),
            downloaded
                .last()
                .map_or_else(|| "0".to_owned(), |(_, progress)| megabytes(progress.received)),
            total.map_or_else(|| "?".to_owned(), megabytes),
            total.is_some()
        ),
    );
    report.line(format!(
        "Claude Code download (setup): {}",
        setup_speed(setup, SetupStep::ClaudeCode)
    ));
    report.line(format!(
        "Debian packages (setup): {}",
        setup_speed(setup, SetupStep::Packages)
    ));
    report.check(
        "Ready",
        true,
        format!(
            "{:.1} min after the request",
            first.ready_after.as_secs_f64() / 60.0
        ),
    );
    check_screen(report, "first", first, frames);
}

fn check_screen(report: &Report, label: &str, opened: &Opened, frames: &Path) {
    let screen = &opened.screen;
    let version = screen.hello.as_ref().and_then(|(_, app)| app.clone());
    report.check(
        &format!("{label}: hello from Linux with the app version"),
        screen
            .hello
            .as_ref()
            .is_some_and(|(wire, _)| *wire == cm_desktop_wire::VERSION)
            && version.is_some(),
        format!("{:?}", screen.hello),
    );
    report.check(
        &format!("{label}: a window and frames, each acknowledged"),
        screen.first_window.is_some() && screen.frames >= 2,
        format!(
            "{} frames ({}), windows {}, messages {:?}",
            screen.frames,
            megabytes(screen.frame_bytes),
            screen.describe(),
            screen.kinds
        ),
    );
    let pictures = screen.save(frames, label);
    report.line(format!(
        "{label}: pictures {}",
        pictures
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ));
}

/// Closes the window as the app does; the stream ends and the daemon lets the account go.
async fn close(opened: Opened, report: &Report, label: &str) {
    let Opened { mut tunnel, .. } = opened;
    let started = Instant::now();
    tunnel.control().close().await.ok();
    let ended = tokio::time::timeout(CLOSE_LIMIT, async {
        loop {
            match tunnel.next_event().await {
                None => return "the stream closed".to_owned(),
                Some(DesktopEvent::Exit(status)) => return format!("exit {status:?}"),
                Some(DesktopEvent::Failed(error)) => {
                    return format!("failed {} {error}", error.code);
                }
                Some(_) => {}
            }
        }
    })
    .await;
    report.check(
        &format!("{label}: closing ends the stream"),
        ended.is_ok(),
        format!(
            "{} after {:.1} s",
            ended.as_deref().unwrap_or("still open"),
            started.elapsed().as_secs_f64()
        ),
    );
}

/// Claude Desktop's processes in Linux: there while a session is open, gone soon after.
async fn linux_processes(
    daemon: &ChainDaemon,
    home: &Home,
    report: &Report,
    when: &str,
    expected: bool,
) {
    // The names are put together at run time so the script never matches itself.
    let script = r#"d="cm-desktop"; d="$d-display"; e="claude"; e="$e-desktop"
for p in /proc/[0-9]*; do
  c=$(tr '\0' ' ' 2>/dev/null <"$p/cmdline") || continue
  case "$c" in *"$d"*|*"$e"*) printf '%s %.100s\n' "${p#/proc/}" "$c";; esac
done
ls "$HOME/.local/share/keyrings" 2>/dev/null | tr '\n' ' '"#;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let ran = linux::sh(&daemon.options(), &home.share(), script).await;
        let mut lines: Vec<&str> = ran.output.lines().collect();
        let keyrings = lines.pop().unwrap_or_default().to_owned();
        let found = lines.len();
        let settled = (found > 0) == expected;
        if settled || Instant::now() >= deadline {
            report.check(
                &format!("Claude Desktop's processes in Linux {when}"),
                settled && ran.status.is_some(),
                format!(
                    "{found} processes ({}); keyrings: {keyrings}; {:?}",
                    lines
                        .iter()
                        .take(4)
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" | "),
                    ran.status
                ),
            );
            return;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// The account's state and first-time setup as the app's overview sees them.
async fn watch_account(
    options: ConnectOptions,
    account: InstanceId,
    report: Arc<Report>,
    setup: Arc<Mutex<Vec<(Duration, SetupStep, SetupProgress)>>>,
) {
    let Ok(client) = Client::connect(&options).await else {
        return;
    };
    let Ok(mut events) = client.subscribe(Some(account.to_string())).await else {
        return;
    };
    let (mut state, mut step) = (String::new(), String::new());
    let mut printed: Option<Instant> = None;
    while let Some(event) = events.next_event().await {
        let Event::InstanceStatus(change) = event else {
            continue;
        };
        if change.instance != account {
            continue;
        }
        let now_state = format!("{:?}", change.status.state);
        if now_state != state {
            report.line(format!("account: {now_state}"));
            state = now_state;
        }
        let Some(found) = &change.status.setup else {
            continue;
        };
        let (now_step, progress) = match found {
            SetupState::Running { step, progress } => (
                format!("{step:?}"),
                progress.map(|progress| (*step, progress)),
            ),
            other => (format!("{other:?}"), None),
        };
        if now_step != step {
            report.line(format!("setup: {now_step}"));
            step = now_step;
        }
        if let Some((running, progress)) = progress {
            setup
                .lock()
                .unwrap()
                .push((report.elapsed(), running, progress));
            if printed.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
                report.line(format!(
                    "setup {running:?}: try {}, {} received, {}/s now{}",
                    progress.attempt,
                    megabytes(u64::from(progress.bytes)),
                    megabytes(u64::from(progress.bytes_per_second)),
                    progress.total.map_or_else(String::new, |total| format!(
                        ", total {}",
                        megabytes(u64::from(total))
                    ))
                ));
                printed = Some(Instant::now());
            }
        }
    }
}

/// Average download speed of one setup step's last try.
fn setup_speed(samples: &[(Duration, SetupStep, SetupProgress)], wanted: SetupStep) -> String {
    let Some(attempt) = samples
        .iter()
        .filter(|(_, step, _)| *step == wanted)
        .map(|(_, _, progress)| progress.attempt)
        .max()
    else {
        return "not seen".to_owned();
    };
    let tries: Vec<_> = samples
        .iter()
        .filter(|(_, step, progress)| *step == wanted && progress.attempt == attempt)
        .collect();
    let (Some(first), Some(last)) = (tries.first(), tries.last()) else {
        return "not seen".to_owned();
    };
    let bytes = u64::from(last.2.bytes.saturating_sub(first.2.bytes));
    let peak = tries
        .iter()
        .map(|(_, _, progress)| progress.bytes_per_second)
        .max()
        .unwrap_or(0);
    format!(
        "try {attempt}: {} in {:.1} min, average {}, peak {}/s",
        megabytes(u64::from(last.2.bytes)),
        (last.0 - first.0).as_secs_f64() / 60.0,
        rate(bytes, last.0 - first.0),
        megabytes(u64::from(peak))
    )
}

fn is_hex_password(password: &[u8]) -> bool {
    password.len() == 64
        && password
            .iter()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

fn logging(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let filter = std::env::var("CM_CHAIN_LOG").unwrap_or_else(|_| {
        "info,cm_daemon::streams::desktop=debug,cm_instance::desktop=debug".to_owned()
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .try_init();
}

fn count_in(path: &Path, needle: &str) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

async fn until_exists(path: &Path) {
    while !path.exists() {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// This process's children that are still running, by pid and program.
fn child_processes() -> Vec<String> {
    let output = cm_platform::std_child_output(std::process::Command::new("pgrep").args([
        "-l",
        "-P",
        &std::process::id().to_string(),
    ]));
    output
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
