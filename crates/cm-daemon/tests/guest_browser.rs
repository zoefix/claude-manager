//! Google Chrome in the accounts' Linux, their browser on a Mac, with the simulated runtime:
//! everything that would open a page in an account's browser reaches that account's Chrome
//! stream, and this computer's browser is never used.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{Client, DesktopEvent, DesktopTunnel, EventStream, open_desktop_app};
use cm_model::{InstanceId, LoginRequestId};
use cm_platform::SecretStore;
use cm_proto::{
    BrowserState, CodexSignInWay, DesktopApp, DesktopWanted, ErrorCode, Event, InstanceTarget,
    LoginBrowser, LoginOutcome, LoginRequest, OpenBrowser, OpenBrowserFile, SetupState,
    StartInstance, StopInstance, method,
};
use common::codex::{Work, stop};
use common::{TestDaemon, WAIT, canonical, eventually, next_event, ready_instance, share};
use sha2::{Digest, Sha256};

const SIGN_IN: &str = "https://claude.ai/oauth/authorize?code=true&state=STATE\
    &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback";
/// What the person opens the browser for by themselves, and what a program in Linux does.
const PERSONS: &str = "https://example.com/persons";
const PROGRAMS: &str = "https://example.com/programs";

async fn account(client: &Client, name: &str) -> InstanceId {
    ready_instance(client, name).await.instance.id
}

/// Starts the account and waits until its Linux is set up.
async fn set_up(client: &Client, id: InstanceId) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: id.to_string(),
            })
            .await
            .unwrap();
        view.status.setup == Some(SetupState::Done)
    })
    .await;
}

async fn wanted(client: &Client) -> Vec<DesktopWanted> {
    client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .desktop_wanted
}

fn chrome(instance: InstanceId) -> DesktopWanted {
    DesktopWanted {
        instance,
        app: DesktopApp::Chrome,
        from_guest: false,
    }
}

/// What only a program in the account's Linux asked for.
fn chrome_for_linux(instance: InstanceId) -> DesktopWanted {
    DesktopWanted {
        from_guest: true,
        ..chrome(instance)
    }
}

async fn open(client: &Client, id: InstanceId, url: Option<&str>) -> BrowserState {
    client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: id,
            url: url.map(str::to_owned),
        })
        .await
        .unwrap()
        .state
}

