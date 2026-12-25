//! Signing an account's Codex in and out, against an in-process daemon with the simulated
//! runtime, whose Codex answers in the official program's own words: what shows on the way, each
//! way it can go wrong, a sign-in that ends later, and that Claude's is left alone.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::{DesktopEvent, DesktopTunnel, EventStream, open_desktop_app};
use cm_daemon::Timing;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{self, CodexPerson, CodexTroubles};
use cm_proto::{
    ApiError, CodexSignIn, CodexSignInStep, CodexSignInWay, CodexStatus, CodexWindowKind,
    DesktopApp, DesktopWanted, ErrorCode, Event, InstanceState, InstanceStatus, InstanceView,
    NoticeCode, PreferencesPatch, SetupState, method,
};
use common::codex::{
    Work, is_waiting, pass, signed_in, start, status, step, stop, times_asked, view,
};
use common::{WAIT, eventually, fast_timing, membership, next_event};

const ZOE: &str = "zoe@example.com";
const OPENAI: &str = "https://auth.openai.com/oauth/authorize?client_id=app_made_up&state=SECRET";

/// Why the sign-in under way fails.
async fn failure(work: &Work) -> ApiError {
    work.until(|codex| matches!(step(codex), Some(CodexSignInStep::Failed { .. })))
        .await;
    match work.codex().await.signing_in.unwrap().step {
        CodexSignInStep::Failed { error } => error,
        other => panic!("{other:?}"),
    }
}

/// How the account's Codex shows from the next event on, each change once, until `is_last`.
async fn shown_until(
    events: &mut EventStream,
    is_last: impl Fn(&CodexStatus) -> bool,
) -> Vec<CodexStatus> {
    let mut shown: Vec<CodexStatus> = Vec::new();
    while !shown.last().is_some_and(&is_last) {
        let told = |event: &Event| matches!(event, Event::InstanceStatus(_));
        let Event::InstanceStatus(changed) = next_event(events, told).await else {
            unreachable!();
        };
        let now = changed.status.codex.unwrap();
        if shown.last() != Some(&now) {
            shown.push(now);
        }
    }
    shown
}

/// The next page the account's Google Chrome is given for the person, who may type there.
async fn next_page(chrome: &mut DesktopTunnel) -> String {
    let page = async {
        loop {
            if let DesktopEvent::OpenUri(page) = chrome.next_event().await.unwrap() {
                return page;
            }
        }
    };
    tokio::time::timeout(WAIT, page).await.unwrap()
}

async fn wanted_on_screen(work: &Work) -> Vec<DesktopWanted> {
    let snapshot = work.window.call::<method::SystemSnapshot>(()).await;
    let snapshot = snapshot.unwrap();
    assert!(snapshot.logins.is_empty(), "those are Claude's");
    snapshot.desktop_wanted
}

/// All of the account that is not its Codex's.
async fn without_codex(work: &Work) -> InstanceView {
    let view = view(&work.window, work.id).await;
    let status = InstanceStatus {
        codex: None,
        ..view.status
    };
    InstanceView { status, ..view }
}

