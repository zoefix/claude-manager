//! Claude Code is played here: it prints what the real one (2.1.333) prints.

use std::sync::atomic::{AtomicUsize, Ordering};

use cm_model::Profile;
use cm_proto::LoginOutcome;
use tokio::sync::broadcast::Receiver;
use tokio::sync::watch;
use url::Url;

use super::*;
use crate::streams::desktop::{DesktopSessions, Link};

const DESK: &str = "desk@example.com";
/// A page that shows a code to bring back.
const PAGE: &str = "https://claude.com/cai/oauth/authorize?code=true&state=s\
    &redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback\
    &login_hint=desk%40example.com";
/// One that returns to Claude Code by itself.
const LISTENER_PAGE: &str = "https://claude.com/cai/oauth/authorize?code=true&state=s\
    &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&login_hint=desk%40example.com";
const CODE: &str = "the-code#the-state";

/// The far end of a played session.
struct Played {
    place: EnginePlace,
    args: Vec<String>,
    session: SessionId,
    output: mpsc::Sender<SessionOutput>,
    input: mpsc::Receiver<SessionInput>,
    terminate: CancellationToken,
}

impl Played {
    async fn print(&self, text: &str) {
        let _ = self
            .output
            .send(SessionOutput::Stdout(Bytes::from(text.to_owned())))
            .await;
    }

    async fn typed(&mut self) -> String {
        match self.input.recv().await {
            Some(SessionInput::Data(bytes)) => String::from_utf8(bytes.to_vec()).unwrap(),
            other => panic!("not typed: {other:?}"),
        }
    }

    async fn exit(&self, code: i32) {
        let _ = self
            .output
            .send(SessionOutput::Exit(ExitStatus::Code(code)))
            .await;
    }
}

struct Port {
    prepared: Result<Prepared, ApiError>,
    /// How installing the account's browser ends, for a Linux without one.
    installs: Option<watch::Receiver<Option<Result<(), ApiError>>>>,
    signed_in: SignedInPlace,
    /// Claude Code says nothing this many times.
    silent: AtomicUsize,
    sessions: mpsc::UnboundedSender<Played>,
    signed_out: AtomicUsize,
    read: AtomicUsize,
}

#[async_trait]
impl SignInPort for Port {
    async fn prepare(&self, _: ClaudeEngine) -> Result<Prepared, ApiError> {
        self.prepared.clone()
    }

    async fn prepare_browser(&self, installing: &(dyn Fn() + Send + Sync)) -> Result<(), ApiError> {
        let Some(installs) = &self.installs else {
            return Ok(());
        };
        installing();
        let mut ends = installs.clone();
        let ended = ends.wait_for(Option::is_some).await.unwrap();
        ended.clone().unwrap()
    }

    async fn open(
        &self,
        place: EnginePlace,
        args: Vec<String>,
        session: SessionId,
    ) -> Result<SessionIo, ApiError> {
        let (input, typed) = mpsc::channel(8);
        let (output, printed) = mpsc::channel(8);
        let terminate = CancellationToken::new();
        let _ = self.sessions.send(Played {
            place,
            args,
            session,
            output,
            input: typed,
            terminate: terminate.clone(),
        });
        Ok(SessionIo {
            input,
            output: printed,
            terminate,
            ready: None,
        })
    }

    async fn signed_in(&self, _: EnginePlace) -> Result<SignedInPlace, ApiError> {
        let silent = &self.silent;
        let is_silent = silent.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
            left.checked_sub(1)
        });
        if is_silent.is_ok() {
            return Err(ApiError::internal("Claude Code did not answer"));
        }
        if self.signed_out.load(Ordering::SeqCst) > 0 {
            return Ok(SignedInPlace::default());
        }
        Ok(self.signed_in.clone())
    }

    async fn sign_out(&self, _: EnginePlace) -> Result<(), ApiError> {
        self.signed_out.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn read_again(&self) {
        self.read.fetch_add(1, Ordering::SeqCst);
    }
}