async fn desktop(daemon: &TestDaemon, id: InstanceId, app: DesktopApp) -> DesktopTunnel {
    // The daemon may still be letting go of the stream before.
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut tunnel = loop {
        match open_desktop_app(&daemon.options(), &id.to_string(), app).await {
            Ok(tunnel) => break tunnel,
            Err(error) if error.code == ErrorCode::Busy => {
                assert!(tokio::time::Instant::now() < deadline, "still open");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error}"),
        }
    };
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                other => panic!("{app} did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    tunnel
}

/// The links the stream was given before it echoed `marker` back.
async fn links_until(tunnel: &mut DesktopTunnel, marker: &'static str) -> Vec<String> {
    tunnel
        .control()
        .send_input(Bytes::from_static(marker.as_bytes()))
        .await
        .unwrap();
    let mut links = Vec::new();
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        while !String::from_utf8_lossy(&seen).contains(marker) {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => links.push(link),
                DesktopEvent::Bytes(bytes) => seen.extend_from_slice(&bytes),
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    links
}

/// Reads the stream until its bytes hold `wanted`, keeping the links that came meanwhile.
async fn links_before(tunnel: &mut DesktopTunnel, wanted: &[u8]) -> Vec<String> {
    let mut links = Vec::new();
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        while !seen.windows(wanted.len()).any(|window| window == wanted) {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => links.push(link),
                DesktopEvent::Bytes(bytes) => seen.extend_from_slice(&bytes),
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    links
}

/// What the simulated session answers to the keyring password it was given first.
fn greeting(password: &[u8]) -> Vec<u8> {
    let digest: String = Sha256::digest(password)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("keyring {digest}\n").into_bytes()
}

async fn next_link(tunnel: &mut DesktopTunnel) -> String {
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => return link,
                DesktopEvent::Bytes(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn an_accounts_pages_open_in_google_chrome_inside_its_linux() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let mut events = client.subscribe(None).await.unwrap();
    let data = daemon.paths.data_dir();

    // No stream yet: the page waits and the app is asked, also for whoever starts later.
    let page = "https://example.com/one";
    assert_eq!(open(&client, id, Some(page)).await, BrowserState::Stopped);
    let event = next_event(&mut events, |event| {
        matches!(event, Event::DesktopWanted(_))
    })
    .await;
    assert_eq!(event, Event::DesktopWanted(chrome(id)));
    assert_eq!(wanted(&client).await, [chrome(id)]);
    eventually(|| async { !daemon.apps.requested().is_empty() }).await;

    // Google Chrome starts the account, gets the password of the account's keyring first, as
    // Claude Desktop does, and then what waited.
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    let password = daemon
        .secrets
        .desktop_keyring(&id.to_string())
        .unwrap()
        .expect("made for its first opening");
    let mut links = links_before(&mut browser, &greeting(&password)).await;
    if links.is_empty() {
        links.push(next_link(&mut browser).await);
    }
    assert_eq!(links, [page]);
    assert!(wanted(&client).await.is_empty());
    assert_eq!(
        cm_daemon::testing::chrome_launch(data, id).unwrap(),
        [
            "/usr/local/libexec/cm/cm-chrome-session",
            "--buttons",
            "hidden"
        ]
    );
    let busy = open_desktop_app(&daemon.options(), "Work", DesktopApp::Chrome)
        .await
        .err()
        .unwrap();
    assert_eq!(busy.code, ErrorCode::Busy);
    assert_eq!(busy.param("app"), Some("chrome"));

    // Claude Desktop runs beside it, under its own claim, with the same keyring.
    let mut claude = desktop(&daemon, id, DesktopApp::Claude).await;
    assert!(
        links_before(&mut claude, &greeting(&password))
            .await
            .is_empty()
    );

    // A running Google Chrome takes pages at once, the same one again too.
    let again = "http://localhost:3000/";
    open(&client, id, Some(again)).await;
    open(&client, id, Some(again)).await;
    assert_eq!(
        links_until(&mut browser, "marker-one").await,
        [again, again]
    );
    assert!(wanted(&client).await.is_empty());

    // Programs in Linux: web pages to Google Chrome, claude:// back to Claude Desktop, and
    // nothing else anywhere.
    for link in [
        "file:///etc/passwd",
        "mailto:someone@example.com",
        "javascript:alert(1)",
        "https://user:secret@example.com/",
        "claude://login/callback?code=one",
        "https://example.com/from-linux",
    ] {
        cm_daemon::testing::browse_from_linux(data, id, link).unwrap();
    }
    assert_eq!(
        links_until(&mut browser, "marker-two").await,
        ["https://example.com/from-linux"]
    );
    assert_eq!(
        links_until(&mut claude, "marker-three").await,
        ["claude://login/callback?code=one"]
    );

    // A loop there cannot flood the browser.
    for number in 0..20 {
        let link = format!("https://example.com/{number}");
        cm_daemon::testing::browse_from_linux(data, id, &link).unwrap();
    }
    assert_eq!(links_until(&mut browser, "marker-four").await.len(), 4);

    // This computer's browser has nothing to do with the account.
    let status = client
        .call::<method::BrowserStatusGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(status.state, BrowserState::Stopped);
    let extension = client
        .call::<method::BrowserClaudeExtension>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert!(!extension.is_installed);

    browser.control().close().await.unwrap();
    claude.control().close().await.unwrap();
}

#[tokio::test]
async fn only_a_file_of_the_accounts_folders_opens_in_its_google_chrome() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let folder = tempfile::tempdir().unwrap();
    let root = canonical(folder.path());
    let site = root.join("site");
    std::fs::create_dir(&site).unwrap();
    std::fs::write(site.join("a b.html"), b"x").unwrap();
    std::fs::write(root.join("private.html"), b"x").unwrap();
    std::os::unix::fs::symlink(root.join("private.html"), site.join("out.html")).unwrap();
    share(&client, &site, id).await;
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;

    let open_file = |path: PathBuf| {
        client.call::<method::BrowserOpenFile>(OpenBrowserFile {
            instance: id,
            path: path.to_str().unwrap().to_owned(),
        })
    };
    let address = format!("file://{}/a%20b.html", site.display());
    for refused in [
        root.join("private.html"),
        site.join("out.html"),
        site.join("gone.html"),
        site.clone(),
        PathBuf::from(&address),
    ] {
        let error = open_file(refused.clone()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{refused:?}");
    }
    // Nor does anybody get a file by its address.
    let by_address = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: id,
            url: Some(address.clone()),
        })
        .await
        .unwrap_err();
    assert_eq!(by_address.code, ErrorCode::InvalidRequest);

    let status = open_file(site.join("a b.html")).await.unwrap();
    assert_eq!(status.state, BrowserState::Stopped);
    assert_eq!(links_until(&mut browser, "marker").await, [address]);
    browser.control().close().await.unwrap();
}

#[tokio::test]
async fn a_page_waiting_for_google_chrome_goes_when_the_account_stops() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    set_up(&client, id).await;
    open(&client, id, None).await;
    assert_eq!(wanted(&client).await, [chrome(id)]);
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    assert!(wanted(&client).await.is_empty());
}

#[tokio::test]
async fn a_sign_in_from_a_terminal_keeps_claude_codes_redirect_and_opens_in_linux() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();

    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, SIGN_IN),
        Some(true)
    );
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(request.url, SIGN_IN, "its listener is inside Linux");
    // Shown there, so there is nothing left to hand on.
    let Event::LoginFinished(finished) = next_event(&mut events, |event| {
        matches!(event, Event::LoginFinished(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(finished.request_id, request.request_id);
    assert_eq!(finished.outcome, LoginOutcome::Dismissed);

    // Any other page a program asks for is no sign-in.
    let page = "http://example.com/docs";
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, page),
        Some(false)
    );
    // Only Linux asked: the app offers Chrome rather than opening it by itself.
    eventually(|| async { wanted(&client).await == [chrome_for_linux(id)] }).await;
    assert!(
        client
            .call::<method::SystemSnapshot>(())
            .await
            .unwrap()
            .logins
            .is_empty()
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    assert_eq!(links_until(&mut browser, "marker").await, [SIGN_IN, page]);
    // Any program in Linux may ask for a sign-in: its page never takes the focus, so Linux
    // cannot pull the keyboard to itself.
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, SIGN_IN),
        Some(true)
    );
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));
    browser.control().close().await.unwrap();
}

