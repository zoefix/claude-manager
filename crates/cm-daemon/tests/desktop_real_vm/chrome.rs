//! Google Chrome in the account's Linux, the account's only browser on macOS (docs/browser.md):
//! installed and wired after setup; what Linux opens (`xdg-open`, `$BROWSER`) and what the
//! app opens (`browser.open`) reaches the account's Chrome stream, played here as the app's
//! desktop windows play it; a localhost redirect reaches a listener inside Linux; and no
//! browser starts on this Mac. The only outside page asked for is on example.com.

use std::path::Path;
use std::time::{Duration, Instant};

use cm_client::{Client, ConnectOptions, DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_desktop_wire::ToGuest;
use cm_model::InstanceId;
use cm_proto::{
    BrowserState, DesktopApp, DesktopWanted, ErrorCode, Event, InstanceTarget, OpenBrowser, method,
};

use crate::daemon::ChainDaemon;
use crate::home::{ACCOUNT_NAME, Home};
use crate::linux;
use crate::report::Report;
use crate::screen::Screen;

/// A later boot of an account that has no Chrome yet installs it in the background.
const INSTALL_LIMIT: Duration = Duration::from_secs(20 * 60);
const OPEN_LIMIT: Duration = Duration::from_secs(20 * 60);
const PAGE_LIMIT: Duration = Duration::from_secs(3 * 60);
const WANTED_LIMIT: Duration = Duration::from_secs(20);
const GONE_LIMIT: Duration = Duration::from_secs(30);
const LISTEN_LIMIT: Duration = Duration::from_secs(10 * 60);
const PORT: u16 = 54545;
const HITS: &str = "cm-callback.log";
const STOP: &str = "cm-callback.stop";

/// As Claude Code's sign-in page asks: its answer comes back to a port inside Linux.
const OAUTH: &str = "https://example.com/oauth/authorize?client_id=cm-test&response_type=code\
    &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=cm-oauth";

/// The listener a sign-in's redirect would reach, on Linux's own localhost. Writes what it got
/// into the shared folder.
const LISTENER: &str = r#"rm -f cm-callback.log cm-callback.stop
exec python3 -I - <<'PY'
import os, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        with open("cm-callback.log", "a") as log:
            log.write("%s\t%s\n" % (self.path, self.headers.get("User-Agent", "")))
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b'<h1 style="font-size:96px">cm callback</h1>')

    def log_message(self, *args):
        pass

server = ThreadingHTTPServer(("127.0.0.1", 54545), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
open("cm-callback.log", "a").close()
deadline = time.time() + 590
while time.time() < deadline and not os.path.exists("cm-callback.stop"):
    time.sleep(0.5)
PY"#;

/// What setup and the wiring leave in Linux. Each line is `name=value`.
const FACTS: &str = r#"printf 'package=%s\n' "$(dpkg-query -W -f='${db:Status-Status} ${Version}' google-chrome-stable 2>/dev/null)"
printf 'program=%s\n' "$(test -x /usr/bin/google-chrome-stable && echo yes)"
printf 'marker=%s\n' "$(cat /etc/cm/browser 2>/dev/null)"
printf 'defaults=%s\n' "$(grep -E '^(x-scheme-handler/https?|text/html)=' /etc/xdg/mimeapps.list 2>/dev/null | tr '\n' ' ')"
printf 'entry=%s\n' "$(grep '^Exec=' /usr/share/applications/cm-open-url.desktop 2>/dev/null)"
printf 'policy=%s\n' "$(tr -d ' \n' < /etc/opt/chrome/policies/managed/claude-manager.json 2>/dev/null)"
printf 'browser=%s\n' "$BROWSER"
printf 'xdgopen=%s\n' "$(command -v xdg-open)"
printf 'alternative=%s\n' "$(readlink -f /usr/bin/x-www-browser 2>/dev/null)"
printf 'sources=%s\n' "$(grep -ls 'dl\.google\.com/linux/chrome' /etc/apt/sources.list.d/* 2>/dev/null | tr '\n' ' ')""#;

/// Chrome's processes; the path is put together so the script never matches itself.
const PROCESSES: &str = r#"c="/opt/google"; c="$c/chrome/chrome"
for p in /proc/[0-9]*; do
  a=$(tr '\0' ' ' 2>/dev/null <"$p/cmdline") || continue
  case "$a" in "$c"*) printf '%s %.160s\n' "${p#/proc/}" "$a";; esac