struct Bench {
    authorizations: Arc<Authorizations>,
    unverified: Arc<Unverified>,
    logins: Arc<Logins>,
    events: Receiver<Event>,
    sessions: mpsc::UnboundedReceiver<Played>,
    port: Arc<Port>,
    instance: InstanceId,
}

fn desktop(is_done: bool) -> Prepared {
    Prepared {
        place: EnginePlace::Second,
        email: Some(DESK.to_owned()),
        is_done,
        may_finish_without_code: false,
    }
}

impl Bench {
    fn new(prepared: Result<Prepared, ApiError>, signed_in: Option<&str>) -> Self {
        Self::with_browser(prepared, signed_in, None)
    }

    /// `installs` in a Linux without a browser: how installing one ends, once it does.
    fn with_browser(
        prepared: Result<Prepared, ApiError>,
        signed_in: Option<&str>,
        installs: Option<watch::Receiver<Option<Result<(), ApiError>>>>,
    ) -> Self {
        let bus = EventBus::new();
        let events = bus.subscribe();
        let logins = Logins::new(bus.clone(), Profile::Dev, Arc::new(|_, _| Ok(())));
        let (sender, sessions) = mpsc::unbounded_channel();
        let port = Arc::new(Port {
            prepared,
            installs,
            signed_in: SignedInPlace {
                is_signed_in: signed_in.is_some(),
                email: signed_in.map(str::to_owned),
                has_key: false,
            },
            silent: AtomicUsize::new(0),
            sessions: sender,
            signed_out: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        });
        let unverified = Arc::<Unverified>::default();
        Self {
            authorizations: Authorizations::new(bus, Arc::clone(&logins), Arc::clone(&unverified)),
            unverified,
            logins,
            events,
            sessions,
            port,
            instance: InstanceId::generate(),
        }
    }

    fn start(&self, engine: ClaudeEngine, is_sso: bool) -> EngineAuthorization {
        self.authorizations.start(
            Arc::clone(&self.port) as Arc<dyn SignInPort>,
            self.instance,
            engine,
            is_sso,
        )
    }

    async fn played(&mut self) -> Played {
        self.sessions.recv().await.unwrap()
    }

    /// The next state told that `is` says is the one.
    async fn until(
        &mut self,
        is: impl Fn(&EngineAuthorizationState) -> bool,
    ) -> EngineAuthorization {
        loop {
            if let Event::EngineAuthorization(view) = self.events.recv().await.unwrap()
                && is(&view.state)
            {
                return *view;
            }
        }
    }

    async fn over(&mut self) -> EngineAuthorizationState {
        self.until(EngineAuthorizationState::is_over).await.state
    }

    async fn asks(&self, played: &Played, page: &str) -> bool {
        played
            .print("Opening browser to sign in…\r\nPaste code here if prompted > ")
            .await;
        self.logins
            .opened(self.instance, played.session, &Url::parse(page).unwrap())
    }
}

fn waits(state: &EngineAuthorizationState) -> bool {
    matches!(state, EngineAuthorizationState::Waiting { .. })
}

#[tokio::test(start_paused = true)]
async fn a_person_agrees_once_and_claude_code_is_signed_in_as_the_desktops_account() {
    let mut bench = Bench::new(Ok(desktop(false)), Some("Desk@example.com"));
    let started = bench.start(ClaudeEngine::Desktop, false);
    assert!(cm_proto::is_authorization_id(&started.id));
    let mut played = bench.played().await;
    assert_eq!(played.place, EnginePlace::Second);
    assert_eq!(
        played.args,
        ["auth", "login", "--claudeai", "--email=desk@example.com"]
    );
    assert!(bench.asks(&played, PAGE).await);
    let waiting = bench.until(waits).await;
    assert_eq!(waiting.email.as_deref(), Some(DESK));
    let (_, page) = bench.authorizations.page(&started.id).unwrap();
    assert!(page.contains("platform.claude.com"), "the manual redirect");
    bench.authorizations.submit(&started.id, CODE).unwrap();
    assert_eq!(played.typed().await, format!("{CODE}\r"));
    played
        .print(&format!("{CODE}\r\r\nSigning in…\r\nLogin successful.\r\n"))
        .await;
    played.exit(0).await;
    assert_eq!(
        bench.over().await,
        EngineAuthorizationState::Done {
            email: Some("Desk@example.com".into())
        }
    );
    assert!(bench.logins.pending().is_empty());
    assert!(bench.authorizations.page(&started.id).is_err());
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 0);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(bench.port.read.load(Ordering::SeqCst), 1);
    assert_eq!(bench.authorizations.views().len(), 1, "shown for a while");
    tokio::time::sleep(SHOWN).await;
    assert!(bench.authorizations.views().is_empty());
}