/// A page the person asked for may take the focus; one a program in Linux asked for may not.
#[tokio::test]
async fn pages_say_who_asked_for_them_and_linux_cannot_flood_sign_ins() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;

    open(&client, id, Some("https://example.com/person")).await;
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::OpenUri(_)
    ));
    cm_daemon::testing::browse_from_linux(data, id, "https://example.com/linux").unwrap();
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));

    // Only an authorization page is a sign-in; the rest of those sites are ordinary pages.
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, "https://claude.ai/new"),
        Some(false)
    );
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));
    let accepted = (0..20)
        .filter(|number| {
            let url = format!("{SIGN_IN}&n={number}");
            cm_daemon::testing::open_from_terminal(data, id, &url) == Some(true)
        })
        .count();
    assert_eq!(accepted, 5);
    browser.control().close().await.unwrap();
}

/// The next that is told of a sign-in asked for.
async fn asked(events: &mut EventStream) -> LoginRequest {
    match next_event(events, |event| matches!(event, Event::LoginRequested(_))).await {
        Event::LoginRequested(request) => request,
        other => panic!("{other:?}"),
    }
}

/// How the next sign-in that ends does.
async fn finished(events: &mut EventStream) -> (LoginRequestId, LoginOutcome) {
    match next_event(events, |event| matches!(event, Event::LoginFinished(_))).await {
        Event::LoginFinished(finished) => (finished.request_id, finished.outcome),
        other => panic!("{other:?}"),
    }
}

async fn logins(client: &Client) -> Vec<LoginRequest> {
    client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .logins
}

/// Without Google Chrome in Linux a sign-in waits until it is installed there, with its link as
/// Claude Code made it, and no other browser is offered the page.
#[tokio::test]
async fn a_sign_in_waits_for_google_chrome_and_opens_in_it_once_it_is_installed() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();
    // Chrome opens by itself for the person who asked; what only a program asked for is offered.
    for (name, is_persons) in [("Work", true), ("Home", false)] {
        let id = account(&client, name).await;
        assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(false));
        let _held =
            cm_daemon::testing::sign_in_without_chrome(data, id, SIGN_IN, is_persons).unwrap();
        let waiting = asked(&mut events).await;
        assert_eq!(waiting.instance, id);
        assert_eq!(waiting.url, SIGN_IN);
        assert_eq!(waiting.browser, Some(LoginBrowser::Preparing));
        let ready = LoginRequest {
            browser: None,
            ..waiting
        };
        assert_eq!(asked(&mut events).await, ready);
        assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(true));
        assert_eq!(
            finished(&mut events).await,
            (ready.request_id, LoginOutcome::Dismissed)
        );
        let expected = DesktopWanted {
            from_guest: !is_persons,
            ..chrome(id)
        };
        eventually(|| async { wanted(&client).await.contains(&expected) }).await;
        let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
        assert_eq!(links_until(&mut browser, "marker").await, [SIGN_IN]);
        browser.control().close().await.unwrap();
    }
}