done"#;

/// Everything about Chrome, on the running account `account`.
pub async fn check(
    daemon: &ChainDaemon,
    client: &Client,
    home: &Home,
    report: &Report,
    account: InstanceId,
) {
    let share = home.share();
    if !installed(daemon, &share, report).await {
        return;
    }
    wiring(daemon, &share, report).await;
    let before = processes(daemon, &share).await;
    report.check(
        "Chrome is not running before anything asks for it",
        before.is_empty(),
        before.replace('\n', "; "),
    );

    let _ = std::fs::remove_file(share.join(HITS));
    let _ = std::fs::remove_file(share.join(STOP));
    let listener = {
        let share = share.clone();
        let options = daemon.options();
        tokio::spawn(
            async move { linux::sh_within(&options, &share, LISTENER, LISTEN_LIMIT).await },
        )
    };
    if !until(Duration::from_secs(30), || share.join(HITS).is_file()).await {
        report.check(
            "the callback listener in Linux starts",
            false,
            "no log file",
        );
        return;
    }
    pages(
        daemon,
        client,
        &share,
        report,
        account,
        &home.aux.join("frames"),
    )
    .await;
    let _ = std::fs::write(share.join(STOP), b"");
    match tokio::time::timeout(Duration::from_secs(30), listener).await {
        Ok(Ok(ran)) => report.line(format!("listener ended: {:?} {}", ran.status, ran.output)),
        other => report.line(format!("listener did not end: {:?}", other.map(|_| ()))),
    }
    let _ = std::fs::remove_file(share.join(STOP));

    // Once the window is closed, nothing of Chrome stays on (BackgroundModeEnabled=false).
    let deadline = Instant::now() + GONE_LIMIT;
    let mut left = processes(daemon, &share).await;
    while !left.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
        left = processes(daemon, &share).await;
    }
    report.check(
        "Chrome ends with its window session",
        left.is_empty(),
        left.replace('\n', "; "),
    );
    no_browser_on_this_mac(client, home, report, account).await;
}