#[tokio::test]
async fn the_page_opens_in_the_accounts_own_chrome_and_who_signed_in_shows_as_that_ends() {
    let work = Work::new().await;
    let mut events = work.window.subscribe(None).await.unwrap();
    let starting = |is_preparing_browser| CodexSignInStep::Starting {
        is_preparing_browser,
    };
    let begun = work.sign_in(CodexSignInWay::Browser).await;
    assert_eq!(step(&begun), Some(&starting(false)));
    // Its Linux was off, and has no Google Chrome yet.
    let shown = shown_until(&mut events, is_waiting).await;
    let mut steps: Vec<_> = shown.iter().filter_map(step).cloned().collect();
    steps.dedup();
    let waiting = CodexSignInStep::Waiting {
        user_code: None,
        page: None,
    };
    assert_eq!(steps, [starting(false), starting(true), waiting]);

    let options = work.daemon.options();
    let mut chrome = open_desktop_app(&options, &work.id.to_string(), DesktopApp::Chrome)
        .await
        .unwrap();
    let page = next_page(&mut chrome).await;
    assert!(page.starts_with("https://auth.openai.com/oauth/authorize?"));
    assert!(page.ends_with("&state=SECRET-STATE-1"), "as Codex gave it");
    // Shown once more for whoever closed it.
    work.ask::<method::CodexOpenSignInPage>().await.unwrap();
    assert_eq!(next_page(&mut chrome).await, page);

    assert!(work.guest().sign_in(ZOE));
    let shown = shown_until(&mut events, |codex| codex.signing_in.is_none()).await;
    assert_eq!(shown.last().unwrap().sign_in, signed_in(ZOE));
    let gone = work.ask::<method::CodexOpenSignInPage>().await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    assert!(wanted_on_screen(&work).await.is_empty());
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_code_shows_with_the_page_it_goes_to_and_needs_no_chrome() {
    let work = Work::new().await;
    testing::break_chrome(work.daemon.paths.data_dir(), work.id, true).unwrap();
    work.await_person(CodexSignInWay::DeviceCode).await;
    let waiting = CodexSignInStep::Waiting {
        user_code: Some("SECR-CODE1".into()),
        page: Some("https://auth.openai.com/codex/device".into()),
    };
    assert_eq!(step(&work.codex().await), Some(&waiting));
    // The person may type it on another computer; here only if they ask.
    assert!(wanted_on_screen(&work).await.is_empty());
    work.ask::<method::CodexOpenSignInPage>().await.unwrap();
    let chrome = DesktopWanted {
        instance: work.id,
        app: DesktopApp::Chrome,
        from_guest: false,
    };
    assert_eq!(wanted_on_screen(&work).await, [chrome]);
    assert!(work.guest().sign_in(ZOE));
    work.until(|codex| codex.sign_in == signed_in(ZOE) && codex.signing_in.is_none())
        .await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_given_up_leaves_nothing_and_codex_hears_of_it() {
    let work = Work::new().await;
    work.await_person(CodexSignInWay::DeviceCode).await;
    work.guest().take_asked();
    work.ask::<method::CodexCancelSignIn>().await.unwrap();
    assert_eq!(work.codex().await.signing_in, None);
    eventually(|| async {
        let asked = work.guest().take_asked();
        asked.iter().any(|(method, params)| {
            method == "account/login/cancel" && params["loginId"] == "login-1"
        })
    })
    .await;
    // What Codex says of it then is no failure to show.
    assert!(!work.guest().sign_in(ZOE), "nobody can finish it any more");
    assert_eq!(work.codex().await.signing_in, None);
    assert!(!matches!(
        work.codex().await.sign_in,
        CodexSignIn::SignedIn { .. }
    ));

    // One that is begun while another waits takes its place.
    work.await_person(CodexSignInWay::DeviceCode).await;
    let first = work.codex().await.signing_in.unwrap();
    work.sign_in(CodexSignInWay::DeviceCode).await;
    let is_next = |codex: &CodexStatus| {
        let now = codex.signing_in.as_ref();
        now.is_some_and(|now| now.started_at > first.started_at) && is_waiting(codex)
    };
    work.until(is_next).await;
    assert!(work.guest().sign_in(ZOE));
    work.until(|codex| codex.sign_in == signed_in(ZOE) && codex.signing_in.is_none())
        .await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn each_way_it_can_fail_says_why_and_the_next_try_goes_on() {
    let work = Work::new().await;
    let guest = work.guest();
    let fine = CodexTroubles::default();
    for (way, troubles, code, words) in [
        (
            CodexSignInWay::Browser,
            CodexTroubles {
                are_ports_taken: true,
                ..fine
            },
            ErrorCode::LoginCallbackFailed,
            "Port 127.0.0.1:1457 is already in use",
        ),
        (
            CodexSignInWay::DeviceCode,
            CodexTroubles {
                refuses_codes: true,
                ..fine
            },
            ErrorCode::CodexDeviceCodeOff,
            "device code login is not enabled",
        ),
        (
            CodexSignInWay::DeviceCode,
            CodexTroubles {
                is_offline: true,
                ..fine
            },
            ErrorCode::LoginCallbackFailed,
            "error sending request",
        ),
    ] {
        guest.trouble(troubles);
        work.sign_in(way).await;
        let error = failure(&work).await;
        assert_eq!(error.code, code);
        assert!(error.message.contains(words), "{}", error.message);
        assert_eq!(error.param("account"), Some("claude1"));
        guest.trouble(fine);
    }
    // OpenAI's page itself comes back with a failure.
    work.await_person(CodexSignInWay::DeviceCode).await;
    assert!(guest.fail_sign_in("https://auth.example.com/oauth/token?code=SECRET said no"));
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::LoginCallbackFailed);
    assert!(error.message.ends_with("/oauth/token said no"));
    assert!(!format!("{:?}", work.codex().await).contains("SECRET"));

    // It fails while the person is at the page, and Codex is there again for the next one.
    work.await_person(CodexSignInWay::DeviceCode).await;
    guest.crash();
    assert_eq!(failure(&work).await.code, ErrorCode::CodexServerFailed);
    work.await_person(CodexSignInWay::DeviceCode).await;
    assert!(guest.sign_in(ZOE));
    work.until(|codex| codex.sign_in == signed_in(ZOE) && codex.signing_in.is_none())
        .await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_nobody_finishes_ends_after_ten_minutes_and_codex_hears_of_it() {
    let work = Work::new().await;
    let guest = work.guest();
    for way in [CodexSignInWay::Browser, CodexSignInWay::DeviceCode] {
        work.await_person(way).await;
        pass(9).await;
        assert!(is_waiting(&work.codex().await), "{way:?}");
        guest.take_asked();
        pass(2).await;
        let error = failure(&work).await;
        assert_eq!(error.code, ErrorCode::CodexSignInTimedOut);
        eventually(|| async { times_asked(&guest, "account/login/cancel") > 0 }).await;
    }
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_chrome_that_cannot_be_installed_says_so_and_is_tried_again() {
    let work = Work::new().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    testing::break_chrome(&data, work.id, true).unwrap();
    work.sign_in(CodexSignInWay::Browser).await;
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::DesktopInstallFailed);
    assert_eq!(error.param("app"), Some("chrome"));
    assert_eq!(error.param("reason"), Some("download"));
    testing::break_chrome(&data, work.id, false).unwrap();
    work.await_person(CodexSignInWay::Browser).await;
    assert_eq!(testing::has_chrome(&data, work.id), Some(true));
    work.daemon.stop().await;
}

#[tokio::test]
async fn linux_or_the_daemon_that_stops_ends_it_without_a_failure() {
    let work = Work::new().await;
    work.await_person(CodexSignInWay::DeviceCode).await;
    stop(&work.window, work.id).await;
    work.until(|codex| codex.signing_in.is_none()).await;
    start(&work.window, work.id).await;
    assert_eq!(work.codex().await.signing_in, None);

    work.await_person(CodexSignInWay::DeviceCode).await;
    let work = work.restart().await;
    assert_eq!(work.codex().await.signing_in, None);
    work.daemon.stop().await;
}

#[tokio::test]
async fn what_was_seen_is_there_while_linux_is_off_and_holds_nothing_that_lets_anybody_in() {
    let work = Work::new().await;
    work.guest().set_used(44);
    work.await_person(CodexSignInWay::DeviceCode).await;
    assert!(work.guest().sign_in(ZOE));
    // Its models and its quota are read as somebody signs in.
    eventually(|| async { work.saved().is_some_and(|saved| saved.contains(ZOE)) }).await;
    let seen = work.codex().await;
    assert_eq!(seen.sign_in, signed_in(ZOE));
    let models = work.ask::<method::CodexModelsGet>().await.unwrap();
    let ids: Vec<_> = models
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, ["gpt-6.3-astra", "gpt-6.2-sol"], "without the hidden");
    assert_eq!(models.default_model.as_deref(), Some("gpt-6.3-astra"));
    let quota = work.ask::<method::InstanceQuotaGet>().await.unwrap();
    assert_eq!((quota.five_hour, quota.weekly), (None, None), "Claude's");
    let windows = &quota.codex.as_ref().unwrap().windows;
    let windows: Vec<_> = windows
        .iter()
        .map(|window| (window.kind, window.percent))
        .collect();
    let (short, long) = (CodexWindowKind::FiveHour, CodexWindowKind::Weekly);
    assert_eq!(windows, [(short, 44), (long, 40)]);

    let is_all_there = async |work: &Work| {
        let now = status(&work.window, work.id).await;
        assert_eq!(now.state, InstanceState::Stopped);
        assert_eq!(now.codex.unwrap(), seen);
        let kept = work.ask::<method::CodexModelsGet>().await.unwrap();
        assert_eq!(kept, models);
        let kept = work.ask::<method::InstanceQuotaGet>().await.unwrap();
        assert_eq!(kept, quota);
        let saved = work.saved().unwrap().to_lowercase();
        for secret in ["secr", "token", "state=", "login-", "auth.openai.com"] {
            assert!(!saved.contains(secret), "{saved}");
        }
    };
    stop(&work.window, work.id).await;
    is_all_there(&work).await;
    let work = work.restart().await;
    is_all_there(&work).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_ends_later_says_so_and_only_when_openai_does() {
    let work = Work::signed_in(ZOE).await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let guest = work.guest();
    let is_renewal = |(method, params): &(String, serde_json::Value)| {
        method == "account/read" && params["refreshToken"] == true
    };
    // Refused without a word from OpenAI: nobody is told to sign in again.
    guest.trouble(CodexTroubles {
        is_offline: true,
        ..CodexTroubles::default()
    });
    guest.take_asked();
    testing::doubt_codex_sign_in(&data, work.id).unwrap();
    eventually(|| async { guest.take_asked().iter().any(is_renewal) }).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(work.codex().await.sign_in, signed_in(ZOE));

    guest.trouble(CodexTroubles::default());
    guest.set_person(CodexPerson::Ended(ZOE.into()));
    let ended = CodexSignIn::Ended {
        email: Some(ZOE.into()),
    };
    let refreshed = work.ask::<method::CodexRefresh>().await.unwrap();
    assert_eq!(refreshed.sign_in, ended);
    let work = work.restart().await;
    assert_eq!(work.codex().await.sign_in, ended);

    work.guest().set_person(CodexPerson::Ended(ZOE.into()));
    work.await_person(CodexSignInWay::DeviceCode).await;
    assert_eq!(work.codex().await.sign_in, ended, "until somebody has");
    assert!(work.guest().sign_in(ZOE));
    work.until(|codex| codex.sign_in == signed_in(ZOE) && codex.signing_in.is_none())
        .await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn several_refusals_at_once_are_one_look() {
    let work = Work::signed_in(ZOE).await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let guest = work.guest();
    guest.set_person(CodexPerson::Ended(ZOE.into()));
    guest.take_asked();
    for _ in 0..5 {
        testing::doubt_codex_sign_in(&data, work.id).unwrap();
    }
    work.until(|codex| matches!(codex.sign_in, CodexSignIn::Ended { .. }))
        .await;
    let asked = guest.take_asked();
    let renewals = asked
        .iter()
        .filter(|(method, params)| method == "account/read" && params["refreshToken"] == true);
    assert_eq!(renewals.count(), 1, "{asked:?}");

    // One of an account that is off starts nothing.
    stop(&work.window, work.id).await;
    testing::doubt_codex_sign_in(&data, work.id).unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!guest.is_up() && guest.take_asked().is_empty());
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped);
    work.daemon.stop().await;
}

#[tokio::test]
async fn signing_in_in_a_terminal_shows_too() {
    let work = Work::new().await;
    start(&work.window, work.id).await;
    work.until(|codex| codex.sign_in == CodexSignIn::SignedOut)
        .await;
    let data = work.daemon.paths.data_dir();
    let is_claudes = testing::open_from_terminal(data, work.id, OPENAI).unwrap();
    assert!(!is_claudes);
    let chrome = DesktopWanted {
        instance: work.id,
        app: DesktopApp::Chrome,
        from_guest: true,
    };
    assert_eq!(wanted_on_screen(&work).await, [chrome]);
    // Nothing tells of it: it is looked for now and then, for ten minutes.
    let guest = work.guest();
    let looks = || times_asked(&guest, "account/read");
    eventually(|| async { looks() > 0 }).await;
    pass(12).await;
    looks();
    pass(3).await;
    assert_eq!(looks(), 0, "whoever it was has gone");

    testing::open_from_terminal(data, work.id, OPENAI).unwrap();
    guest.set_person(CodexPerson::SignedIn(ZOE.into()));
    work.until(|codex| codex.sign_in == signed_in(ZOE)).await;
    assert_eq!(work.codex().await.signing_in, None);
    work.daemon.stop().await;
}

#[tokio::test]
async fn signing_out_is_codexs_alone() {
    let work = Work::signed_in(ZOE).await;
    // A sign-in under way goes with it.
    work.await_person(CodexSignInWay::DeviceCode).await;
    let now = work.ask::<method::CodexSignOut>().await.unwrap();
    assert_eq!(
        (now.sign_in, now.signing_in),
        (CodexSignIn::SignedOut, None)
    );
    let quota = work.ask::<method::InstanceQuotaGet>().await.unwrap();
    assert_eq!(quota.codex, None, "it was theirs");
    let again = work.ask::<method::CodexSignOut>().await.unwrap();
    assert_eq!(again.sign_in, CodexSignIn::SignedOut);
    work.daemon.stop().await;
}

/// The company lists whom Codex signs in as: that is about Claude's sign-in alone.
#[tokio::test]
async fn claudes_sign_in_and_the_companys_list_have_nothing_to_do_with_it() {
    let server = FakeAccountServer::start().await;
    server.create_user(membership::EMAIL);
    server.set_monitored_mailboxes(&["seat@example.com"]);
    server.set_monitoring_refresh(1);
    let daemon = membership::daemon(&server, fast_timing()).await;
    membership::sign_in(&daemon.client().await, &server, membership::EMAIL).await;
    let work = Work::on(daemon).await;
    start(&work.window, work.id).await;
    let is_set_up = || async {
        let now = status(&work.window, work.id).await;
        now.setup == Some(SetupState::Done)
    };
    eventually(is_set_up).await;
    let has_list = || async {
        let asked = server.requests();
        asked.iter().any(|request| request.path == "/v1/monitoring")
    };
    eventually(has_list).await;
    // Much is found out about it just after its start.
    let mut before = without_codex(&work).await;
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = without_codex(&work).await;
        if std::mem::replace(&mut before, now) == before {
            break;
        }
    }

    work.await_person(CodexSignInWay::DeviceCode).await;
    assert!(work.guest().sign_in("seat@example.com"));
    work.until(|codex| codex.sign_in == signed_in("seat@example.com"))
        .await;
    // Whatever goes by an account's status has heard of it.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(without_codex(&work).await, before);
    assert_eq!(before.status.signed_in_as, None);
    assert!(!before.managed && !before.status.monitored);
    assert!(server.monitoring_reports().is_empty());
    work.daemon.stop().await;
}

#[tokio::test]
async fn an_idle_account_stops_however_much_is_read_but_not_while_somebody_signs_in() {
    let work = Work::with_timing(Timing {
        idle_unit: Duration::from_millis(100),
        ..fast_timing()
    })
    .await;
    let idles = PreferencesPatch {
        idle_stop_minutes: Some(1),
        ..PreferencesPatch::default()
    };
    let window = &work.window;
    window.call::<method::PrefsUpdate>(idles).await.unwrap();
    let mut events = window.subscribe(None).await.unwrap();
    work.await_person(CodexSignInWay::DeviceCode).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let now = status(window, work.id).await;
    assert_eq!(now.state, InstanceState::Running, "somebody is at the page");

    // From here on its line is open only to read what changes.
    assert!(work.guest().sign_in(ZOE));
    next_event(&mut events, |event| {
        matches!(event, Event::Notice(notice)
            if notice.code == NoticeCode::IdleStopped && notice.instance == Some(work.id))
    })
    .await;
    assert_eq!(work.codex().await.sign_in, signed_in(ZOE));
    work.daemon.stop().await;
}