#[tokio::test]
async fn a_sign_in_says_why_google_chrome_is_missing_and_the_person_may_try_again() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();
    cm_daemon::testing::break_chrome(data, id, true).unwrap();
    let _held = cm_daemon::testing::sign_in_without_chrome(data, id, SIGN_IN, false).unwrap();
    // The notice's button asks for its page, as often as it takes.
    for _ in 0..2 {
        assert_eq!(
            asked(&mut events).await.browser,
            Some(LoginBrowser::Preparing)
        );
        let failed = asked(&mut events).await;
        let Some(LoginBrowser::Failed { error }) = &failed.browser else {
            panic!("{failed:?}")
        };
        assert_eq!(error.code, ErrorCode::DesktopInstallFailed);
        assert_eq!(error.param("app"), Some("chrome"));
        assert_eq!(logins(&client).await, [failed]);
        assert!(wanted(&client).await.is_empty(), "nothing to open it in");
        open(&client, id, Some(SIGN_IN)).await;
    }
    cm_daemon::testing::break_chrome(data, id, false).unwrap();
    // Whichever try finds it whole.
    let request = loop {
        let told = asked(&mut events).await;
        match told.browser {
            None => break told,
            Some(LoginBrowser::Failed { .. }) => {
                open(&client, id, Some(SIGN_IN)).await;
            }
            Some(LoginBrowser::Preparing) => {}
        }
    };
    assert_eq!(
        finished(&mut events).await,
        (request.request_id, LoginOutcome::Dismissed)
    );
    // Whoever asked first, the person did last.
    eventually(|| async { wanted(&client).await == [chrome(id)] }).await;
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    assert_eq!(links_until(&mut browser, "marker").await, [SIGN_IN]);
    browser.control().close().await.unwrap();
}

/// Its page would lead nowhere.
#[tokio::test]
async fn nothing_opens_for_a_sign_in_that_ended_while_google_chrome_was_installed() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();
    let held = cm_daemon::testing::sign_in_without_chrome(data, id, SIGN_IN, true).unwrap();
    held.end();
    let request = asked(&mut events).await;
    assert_eq!(
        finished(&mut events).await,
        (request.request_id, LoginOutcome::Expired)
    );
    eventually(|| async { cm_daemon::testing::has_chrome(data, id) == Some(true) }).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(wanted(&client).await.is_empty());
    assert!(logins(&client).await.is_empty());
}

/// Nobody opened Google Chrome before the terminal closed, and Claude Code with it.
#[tokio::test]
async fn the_page_of_a_sign_in_goes_with_the_terminal_that_asked_for_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();
    let held = cm_daemon::testing::sign_in_without_chrome(data, id, SIGN_IN, true).unwrap();
    // Done with once the browser was asked to show it.
    let (_, outcome) = finished(&mut events).await;
    assert_eq!(outcome, LoginOutcome::Dismissed);
    let another = format!("{SIGN_IN}&n=2");
    let is_asked = cm_daemon::testing::open_from_terminal(data, id, &another);
    assert_eq!(is_asked, Some(true));
    finished(&mut events).await;
    assert_eq!(wanted(&client).await, [chrome(id)]);

    held.end();
    assert_eq!(wanted(&client).await, [chrome_for_linux(id)]);
    open(&client, id, Some(PERSONS)).await;
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    let shown = links_until(&mut browser, "marker").await;
    assert_eq!(shown, [another.as_str(), PERSONS]);
    browser.control().close().await.unwrap();
}

async fn next_page(tunnel: &mut DesktopTunnel) -> DesktopEvent {
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Bytes(_) => {}
                other => return other,
            }
        }
    })
    .await
    .unwrap()
}

/// How a sign-in of Codex comes to its end.
#[derive(Debug, Clone, Copy)]
enum End {
    /// The account stopped.
    Stopped,
    GivenUp,
    Failed,
    /// Somebody signed in all the same, elsewhere than on the page.
    Done,
    SignedOut,
    /// The account has no Codex any more.
    Removed,
}

