//! Pages like a sign-in's in the account's browser, opened as the app's window does: one a program
//! in Linux asks for, as Claude Code does, and one the app asks for, as for Codex. They are ours,
//! and nobody answers at them: an official one is never opened. What their opening leaves of their
//! addresses in Linux is looked for afterwards (`traces`).

use std::time::{Duration, Instant};

use cm_client::DesktopTunnel;
use cm_proto::{OpenBrowser, method};

use super::account::Account;
use super::guest::Guest;
use super::served::Served;
use super::{part, seconds, traces};
use crate::chrome;
use crate::screen::Screen;

const INSTALL_LIMIT: Duration = Duration::from_secs(60 * 60);
const NOW_AND_THEN: Duration = Duration::from_secs(10);
const PAGE_LIMIT: Duration = Duration::from_secs(60);
/// For the browser to say of itself what it has to.
const SETTLE: Duration = Duration::from_secs(20);
/// For its window, on a computer that has much to do.
const WINDOW_LIMIT: Duration = Duration::from_secs(90);
const GLANCE: Duration = Duration::from_secs(1);
const INSTALLED: &str = "dpkg-query -W -f '${db:Status-Abbrev}' google-chrome-stable 2>/dev/null";

/// Who asks for a page, and what is told from its address: as long as what proves who asked.
pub const PAGES: [(&str, &str); 2] = [
    (
        "the page a program in Linux asks for",
        "cm-walk-page-that-a-program-in-linux-asks-for",
    ),
    (
        "the page the app asks for",
        "cm-walk-page-that-the-app-itself-has-asked-for",
    ),
];

/// By the daemon that is served, in the account it is served for.
pub async fn on_a_served_daemon() {
    let title = "pages like a sign-in's, by the daemon that is served";
    let served = Served::find("browser", title).await;
    let saved = served.home.saved().expect("serve an account first");
    let account = Account::watch(served.options.clone(), saved.account, &served.report).await;
    let guest = account.guest(served.home.share());
    part(&served.report, "pages in the browser", async {
        account.start().await?;
        opens(&account, &guest).await?;
        traces::search_linux(&served.report, &guest, &PAGES).await
    })
    .await;
    drop(account);
    served.report.finish();
}

/// Whether the account has its browser already.
pub async fn is_installed(guest: &Guest) -> Result<bool, String> {
    Ok(guest.sh(&format!("{INSTALLED} || true")).await? == "ii")
}

/// How long it took until the account has its browser.
pub async fn is_there(guest: &Guest) -> Result<Duration, String> {
    guest
        .until_says(INSTALLED, "ii", NOW_AND_THEN, INSTALL_LIMIT)
        .await
}

/// Opens the browser as the app does, has it asked for both pages, and closes it.
pub async fn opens(account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &account.report;
    let waited = is_there(guest).await?;
    report.line(format!("the browser is there after {}", seconds(waited)));
    let id = account.id.to_string();
    let mut tunnel = chrome::open(&account.options, &id, report).await?;
    let mut screen = Screen::default();
    let hello = tunnel.control().send_input(Screen::hello()).await;
    hello.map_err(|error| format!("greeting the browser: {error}"))?;
    let [in_linux, in_app] = PAGES.map(|(_, told)| page(told));

    guest.sh(&format!("\"$BROWSER\" '{in_linux}'")).await?;
    let first = goes_on(&mut tunnel, &mut screen, &in_linux).await?;
    let asked = OpenBrowser {
        instance: account.id,
        url: Some(in_app.clone()),
    };
    let opened = account.window.call::<method::BrowserOpen>(asked).await;
    opened.map_err(|error| format!("asking for a page: {error}"))?;
    let second = goes_on(&mut tunnel, &mut screen, &in_app).await?;

    let began = Instant::now();
    let mut came = None;
    while came.is_none() && began.elapsed() < WINDOW_LIMIT {
        chrome::play(&mut tunnel, &mut screen, GLANCE, |_| false).await?;
        let is_ours = windows(&screen).any(|name| name.contains("localhost"));
        came = is_ours.then(|| seconds(began.elapsed()));
    }
    chrome::play(&mut tunnel, &mut screen, SETTLE, |_| false).await?;
    report.check(
        "the browser opens a page a program asks for, and one the app asks for",
        first && second && came.is_some(),
        format!(
            "{first}, {second}; windows {:?}, ours after {came:?}",
            windows(&screen).collect::<Vec<_>>()
        ),
    );
    chrome::close(tunnel, report).await;
    Ok(())
}

/// What its windows are called; one may be named after the whole address.
fn windows(screen: &Screen) -> impl Iterator<Item = &str> {
    let names = screen.titles.values();
    names.filter_map(|name| name.split('?').next())
}

/// Plays the window until `url` has come and gone on to the browser.
async fn goes_on(
    tunnel: &mut DesktopTunnel,
    screen: &mut Screen,
    url: &str,
) -> Result<bool, String> {
    let mut is_here = false;
    let playing = chrome::play(tunnel, screen, PAGE_LIMIT, |found| {
        is_here |= found == Some(url);
        is_here
    });
    playing.await?;
    Ok(is_here)
}

fn page(told: &str) -> String {
    format!("http://localhost:54545/oauth/authorize?client_id=cm-walk&code_challenge={told}")
}