async fn installed(daemon: &ChainDaemon, share: &Path, report: &Report) -> bool {
    let started = Instant::now();
    let mut waited = false;
    loop {
        let ran = linux::sh(&daemon.options(), share, FACTS).await;
        let package = fact(&ran.output, "package");
        if package.starts_with("installed ") && fact(&ran.output, "program") == "yes" {
            report.check(
                "google-chrome-stable is installed",
                true,
                format!(
                    "{package}; {}",
                    if waited {
                        format!("after {:.0} s more", started.elapsed().as_secs_f64())
                    } else {
                        "there when asked".to_owned()
                    }
                ),
            );
            return true;
        }
        if started.elapsed() >= INSTALL_LIMIT {
            return report.check(
                "google-chrome-stable is installed",
                false,
                format!("{package:?} ({:?}) {}", ran.status, ran.output),
            );
        }
        if !waited {
            report.line("Google Chrome is not there yet; waiting for the background install");
            waited = true;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

async fn wiring(daemon: &ChainDaemon, share: &Path, report: &Report) {
    let ran = linux::sh(&daemon.options(), share, FACTS).await;
    report.line(format!("Linux:\n{}", ran.output));
    let is = |name: &str, wanted: &str| fact(&ran.output, name) == wanted;
    report.check(
        "the marker says chrome",
        is("marker", "chrome"),
        fact(&ran.output, "marker"),
    );
    let defaults = fact(&ran.output, "defaults");
    report.check(
        "our opener is the default for web pages, never Chrome itself",
        [
            "x-scheme-handler/http=cm-open-url.desktop",
            "x-scheme-handler/https=cm-open-url.desktop",
            "text/html=cm-open-url.desktop",
        ]
        .iter()
        .all(|line| defaults.contains(line))
            && !defaults.contains("google-chrome")
            && is("entry", "Exec=/usr/local/libexec/cm/open-url %u"),
        format!("{defaults}; {}", fact(&ran.output, "entry")),
    );
    report.check(
        "BROWSER and x-www-browser are our opener",
        is("browser", "/usr/local/libexec/cm/open-url")
            && is("alternative", "/usr/local/libexec/cm/open-url")
            && !fact(&ran.output, "xdgopen").is_empty(),
        format!(
            "BROWSER={}, xdg-open={}, x-www-browser={}",
            fact(&ran.output, "browser"),
            fact(&ran.output, "xdgopen"),
            fact(&ran.output, "alternative")
        ),
    );
    report.check(
        "Chrome's managed policy is in place",
        fact(&ran.output, "policy").contains("\"BackgroundModeEnabled\":false"),
        fact(&ran.output, "policy"),
    );
    report.check(
        "one apt source for Chrome, ours",
        fact(&ran.output, "sources").trim() == "/etc/apt/sources.list.d/cm-google-chrome.list",
        fact(&ran.output, "sources"),
    );
}

/// A page waits for Chrome, Chrome opens, and further pages reach it.
async fn pages(
    daemon: &ChainDaemon,
    client: &Client,
    share: &Path,
    report: &Report,
    account: InstanceId,
    frames: &Path,
) {
    let watcher = Client::connect(&daemon.options()).await.unwrap();
    let mut events = watcher.subscribe(Some(account.to_string())).await.unwrap();
    // Only Linux asked: the app is offered Chrome rather than told to open it.
    let wanted = DesktopWanted {
        instance: account,
        app: DesktopApp::Chrome,
        from_guest: true,
    };

    // No Chrome stream yet: the page waits and the app is asked for one.
    let first = format!("http://localhost:{PORT}/callback?code=cm-first");
    open_in_linux(daemon, share, report, "xdg-open", &first).await;
    let asked = tokio::time::timeout(WANTED_LIMIT, async {
        while let Some(event) = events.next_event().await {
            if matches!(event, Event::DesktopWanted(found) if found == wanted) {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    report.check("desktop.wanted asks for Chrome", asked, format!("{asked}"));
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    report.check(
        "the snapshot lists the wanted Chrome",
        snapshot.desktop_wanted.contains(&wanted),
        format!("{:?}", snapshot.desktop_wanted),
    );

    let mut tunnel = match open(&daemon.options(), ACCOUNT_NAME, report).await {
        Ok(tunnel) => tunnel,
        Err(error) => {
            report.check("Chrome's display session opens", false, error);
            return;
        }
    };
    let mut screen = Screen::default();
    if let Err(error) = tunnel.control().send_input(Screen::hello()).await {
        report.check("Chrome's display session opens", false, error);
        return;
    }
    reaches(
        &mut tunnel,
        &mut screen,
        share,
        report,
        "the waiting page",
        &first,
        true,
    )
    .await;
    report.check(
        "Chrome's window and frames arrive",
        screen.first_window.is_some() && screen.frames >= 2,
        format!(
            "hello {:?}, {} frames, windows {}, messages {:?}",
            screen.hello,
            screen.frames,
            screen.describe(),
            screen.kinds
        ),
    );
    let running = processes(daemon, share).await;
    report.check(
        "Chrome runs in Linux",
        !running.is_empty(),
        running.lines().next().unwrap_or("none"),
    );

    // Chrome runs: a page goes straight to its stream.
    open_in_linux(daemon, share, report, "\"$BROWSER\"", OAUTH).await;
    reaches(
        &mut tunnel,
        &mut screen,
        share,
        report,
        "the sign-in page",
        OAUTH,
        false,
    )
    .await;
    let second = format!("http://localhost:{PORT}/callback?code=cm-second");
    open_in_linux(daemon, share, report, "xdg-open", &second).await;
    reaches(
        &mut tunnel,
        &mut screen,
        share,
        report,
        "a page while Chrome runs",
        &second,
        true,
    )
    .await;

    // The app's own browser button and link clicks.
    let host = format!("http://localhost:{PORT}/callback?code=cm-host");
    let opened = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: account,
            url: Some(host.clone()),
        })
        .await;
    report.check(
        "browser.open starts no browser on this Mac",
        opened
            .as_ref()
            .is_ok_and(|status| status.state == BrowserState::Stopped),
        format!("{:?}", opened.map(|status| status.state)),
    );
    reaches(
        &mut tunnel,
        &mut screen,
        share,
        report,
        "browser.open's page",
        &host,
        true,
    )
    .await;

    // A few seconds more, so the picture shows the page rather than its first blank frame.
    let _ = play(&mut tunnel, &mut screen, Duration::from_secs(10), |_| false).await;
    for picture in screen.save(frames, "chrome") {
        report.line(format!("Chrome picture {}", picture.display()));
    }
    close(tunnel, report).await;
}

/// As a program in Linux would, without a terminal.
async fn open_in_linux(
    daemon: &ChainDaemon,
    share: &Path,
    report: &Report,
    opener: &str,
    url: &str,
) {
    let ran = linux::sh(&daemon.options(), share, &format!("{opener} '{url}' 2>&1")).await;
    report.check(
        &format!("{opener} hands the link on"),
        ran.status.is_some_and(|status| status.shell_code() == 0)
            && !ran.output.contains("Open this link"),
        format!("{:?} {}", ran.status, ran.output),
    );
}

/// `url` reaches the stream unchanged, the app passes it to Chrome, and for a localhost one
/// (`is_local`) Chrome's request reaches the listener inside Linux.
async fn reaches(
    tunnel: &mut DesktopTunnel,
    screen: &mut Screen,
    share: &Path,
    report: &Report,
    what: &str,
    url: &str,
    is_local: bool,
) {
    let path = url
        .find("/callback?")
        .filter(|_| is_local)
        .map(|at| url[at..].to_owned());
    let mut links = Vec::new();
    let ended = play(tunnel, screen, PAGE_LIMIT, |found| {
        if let Some(link) = found {
            links.push(link.to_owned());
        }
        links.iter().any(|link| link == url)
    })
    .await;
    report.check(
        &format!("{what} reaches the Chrome stream unchanged"),
        links.iter().any(|link| link == url),
        format!("{links:?} {ended:?}"),
    );
    let Some(path) = path else {
        return;
    };
    let hit = || {
        std::fs::read_to_string(share.join(HITS))
            .unwrap_or_default()
            .lines()
            .find(|line| line.split('\t').next() == Some(path.as_str()))
            .map(str::to_owned)
    };
    let deadline = Instant::now() + PAGE_LIMIT;
    while (hit().is_none() || screen.frames < 2) && Instant::now() < deadline {
        // Frames have to be acknowledged for Chrome to keep drawing.
        if let Err(error) = play(tunnel, screen, Duration::from_secs(1), |_| false).await {
            report.line(format!("{what}: {error}"));
            break;
        }
    }
    let found = hit();
    report.check(
        &format!("{what}: Chrome's request reaches localhost inside Linux"),
        found
            .as_deref()
            .is_some_and(|line| line.contains("Chrome/")),
        format!("{found:?}"),
    );
}

/// Answers Linux as the app would, passing each page on to Chrome, until `done` (told of each
/// page) says so or `limit` passes.
pub async fn play(
    tunnel: &mut DesktopTunnel,
    screen: &mut Screen,
    limit: Duration,
    mut done: impl FnMut(Option<&str>) -> bool,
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
                    if done(None) {
                        return Ok(());
                    }
                }
                Some(DesktopEvent::OpenUri(url) | DesktopEvent::GuestUri(url)) => {
                    let message = ToGuest::OpenPage { url: url.clone() };
                    let bytes = cm_desktop_wire::encode(&message, b"")
                        .map_err(|error| format!("encoding a page: {error}"))?;
                    control
                        .send_input(bytes.into())
                        .await
                        .map_err(|error| format!("passing a page on: {error}"))?;
                    if done(Some(&url)) {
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
    tokio::time::timeout(limit, playing).await.unwrap_or(Ok(()))
}

/// `desktop.open` for the Chrome of `account`, as the app does it, up to Ready.
pub async fn open(
    options: &ConnectOptions,
    account: &str,
    report: &Report,
) -> Result<DesktopTunnel, String> {
    let started = Instant::now();
    let busy_until = started + Duration::from_secs(30);
    let mut tunnel = loop {
        match open_desktop_app(options, account, DesktopApp::Chrome).await {
            Ok(tunnel) => break tunnel,
            Err(error) if error.code == ErrorCode::Busy && Instant::now() < busy_until => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(error) => return Err(format!("refused: {} {error}", error.code)),
        }
    };
    tokio::time::timeout(OPEN_LIMIT, async {
        loop {
            match tunnel.next_event().await {
                Some(DesktopEvent::Ready) => return Ok(()),
                Some(DesktopEvent::Progress(phase)) => {
                    report.line(format!("chrome: starting, {phase:?}"));
                }
                Some(DesktopEvent::Installing(_)) => {}
                Some(DesktopEvent::Failed(error)) => {
                    return Err(format!("failed before Ready: {} {error}", error.code));
                }
                other => return Err(format!("before Ready: {other:?}")),
            }
        }
    })
    .await
    .map_err(|_| "not Ready in time".to_owned())??;
    report.line(format!(
        "chrome: Ready after {:.1} s",
        started.elapsed().as_secs_f64()
    ));
    Ok(tunnel)
}

/// Closes the window as the app does.
pub async fn close(mut tunnel: DesktopTunnel, report: &Report) {
    tunnel.control().close().await.ok();
    let ended = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(event) = tunnel.next_event().await {
            if matches!(event, DesktopEvent::Exit(_) | DesktopEvent::Failed(_)) {
                break;
            }
        }
    })
    .await;
    report.check(
        "chrome: closing ends the stream",
        ended.is_ok(),
        format!("{ended:?}"),
    );
}

/// The account's browser on this Mac stays stopped, and no process of one belongs to this
/// run's folder. (A development build carries no browser core, so `browser.open` answering
/// "stopped" with the page in Chrome is the telling check.)
async fn no_browser_on_this_mac(
    client: &Client,
    home: &Home,
    report: &Report,
    account: InstanceId,
) {
    let status = client
        .call::<method::BrowserStatusGet>(InstanceTarget {
            instance: account.to_string(),
        })
        .await;
    report.check(
        "browser.status reports stopped",
        status
            .as_ref()
            .is_ok_and(|status| status.state == BrowserState::Stopped),
        format!("{:?}", status.map(|status| status.state)),
    );
    let root = home.root.display().to_string();
    let listing = cm_platform::std_child_output(
        std::process::Command::new("ps").args(["-axww", "-o", "command="]),
    )
    .map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let ours: Vec<String> = listing
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter(|line| {
            line.contains(&root)
                && (line.contains("--user-data-dir") || line.contains("cm-browser-launcher"))
        })
        .map(|line| line.chars().take(200).collect())
        .collect();
    report.check(
        "no browser process of this run on this Mac",
        listing.is_ok() && ours.is_empty(),
        if ours.is_empty() {
            "none".to_owned()
        } else {
            ours.join("; ")
        },
    );
}

async fn processes(daemon: &ChainDaemon, share: &Path) -> String {
    linux::sh(&daemon.options(), share, PROCESSES).await.output
}

fn fact<'a>(output: &'a str, name: &str) -> &'a str {
    output
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .map_or("", str::trim)
}

async fn until(limit: Duration, met: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !met() {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    true
}