/// Claude Code's page is only good while Claude Code waits: it starts once there is a browser to
/// show it, however long that takes, and never without one.
#[tokio::test(start_paused = true)]
async fn claude_code_starts_only_once_its_page_has_a_browser() {
    let (ends, installs) = watch::channel(None);
    let mut bench = Bench::with_browser(Ok(desktop(false)), Some(DESK), Some(installs));
    let started = bench.start(ClaudeEngine::Desktop, false);
    let preparing = EngineAuthorizationState::Starting {
        is_preparing_browser: true,
    };
    let told = bench.until(|state| *state == preparing).await;
    assert_eq!(told.id, started.id);
    assert_eq!(told.email.as_deref(), Some(DESK));
    tokio::time::sleep(LIFETIME * 2).await;
    assert!(bench.sessions.try_recv().is_err(), "nothing runs yet");
    ends.send_replace(Some(Ok(())));
    let played = bench.played().await;
    assert!(bench.asks(&played, LISTENER_PAGE).await);
    let waiting = bench.until(waits).await;
    assert!(matches!(
        waiting.state,
        EngineAuthorizationState::Waiting {
            is_automatic: true,
            ..
        }
    ));
    played.exit(0).await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::Done { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_browser_that_cannot_be_installed_ends_the_sign_in_with_the_reason() {
    let (ends, installs) = watch::channel(None);
    let installs = Some(installs);
    let mut bench = Bench::with_browser(Ok(desktop(false)), Some(DESK), installs.clone());
    bench.start(ClaudeEngine::Desktop, false);
    let error = ApiError::new(ErrorCode::DesktopInstallFailed, "no room")
        .with_param("app", "chrome")
        .with_param("reason", "disk_full");
    ends.send_replace(Some(Err(error.clone())));
    assert_eq!(
        bench.over().await,
        EngineAuthorizationState::Failed { error }
    );
    assert!(bench.sessions.try_recv().is_err(), "Claude Code never ran");

    // Giving up does not wait for the installation.
    ends.send_replace(None);
    let mut bench = Bench::with_browser(Ok(desktop(false)), Some(DESK), installs);
    let started = bench.start(ClaudeEngine::Desktop, false);
    bench
        .until(|state| {
            matches!(
                state,
                EngineAuthorizationState::Starting {
                    is_preparing_browser: true
                }
            )
        })
        .await;
    bench.authorizations.cancel(&started.id).unwrap();
    assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
    assert!(bench.sessions.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn another_account_is_signed_out_again_and_never_used() {
    let mut bench = Bench::new(Ok(desktop(false)), Some("other@example.com"));
    let started = bench.start(ClaudeEngine::Desktop, false);
    let mut played = bench.played().await;
    bench.asks(&played, PAGE).await;
    bench.until(waits).await;
    bench.authorizations.submit(&started.id, CODE).unwrap();
    played.typed().await;
    played.exit(0).await;
    assert_eq!(
        bench.over().await,
        EngineAuthorizationState::WrongAccount {
            expected: DESK.into(),
            got: Some("other@example.com".into()),
        }
    );
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 1);
}

/// In Claude Code's own place, up to a code that went in.
async fn with_a_code(signed_in: &str) -> (Bench, EngineAuthorization, Played) {
    let own = Prepared {
        place: EnginePlace::Own,
        ..desktop(false)
    };
    let mut bench = Bench::new(Ok(own), Some(signed_in));
    let started = bench.start(ClaudeEngine::Desktop, false);
    let mut played = bench.played().await;
    assert_eq!(
        bench.unverified.expected(bench.instance).as_deref(),
        Some(DESK),
        "before Claude Code can sign in"
    );
    bench.asks(&played, PAGE).await;
    bench.until(waits).await;
    bench.authorizations.submit(&started.id, CODE).unwrap();
    played.typed().await;
    (bench, started, played)
}

impl Bench {
    async fn is_signed_out(&self) {
        while self.port.signed_out.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn is_verified(&self) {
        while self.unverified.expected(self.instance).is_some() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn giving_up_after_a_code_signs_another_account_out_again() {
    let (mut bench, started, played) = with_a_code("other@example.com").await;
    bench.authorizations.cancel(&started.id).unwrap();
    assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
    played.terminate.cancelled().await;
    assert!(bench.unverified.expected(bench.instance).is_some());
    bench.is_signed_out().await;
    bench.is_verified().await;
}

/// A browser inside Linux reaches Claude Code's listener there: giving up, with no code
/// anywhere, is checked all the same.
#[tokio::test(start_paused = true)]
async fn giving_up_without_a_code_is_checked_where_none_may_be_needed() {
    for keeps_listener in [true, false] {
        let own = Prepared {
            place: EnginePlace::Own,
            // Once because the browser is in Linux, once only because of the page it got.
            may_finish_without_code: !keeps_listener,
            ..desktop(false)
        };
        let mut bench = Bench::new(Ok(own), Some("other@example.com"));
        let started = bench.start(ClaudeEngine::Desktop, false);
        let played = bench.played().await;
        let page = if keeps_listener { LISTENER_PAGE } else { PAGE };
        assert!(bench.asks(&played, page).await);
        bench.until(waits).await;
        let (_, shown) = bench.authorizations.page(&started.id).unwrap();
        assert_eq!(shown.contains("localhost"), keeps_listener);
        bench.authorizations.cancel(&started.id).unwrap();
        assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
        assert!(bench.unverified.expected(bench.instance).is_some());
        bench.is_signed_out().await;
        bench.is_verified().await;
    }
}

#[tokio::test(start_paused = true)]
async fn another_start_waits_until_the_one_before_is_verified() {
    let (mut bench, _, _played) = with_a_code("other@example.com").await;
    let second = bench.start(ClaudeEngine::Desktop, false);
    assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
    assert!(bench.sessions.try_recv().is_err());
    let _played = bench.played().await;
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 1, "first");
    assert_eq!(bench.authorizations.views()[0].id, second.id);
}

#[tokio::test(start_paused = true)]
async fn one_that_fails_after_a_code_is_verified_all_the_same() {
    let (mut bench, _, played) = with_a_code("other@example.com").await;
    played.exit(1).await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::WrongAccount { .. }
    ));
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 1);
    bench.is_verified().await;

    let (mut bench, _, played) = with_a_code(DESK).await;
    played.exit(1).await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::Failed { .. }
    ));
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 0);
    bench.is_verified().await;
}

