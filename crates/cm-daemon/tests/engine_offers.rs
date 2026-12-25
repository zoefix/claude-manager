//! What the app asks once somebody signed in to an account's Claude Desktop (docs/engines.md
//! 〈登入後的提示〉): by whichever comes first, the official page's return or the address, once for a
//! sign-in and over the daemon's restarts; and nothing where the account's conversations can use
//! the sign-in already, or where that is not the person's to decide.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::{
    Client, ConnectOptions, DesktopEvent, DesktopTunnel, EventStream, open_desktop_app,
};
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{OpenDesktop, browse_from_linux, open_desktop, sign_ins};
use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use cm_model::{ClaudeEngineSetting, InstanceId, Provider};
use cm_proto::{
    AddProvider, AuthorizeEngine, ClaudeEngine, ClaudeEngineStanding, ClientKind,
    DeclineEngineOffer, DesktopApp, EngineAuthorization, EngineAuthorizationState,
    EngineAuthorizationTarget, EngineOffer, ErrorCode, Event, InstancePatch, InstanceTarget,
    RemoveProvider, Snapshot, StartInstance, UpdateInstance, method,
};
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use common::{TestDaemon, eventually, fast_timing, next_event, patience, ready_instance};

const CLI: &str = "cli@example.com";
const DESK: &str = "Desk@Example.com";
const STUDIO: &str = "studio@example.com";
const SEAT: &str = "seat@example.com";
/// Well past the time a sign-in settles before it is asked about.
const QUIET: Duration = Duration::from_secs(4);
/// Long enough for a sign-in to be noticed, to settle and to be asked about on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);
/// Whoever follows the accounts' changes has seen one by then.
const SEEN: Duration = Duration::from_millis(300);
/// Claude Code that was told to end is gone by then, and the account was read again.
const ALL_OVER: Duration = Duration::from_secs(10);

const FROM_GOOGLE: &str = "claude://login/google-auth?code=one-time";
const FROM_AN_EMAIL: &str = "claude://claude.ai/magic-link#one-time";
const FROM_AN_ORGANIZATION: &str = "claude://claude.ai/sso-callback?code=one-time";

fn stored(email: &str) -> PlaceSignIn {
    PlaceSignIn {
        login: CliLogin::Stored,
        email: Some(email.to_owned()),
        has_ended: false,
        organization: None,
    }
}

/// Claude Code signed in as `cli` and Claude Desktop as `desktop`, if anybody is.
fn signed_in(cli: Option<&str>, desktop: Option<&str>) -> SignIns {
    SignIns {
        cli: cli.map(stored).unwrap_or_default(),
        desktop: desktop.map(str::to_owned),
        ..SignIns::default()
    }
}

/// Claude Code works with a key set for the whole Linux.
fn with_key(desktop: Option<&str>) -> SignIns {
    SignIns {
        cli: PlaceSignIn {
            login: CliLogin::Configured,
            ..PlaceSignIn::default()
        },
        ..signed_in(None, desktop)
    }
}

/// The question about `email`, or about somebody nobody knows the name of.
fn question(instance: InstanceId, email: Option<&str>) -> EngineOffer {
    EngineOffer {
        instance,
        engine: match email {
            Some(_) => ClaudeEngine::Desktop,
            None => ClaudeEngine::Cli,
        },
        email: email.map(str::to_owned),
    }
}

/// The app beside a daemon.
struct App {
    client: Client,
    events: EventStream,
}

impl App {
    async fn of(daemon: &TestDaemon) -> Self {
        // Only the app's own windows may answer.
        let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
        let client = Client::connect(&options).await.unwrap();
        let events = client.subscribe(None).await.unwrap();
        Self { client, events }
    }

    async fn snapshot(&self) -> Snapshot {
        self.client
            .call::<method::SystemSnapshot>(())
            .await
            .unwrap()
    }