/// Nobody can sign in there any more, and whoever opens the browser for something else would
/// wonder where it came from.
#[tokio::test]
async fn however_a_codex_sign_in_ends_its_page_does_not_open_later() {
    let work = Work::new().await;
    let (client, id) = (&work.window, work.id);
    for end in [
        End::Stopped,
        End::GivenUp,
        End::Failed,
        End::Done,
        End::SignedOut,
        End::Removed,
    ] {
        work.await_person(CodexSignInWay::Browser).await;
        assert_eq!(wanted(client).await, [chrome(id)], "{end:?}");
        match end {
            End::Stopped => stop(client, id).await,
            End::GivenUp => work.ask::<method::CodexCancelSignIn>().await.unwrap(),
            End::Failed => assert!(work.guest().fail_sign_in("access denied")),
            End::Done => assert!(work.guest().sign_in("zoe@example.com")),
            End::SignedOut => {
                work.ask::<method::CodexSignOut>().await.unwrap();
            }
            End::Removed => {
                work.remove_codex(false).await.unwrap();
            }
        }
        if matches!(end, End::Stopped | End::Failed | End::Done) {
            // The sign-in hears of it a moment later.
            eventually(|| async { wanted(client).await.is_empty() }).await;
        }
        assert!(wanted(client).await.is_empty(), "{end:?}");
    }
    open(client, id, Some(PERSONS)).await;
    let mut browser = desktop(&work.daemon, id, DesktopApp::Chrome).await;
    assert_eq!(links_until(&mut browser, "marker").await, [PERSONS]);
    browser.control().close().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn giving_a_codex_sign_in_up_leaves_other_pages_and_an_open_browser_alone() {
    let work = Work::new().await;
    let (client, id) = (&work.window, work.id);
    let data = work.daemon.paths.data_dir();
    cm_daemon::testing::browse_from_linux(data, id, PROGRAMS).unwrap();
    work.await_person(CodexSignInWay::Browser).await;
    work.ask::<method::CodexCancelSignIn>().await.unwrap();
    assert_eq!(wanted(client).await, [chrome_for_linux(id)]);
    open(client, id, Some(PERSONS)).await;
    let mut browser = desktop(&work.daemon, id, DesktopApp::Chrome).await;
    let shown = links_until(&mut browser, "marker-one").await;
    assert_eq!(shown, [PROGRAMS, PERSONS]);

    // One it shows by now is the person's to close.
    work.await_person(CodexSignInWay::Browser).await;
    let shown = links_until(&mut browser, "marker-two").await;
    assert_eq!(shown.len(), 1);
    assert!(shown[0].ends_with("&state=SECRET-STATE-2"));
    work.ask::<method::CodexCancelSignIn>().await.unwrap();
    assert!(links_until(&mut browser, "marker-three").await.is_empty());
    browser.control().close().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_codex_sign_in_has_one_page_however_often_it_is_asked_for() {
    let work = Work::new().await;
    let (client, id) = (&work.window, work.id);
    // The second takes the place of the first.
    for _ in 0..2 {
        work.await_person(CodexSignInWay::Browser).await;
        work.ask::<method::CodexOpenSignInPage>().await.unwrap();
        assert_eq!(wanted(client).await, [chrome(id)]);
    }
    let mut browser = desktop(&work.daemon, id, DesktopApp::Chrome).await;
    let shown = links_until(&mut browser, "marker").await;
    assert_eq!(shown.len(), 1);
    assert!(shown[0].ends_with("&state=SECRET-STATE-2"));
    browser.control().close().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_linux_set_up_before_gets_google_chrome_at_its_next_start() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    cm_daemon::testing::break_chrome(data, id, true).unwrap();
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(false));
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    cm_daemon::testing::break_chrome(data, id, false).unwrap();
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(true));
}

#[tokio::test]
async fn opening_google_chrome_installs_one_an_account_misses() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    cm_daemon::testing::break_chrome(data, id, true).unwrap();
    // A failed installation holds nothing else back.
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(false));

    // Opening it says why it is not there, and the page asked for meanwhile is kept.
    open(&client, id, Some("https://example.com/kept")).await;
    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Chrome)
        .await
        .unwrap();
    let error = tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Failed(error) => return error,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                other => panic!("{other:?}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(error.code, ErrorCode::DesktopInstallFailed);
    assert_eq!(error.param("app"), Some("chrome"));
    assert!(
        wanted(&client).await.is_empty(),
        "not asked for again by itself"
    );

    cm_daemon::testing::break_chrome(data, id, false).unwrap();
    drop(tunnel);
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    assert_eq!(next_link(&mut browser).await, "https://example.com/kept");
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(true));
    browser.control().close().await.unwrap();
}