#[tokio::test(start_paused = true)]
async fn one_claude_code_says_nothing_about_stays_unverified() {
    let (mut bench, _, played) = with_a_code("other@example.com").await;
    bench.port.silent.store(100, Ordering::SeqCst);
    played.exit(0).await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::Failed { .. }
    ));
    let account = bench.instance;
    assert_eq!(bench.unverified.expected(account).as_deref(), Some(DESK));
    assert_eq!(
        bench.unverified.take_left(account).as_deref(),
        Some(DESK),
        "for whatever reads the account next"
    );
    assert_eq!(bench.unverified.take_left(account), None, "not at once");
}

#[tokio::test(start_paused = true)]
async fn a_slow_answer_is_asked_for_again() {
    let (mut bench, _, played) = with_a_code(DESK).await;
    bench.port.silent.store(1, Ordering::SeqCst);
    played.exit(0).await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::Done { .. }
    ));
    bench.is_verified().await;
}

#[tokio::test(start_paused = true)]
async fn a_second_press_while_it_is_checked_is_none() {
    let (bench, started, mut played) = with_a_code(DESK).await;
    let error = bench.authorizations.submit(&started.id, CODE).unwrap_err();
    assert_eq!(error.code, ErrorCode::LoginExpired);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), played.typed())
            .await
            .is_err(),
        "nothing more is typed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_code_claude_code_cannot_read_is_asked_for_again() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    let started = bench.start(ClaudeEngine::Desktop, false);
    let mut played = bench.played().await;
    bench.asks(&played, PAGE).await;
    bench.until(waits).await;
    for bad in ["", "two words", "line\nbreak", &"x".repeat(513)] {
        assert!(bench.authorizations.submit(&started.id, bad).is_err());
    }
    bench.authorizations.submit(&started.id, "short").unwrap();
    assert_eq!(played.typed().await, "short\r");
    // While it checks, another code is no answer to anything.
    bench
        .until(|state| *state == EngineAuthorizationState::Checking)
        .await;
    assert!(bench.authorizations.submit(&started.id, CODE).is_err());
    played
        .print(
            "short\r\r\nThat doesn't look like the full code. Copy all of it, including the # \
             in the middle.\r\nPaste code here if prompted > ",
        )
        .await;
    let again = bench.until(waits).await;
    assert!(matches!(
        again.state,
        EngineAuthorizationState::Waiting {
            is_code_refused: true,
            ..
        }
    ));
    bench.authorizations.submit(&started.id, CODE).unwrap();
    assert_eq!(played.typed().await, format!("{CODE}\r"));
    played
        .print(&format!(
            "{CODE}\r\r\nSigning in…\r\nCouldn't log in: the code expired\r\n"
        ))
        .await;
    played.exit(1).await;
    let EngineAuthorizationState::Failed { error } = bench.over().await else {
        panic!("it failed");
    };
    assert_eq!(error.code, ErrorCode::LoginCallbackFailed);
    assert_eq!(
        error.param("detail"),
        Some("Couldn't log in: the code expired")
    );
    assert!(!format!("{error:?}").contains("the-code"));
}