    async fn asks(&self, id: InstanceId, email: Option<&str>) {
        let wanted = question(id, email);
        let is_asked = async {
            while !self.snapshot().await.engine_offers.contains(&wanted) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let within = tokio::time::timeout(PATIENCE, is_asked).await;
        assert!(within.is_ok(), "{email:?} is not asked about");
    }

    async fn asks_nothing(&self) {
        let offers = self.snapshot().await.engine_offers;
        assert!(offers.is_empty(), "{offers:?}");
    }

    async fn stays_quiet(&self) {
        tokio::time::sleep(QUIET).await;
        self.asks_nothing().await;
    }

    /// The next word clients get about the account's question.
    async fn is_told(&mut self, id: InstanceId) -> Option<EngineOffer> {
        let told = async {
            loop {
                if let Event::EngineOffer(changed) = self.events.next_event().await.unwrap()
                    && changed.instance == id
                {
                    return changed.offer;
                }
            }
        };
        tokio::time::timeout(PATIENCE, told).await.unwrap()
    }

    /// What clients were told about the account's question since the last time.
    fn told(&mut self, id: InstanceId) -> Vec<Option<EngineOffer>> {
        std::iter::from_fn(|| self.events.try_next_event())
            .filter_map(|event| match event {
                Event::EngineOffer(changed) if changed.instance == id => Some(changed.offer),
                _ => None,
            })
            .collect()
    }

    async fn put_off(&self, id: InstanceId, email: Option<&str>) {
        self.client
            .call::<method::EngineDeclineOffer>(DeclineEngineOffer {
                instance: id.to_string(),
                email: email.map(str::to_owned),
            })
            .await
            .unwrap();
    }

    async fn authorize(&self, id: InstanceId, engine: ClaudeEngine) -> EngineAuthorization {
        self.client
            .call::<method::EngineAuthorize>(AuthorizeEngine {
                instance: id.to_string(),
                engine,
                is_sso: false,
            })
            .await
            .unwrap()
    }

    /// How the authorization under way ends.
    async fn ended(&mut self) -> EngineAuthorizationState {
        let event = next_event(
            &mut self.events,
            |event| matches!(event, Event::EngineAuthorization(told) if told.state.is_over()),
        )
        .await;
        let Event::EngineAuthorization(ended) = event else {
            unreachable!()
        };
        ended.state
    }

    async fn start(&self, id: InstanceId) {
        self.client
            .call::<method::InstanceStart>(StartInstance {
                instance: id.to_string(),
                wait: true,
            })
            .await
            .unwrap();
    }
}

/// Accounts in a simulated Linux.
struct Played {
    daemon: TestDaemon,
    app: App,
}

impl Played {
    async fn new() -> Self {
        Self::of(TestDaemon::start().await).await
    }

    async fn of(daemon: TestDaemon) -> Self {
        let app = App::of(&daemon).await;
        Self { daemon, app }
    }

    /// The daemon starts again, with every account's Linux stopped.
    async fn again(self) -> Self {
        drop(self.app);
        let dir = self.daemon.stop().await;
        Self::of(TestDaemon::start_in(dir, fast_timing()).await).await
    }

    /// An account that runs, signed in as `found` says.
    async fn account(&self, name: &str, found: SignIns) -> InstanceId {
        let id = ready_instance(&self.app.client, name).await.instance.id;
        self.starts(id, found).await;
        id
    }

    /// Whoever is there the first time the daemon looks is no news: it has looked by the end.
    async fn starts(&self, id: InstanceId, found: SignIns) {
        self.app.start(id).await;
        let (cli, desktop) = (found.cli.email.clone(), found.desktop.clone());
        self.is_now(id, found);
        eventually(|| async {
            let snapshot = self.app.snapshot().await;
            let told = snapshot
                .instances
                .iter()
                .find(|told| told.instance.id == id);
            told.and_then(|told| told.status.engines.as_deref())
                .is_some_and(|engines| engines.cli.email == cli && engines.desktop.email == desktop)
        })
        .await;
        tokio::time::sleep(SEEN).await;
    }