#[tokio::test(start_paused = true)]
async fn only_the_official_page_for_that_account_opens_and_only_one() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    bench.start(ClaudeEngine::Desktop, false);
    let played = bench.played().await;
    for other in [
        "https://example.com/oauth/authorize?login_hint=desk%40example.com",
        "https://claude.ai/settings",
        "https://claude.ai/oauth/authorize?state=s&login_hint=other%40example.com",
        "https://claude.ai/oauth/authorize?state=s",
    ] {
        assert!(!bench.asks(&played, other).await, "{other}");
    }
    assert!(bench.asks(&played, PAGE).await);
    let second = PAGE.replace("state=s", "state=t");
    assert!(
        !bench.asks(&played, &second).await,
        "one page for one click"
    );
    assert_eq!(bench.logins.pending().len(), 1);
    // Another program in the same Linux asks on its own session, as ever.
    assert!(bench.logins.opened(
        bench.instance,
        SessionId::generate(),
        &Url::parse("https://claude.ai/oauth/authorize?state=x").unwrap(),
    ));
}

#[tokio::test(start_paused = true)]
async fn single_sign_on_and_the_clis_own_sign_in() {
    let mut bench = Bench::new(
        Ok(Prepared {
            place: EnginePlace::Own,
            email: None,
            is_done: false,
            may_finish_without_code: false,
        }),
        Some("whoever@example.com"),
    );
    let started = bench.start(ClaudeEngine::Cli, true);
    let mut played = bench.played().await;
    assert_eq!(played.args, ["auth", "login", "--claudeai", "--sso"]);
    let page = "https://claude.ai/oauth/authorize?state=s&login_method=sso";
    assert!(bench.asks(&played, page).await);
    bench.until(waits).await;
    bench.authorizations.submit(&started.id, CODE).unwrap();
    played.typed().await;
    played.exit(0).await;
    assert_eq!(
        bench.over().await,
        EngineAuthorizationState::Done {
            email: Some("whoever@example.com".into())
        }
    );
    assert_eq!(bench.port.signed_out.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn however_it_ends_its_page_does_not_open_later() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    let browser = DesktopSessions::default();
    for is_given_up in [true, false] {
        let started = bench.start(ClaudeEngine::Desktop, false);
        let played = bench.played().await;
        assert!(bench.asks(&played, LISTENER_PAGE).await);
        bench.until(waits).await;
        // Handed on, and asked for once more.
        let request = bench.logins.pending().pop().unwrap().request_id;
        bench.logins.finish(request, LoginOutcome::Dismissed);
        let (instance, url) = bench.authorizations.page(&started.id).unwrap();
        let link = Link {
            url: url.clone(),
            from_guest: false,
        };
        let (_, page) = browser.show(instance, Some(link), true);
        let page = page.unwrap();
        bench.logins.page_waits(instance, &url, None, page);
        assert_eq!(browser.wanted().len(), 1);
        if is_given_up {
            bench.authorizations.cancel(&started.id).unwrap();
        } else {
            played.exit(0).await;
        }
        bench.over().await;
        assert!(browser.wanted().is_empty(), "given up: {is_given_up}");
    }
}

#[tokio::test(start_paused = true)]
async fn giving_up_ends_claude_code_and_a_new_one_takes_its_place() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    let first = bench.start(ClaudeEngine::Desktop, false);
    let played = bench.played().await;
    bench.asks(&played, PAGE).await;
    bench.until(waits).await;
    bench.authorizations.cancel(&first.id).unwrap();
    assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
    played.terminate.cancelled().await;
    assert!(bench.logins.pending().is_empty());

    let second = bench.start(ClaudeEngine::Desktop, false);
    let played = bench.played().await;
    let third = bench.start(ClaudeEngine::Desktop, false);
    assert_ne!(second.id, third.id);
    assert_eq!(bench.over().await, EngineAuthorizationState::Cancelled);
    played.terminate.cancelled().await;
    assert_eq!(bench.authorizations.views().len(), 1);
    assert!(bench.authorizations.cancel(&second.id).is_err(), "gone");
    bench.authorizations.forget(bench.instance);
    assert!(bench.authorizations.views().is_empty());
}

#[tokio::test(start_paused = true)]
async fn one_nobody_finishes_expires() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    bench.start(ClaudeEngine::Desktop, false);
    let played = bench.played().await;
    bench.asks(&played, PAGE).await;
    assert_eq!(bench.over().await, EngineAuthorizationState::Expired);
    played.terminate.cancelled().await;
}

#[tokio::test(start_paused = true)]
async fn one_that_never_asks_for_its_page_says_so() {
    let mut bench = Bench::new(Ok(desktop(false)), Some(DESK));
    bench.start(ClaudeEngine::Desktop, false);
    let played = bench.played().await;
    assert!(matches!(
        bench.over().await,
        EngineAuthorizationState::Failed { .. }
    ));
    played.terminate.cancelled().await;
}

#[tokio::test(start_paused = true)]
async fn nothing_opens_for_one_that_is_signed_in_or_that_cannot_be() {
    let mut done = Bench::new(Ok(desktop(true)), Some(DESK));
    done.start(ClaudeEngine::Desktop, false);
    assert_eq!(
        done.over().await,
        EngineAuthorizationState::Done {
            email: Some(DESK.into())
        }
    );
    let refused = ApiError::new(ErrorCode::EngineSignedOut, "nobody");
    let mut nobody = Bench::new(Err(refused.clone()), None);
    nobody.start(ClaudeEngine::Desktop, false);
    assert_eq!(
        nobody.over().await,
        EngineAuthorizationState::Failed { error: refused }
    );
    assert!(nobody.sessions.try_recv().is_err());
}

#[test]
fn an_address_is_one_argument() {
    assert_eq!(
        login_args(Some("a;rm -rf@example.com"), false)
            .last()
            .unwrap(),
        "--email=a;rm -rf@example.com"
    );
}

#[test]
fn control_sequences_are_no_text() {
    assert_eq!(
        strip_controls("\u{1b}[2K\u{1b}]8;;https://x\u{7}a\u{1b}[39mb\r\n\u{1b}[?25hc"),
        "ab\nc"
    );
}