    /// The account is signed in as `found` says from now on.
    fn is_now(&self, id: InstanceId, found: SignIns) {
        sign_ins(self.daemon.paths.data_dir(), id, found).unwrap();
    }

    /// Claude Desktop, open in the app.
    async fn claude_desktop(&self, id: InstanceId) -> DesktopTunnel {
        let options = self.daemon.options();
        let mut tunnel = open_desktop_app(&options, &id.to_string(), DesktopApp::Claude)
            .await
            .unwrap();
        tokio::time::timeout(patience(), async {
            loop {
                match tunnel.next_event().await.unwrap() {
                    DesktopEvent::Ready => return,
                    DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                    other => panic!("Claude Desktop did not open: {other:?}"),
                }
            }
        })
        .await
        .unwrap();
        tunnel
    }

    /// The account's browser hands `link` to Claude Desktop.
    fn returns(&self, id: InstanceId, link: &str) {
        browse_from_linux(self.daemon.paths.data_dir(), id, link).unwrap();
    }
}

#[tokio::test]
async fn a_sign_in_is_asked_about_until_it_is_put_off_for_good() {
    let played = Played::new().await;
    let id = played.account("Work", signed_in(Some(CLI), None)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.asks(id, Some(DESK)).await;

    // Nobody answered before the daemon started again, which knows how the address is written.
    let played = played.again().await;
    assert_eq!(
        played.app.snapshot().await.engine_offers,
        [question(id, Some(DESK))]
    );
    let cli = played.daemon.client().await;
    let refused = cli
        .call::<method::EngineDeclineOffer>(DeclineEngineOffer {
            instance: id.to_string(),
            email: Some(DESK.to_owned()),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest, "a person's click");
    played.app.put_off(id, Some(DESK)).await;
    played.app.asks_nothing().await;
    played.starts(id, signed_in(Some(CLI), None)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.stays_quiet().await;

    // Nor after another start; another account is another question.
    let played = played.again().await;
    played.starts(id, signed_in(Some(CLI), None)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.stays_quiet().await;
    played.is_now(id, signed_in(Some(CLI), Some(STUDIO)));
    played.app.asks(id, Some(STUDIO)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.stays_quiet().await;
}

/// Claude Desktop goes with Claude.
#[tokio::test]
async fn taking_claude_out_of_the_account_takes_its_question_back() {
    let mut played = Played::new().await;
    let id = played.account("Work", signed_in(Some(CLI), None)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    let asked = played.app.is_told(id).await;
    assert_eq!(asked, Some(question(id, Some(DESK))));
    let add = AddProvider {
        instance: id.to_string(),
        provider: Provider::Codex,
    };
    let client = &played.app.client;
    let added = client.call::<method::InstanceAddProvider>(add).await;
    added.unwrap();
    let remove = RemoveProvider {
        instance: id.to_string(),
        provider: Provider::Claude,
        deletes_records: false,
    };
    let client = &played.app.client;
    let removed = client.call::<method::InstanceRemoveProvider>(remove).await;
    removed.unwrap();
    assert_eq!(played.app.is_told(id).await, None);
    played.app.asks_nothing().await;
    let played = played.again().await;
    played.app.asks_nothing().await;
}

#[tokio::test]
async fn nothing_is_asked_where_there_is_nothing_for_the_person_to_decide() {
    let played = Played::new().await;
    let before = signed_in(Some(CLI), None);
    let after = signed_in(Some(CLI), Some(DESK));
    let authorized = |found: &SignIns| SignIns {
        second: Some(stored("desk@example.com")),
        ..found.clone()
    };
    let same = played
        .account("Same", signed_in(Some("desk@example.com"), None))
        .await;
    let done = played.account("Authorized", authorized(&before)).await;
    let key = played.account("Key", with_key(None)).await;
    let own = played.account("Own", before.clone()).await;
    let managed = played.account("Managed", before.clone()).await;
    let asked = played.account("Asked", before).await;
    played
        .app
        .client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: own,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Cli),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    rusqlite::Connection::open(played.daemon.paths.state_db())
        .unwrap()
        .execute(
            "INSERT INTO company_proxies (instance_id, created_at) VALUES (?1, 0)",
            [managed.to_string()],
        )
        .unwrap();

    played.is_now(same, signed_in(Some("desk@example.com"), Some(DESK)));
    played.is_now(done, authorized(&after));
    played.is_now(key, with_key(Some(DESK)));
    for id in [own, managed, asked] {
        played.is_now(id, after.clone());
    }
    played.app.asks(asked, Some(DESK)).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        played.app.snapshot().await.engine_offers,
        [question(asked, Some(DESK))]
    );

    // A question goes with its reason.
    played.is_now(asked, authorized(&after));
    played.app.stays_quiet().await;
}

#[tokio::test]
async fn whoever_comes_back_from_the_official_page_is_asked_before_anybody_knows_who() {
    let mut played = Played::new().await;
    let mut open = Vec::new();
    let mut ids = Vec::new();
    for (name, link) in [
        ("Google", FROM_GOOGLE),
        ("Email", FROM_AN_EMAIL),
        ("Organization", FROM_AN_ORGANIZATION),
    ] {
        let id = played.account(name, SignIns::default()).await;
        open.push(played.claude_desktop(id).await);
        played.returns(id, link);
        ids.push(id);
    }
    for id in &ids {
        played.app.asks(*id, None).await;
    }
    let [named, put_off, taken_up] = ids[..] else {
        unreachable!()
    };
    let known = signed_in(None, Some(DESK));

    // Its name takes the place of the question without one, which never goes in between.
    assert_eq!(played.app.is_told(named).await, Some(question(named, None)));
    played.is_now(named, known.clone());
    assert_eq!(
        played.app.is_told(named).await,
        Some(question(named, Some(DESK)))
    );
    played.app.put_off(named, Some(DESK)).await;
    assert_eq!(played.app.is_told(named).await, None);

    // Whoever answered already is not asked again by name.
    played.app.put_off(put_off, None).await;
    played.app.authorize(taken_up, ClaudeEngine::Cli).await;
    eventually(|| async { played.app.snapshot().await.engine_offers.is_empty() }).await;
    played.is_now(put_off, known.clone());
    played.is_now(taken_up, known);
    played.app.stays_quiet().await;
}

#[tokio::test]
async fn whoever_comes_back_is_asked_where_an_account_was_known_before_too() {
    let played = Played::new().await;
    let known = signed_in(None, Some(DESK));
    // Who was there before anybody looked is no news.
    let idle = played.account("Idle", known.clone()).await;
    let busy = played
        .account("Busy", signed_in(Some(CLI), Some(DESK)))
        .await;
    let open = (
        played.claude_desktop(idle).await,
        played.claude_desktop(busy).await,
    );
    played.app.stays_quiet().await;

    // It may be DESK again or anybody else, and nobody takes the place of Claude Code's own.
    played.returns(busy, FROM_GOOGLE);
    played.returns(idle, FROM_GOOGLE);
    played.app.asks(idle, None).await;
    let offers = played.app.snapshot().await.engine_offers;
    assert_eq!(offers, [question(idle, None)]);
    drop(open);

    let played = played.again().await;
    let offers = played.app.snapshot().await.engine_offers;
    assert_eq!(offers, [question(idle, None)], "still without a name");
    played.app.put_off(idle, None).await;
    played.starts(idle, known).await;
    let _open = played.claude_desktop(idle).await;
    played.returns(idle, FROM_AN_EMAIL);
    played.app.stays_quiet().await;

    // That was DESK put off, as nobody else showed; anybody else is another question.
    played.is_now(idle, signed_in(None, Some(STUDIO)));
    played.app.asks(idle, Some(STUDIO)).await;
}

#[tokio::test]
async fn signing_in_to_claude_desktop_with_an_api_asks_nothing() {
    let played = Played::new().await;
    // Claude Desktop names nobody then, and Claude Code mostly works with the same API.
    let same = played.account("Same", with_key(None)).await;
    let alone = played.account("Alone", SignIns::default()).await;
    let _open = (
        played.claude_desktop(same).await,
        played.claude_desktop(alone).await,
    );
    for id in [same, alone] {
        for link in [
            "claude://login/callback?code=one-time",
            "claude://claude.ai/mcp-auth-callback?code=one-time",
            "claude://claude.ai/new",
        ] {
            played.returns(id, link);
        }
    }
    played.returns(same, FROM_GOOGLE);
    played.app.stays_quiet().await;

    played.returns(alone, FROM_GOOGLE);
    played.app.asks(alone, None).await;
}

#[tokio::test]
async fn what_is_known_of_the_account_may_come_after_the_sign_in() {
    let played = Played::new().await;
    let id = played.account("Work", with_key(None)).await;
    played.is_now(id, with_key(Some(DESK)));
    tokio::time::sleep(Duration::from_secs(3)).await;
    played.app.asks_nothing().await;

    // The key that was read is gone by now.
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.asks(id, Some(DESK)).await;
}

#[tokio::test]
async fn an_authorization_ends_its_question_and_holds_the_next_one_back() {
    let played = Played::new().await;
    let id = played.account("Work", signed_in(Some(CLI), None)).await;
    played.is_now(id, signed_in(Some(CLI), Some(DESK)));
    played.app.asks(id, Some(DESK)).await;
    let started = played.app.authorize(id, ClaudeEngine::Desktop).await;
    let under_way = |snapshot: &Snapshot| {
        snapshot
            .authorizations
            .iter()
            .find(|told| told.id == started.id && !told.state.is_over())
            .cloned()
    };
    eventually(|| async {
        let snapshot = played.app.snapshot().await;
        under_way(&snapshot).is_some_and(|told| told.email.as_deref() == Some(DESK))
            && snapshot.engine_offers.is_empty()
    })
    .await;

    // Claude Desktop moves on to another account before that is over.
    played.is_now(id, signed_in(Some(CLI), Some(STUDIO)));
    eventually(|| async {
        let snapshot = played.app.snapshot().await;
        let is_over = under_way(&snapshot).is_none();
        assert!(is_over || snapshot.engine_offers.is_empty());
        is_over
    })
    .await;
    played.app.asks(id, Some(STUDIO)).await;
}

/// The account "Work" on the played hypervisor, with Claude Code signed in as `CLI`.
async fn real(endpoints: Endpoints) -> (RealDaemon, App, InstanceId) {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    drop(client);
    let app = App::of(&daemon.daemon).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(CLI.to_owned());
    (daemon, app, ids[0])
}

/// The account runs with Claude Desktop open, which nobody signed in to yet: only then does
/// anybody look for whose it is.
async fn desktop_opens(daemon: &RealDaemon, app: &App, id: InstanceId) -> OpenDesktop {
    app.start(id).await;
    eventually(|| async { desktop_engine(app, id).await == Some(ClaudeEngineStanding::SignedOut) })
        .await;
    open_desktop(daemon.daemon.paths.data_dir(), id)
        .await
        .unwrap()
}

/// How Claude Desktop's engine stands.
async fn desktop_engine(app: &App, id: InstanceId) -> Option<ClaudeEngineStanding> {
    let view = app
        .client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap();
    Some(view.status.engines?.desktop.state)
}

#[tokio::test]
async fn however_an_authorization_ends_its_question_stays_gone() {
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };
    let (daemon, mut app, id) = real(endpoints).await;
    let linux = |change: &dyn Fn(&mut cm_instance::testing::GuestOs)| {
        change(&mut daemon.hypervisor.os.lock().unwrap());
    };
    let _open = desktop_opens(&daemon, &app, id).await;

    linux(&|os| os.desktop_account = Some(DESK.to_owned()));
    app.asks(id, Some(DESK)).await;
    // The person agrees as somebody else on the official page.
    linux(&|os| os.second_email = Some(STUDIO.to_owned()));
    app.authorize(id, ClaudeEngine::Desktop).await;
    assert_eq!(
        app.ended().await,
        EngineAuthorizationState::WrongAccount {
            expected: DESK.to_owned(),
            got: Some(STUDIO.to_owned()),
        }
    );
    assert_eq!(linux_second(&daemon), None, "signed out again");
    app.stays_quiet().await;

    linux(&|os| os.desktop_account = Some(STUDIO.to_owned()));
    app.asks(id, Some(STUDIO)).await;
    linux(&|os| os.second_email = Some(STUDIO.to_owned()));
    app.authorize(id, ClaudeEngine::Desktop).await;
    assert_eq!(
        app.ended().await,
        EngineAuthorizationState::Done {
            email: Some(STUDIO.to_owned())
        }
    );
    eventually(|| async { desktop_engine(&app, id).await == Some(ClaudeEngineStanding::Ready) })
        .await;
    app.stays_quiet().await;

    // Back to the account before, which was never put off.
    linux(&|os| os.desktop_account = Some(DESK.to_owned()));
    app.asks(id, Some(DESK)).await;
    drop(app);
    daemon.stop().await;
}

#[tokio::test]
async fn giving_an_authorization_up_halfway_is_the_end_of_it() {
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };
    let (daemon, mut app, id) = real(endpoints).await;
    let _open = desktop_opens(&daemon, &app, id).await;
    {
        let mut os = daemon.hypervisor.os.lock().unwrap();
        os.desktop_account = Some(DESK.to_owned());
        os.sign_ins_wait = true;
    }
    app.asks(id, Some(DESK)).await;
    let started = app.authorize(id, ClaudeEngine::Desktop).await;
    let is_sign_in = |command: &String| command.contains("--claudeai");
    eventually(|| async {
        let os = daemon.hypervisor.os.lock().unwrap();
        os.commands.iter().any(is_sign_in)
    })
    .await;
    app.client
        .call::<method::EngineCancel>(EngineAuthorizationTarget { id: started.id })
        .await
        .unwrap();
    assert_eq!(app.ended().await, EngineAuthorizationState::Cancelled);
    tokio::time::sleep(ALL_OVER).await;
    app.asks_nothing().await;
    assert_eq!(linux_second(&daemon), None, "nobody was signed in");
    assert_eq!(
        desktop_engine(&app, id).await,
        Some(ClaudeEngineStanding::NeedsAuthorization)
    );
    drop(app);
    daemon.stop().await;
}

fn linux_second(daemon: &RealDaemon) -> Option<String> {
    daemon.hypervisor.os.lock().unwrap().second_email.clone()
}

#[tokio::test]
async fn a_companys_seat_is_not_the_persons_to_decide() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(&server, membership::quick())
    };
    let (daemon, mut app, id) = real(endpoints).await;
    membership::sign_in(&app.client, &server, EMAIL).await;
    let _open = desktop_opens(&daemon, &app, id).await;

    daemon.hypervisor.os.lock().unwrap().desktop_account = Some(SEAT.to_owned());
    eventually(|| async {
        desktop_engine(&app, id).await == Some(ClaudeEngineStanding::NeedsAuthorization)
    })
    .await;
    app.stays_quiet().await;
    assert!(app.told(id).is_empty(), "not for a moment");

    daemon.hypervisor.os.lock().unwrap().desktop_account = Some(DESK.to_owned());
    app.asks(id, Some(DESK)).await;
    drop(app);
    daemon.stop().await;
}
