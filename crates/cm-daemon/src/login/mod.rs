//! Signing in to Claude in the account's own browser.
//!
//! 1. Claude Code inside Linux asks to open a page; cm-guest catches the request in the
//!    terminal output. Pages on the sign-in sites become pending requests (`login.requested`),
//!    and the app is brought up if no window of it listens.
//! 2. The page opens in Google Chrome in the same Linux (`crate::guest_browser`) and nowhere
//!    else. `localhost` there is Claude Code's own, so its link stays as it is, and signing in
//!    finishes without a code.
//! 3. While Linux has no Google Chrome the request is held: it says so (`LoginRequest::browser`),
//!    keeps no time, and goes on once Chrome is installed.
//!
//! A request ends when its page was handed over or a client dismisses it, the session that
//! asked ends, or after a while (`login.finished`). A page still waiting for Google Chrome is
//! not shown once the session ends. Addresses are logged without their query, which holds the
//! state.

mod urls;

pub(crate) use urls::{
    has_listener_redirect, is_authorization, is_manual_sign_in, is_openai_authorization,
    listener_port,
};

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, LoginRequestId, Profile, SessionId};
use cm_platform::AppLaunch;
use cm_proto::{ApiError, Event, LoginBrowser, LoginFinished, LoginOutcome, LoginRequest};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;
use url::Url;

use crate::errors::Chain;
use crate::events::EventBus;
use crate::guest_browser::WaitingPage;
use crate::options::AppOpener;

/// Sign-in links are short-lived; one left this long is not coming back.
const REQUEST_LIFETIME: Duration = Duration::from_secs(15 * 60);
const MAX_PENDING_PER_ACCOUNT: usize = 4;
const MAX_PENDING: usize = 16;
/// Ended requests remembered so that dismissing one again is not an error.
const REMEMBERED_ENDINGS: usize = 32;

pub(crate) struct Logins {
    events: EventBus,
    /// The app to bring up when no window of it listens.
    app_id: &'static str,
    open_app: AppOpener,
    gui_clients: watch::Sender<usize>,
    state: Mutex<State>,
    myself: Weak<Logins>,
}

#[derive(Default)]
struct State {
    pending: Vec<Pending>,
    ended: VecDeque<LoginRequestId>,
    /// Sessions that sign Claude Code in for the app (`crate::engines`).
    expected: HashMap<SessionId, Expected>,
    /// The last page of each session that had to wait for Google Chrome, which may have it since.
    waiting: HashMap<SessionId, WaitingPage>,
}

/// The one page such a session may ask for.
struct Expected {
    /// The account it is for, when that is known.
    email: Option<String>,
    /// What it asked for, kept for as long as the session.
    asked: Option<LoginRequest>,
}

struct Pending {
    request: LoginRequest,
    session: SessionId,
    /// The person asked for it, not only a program: once there is a browser, it opens by itself.
    is_persons: bool,
    /// When it is too old; not while it waits for a browser.
    expires: Option<Instant>,
}

impl Logins {
    pub(crate) fn new(events: EventBus, profile: Profile, open_app: AppOpener) -> Arc<Self> {
        Arc::new_cyclic(|myself| Self {
            events,
            app_id: profile.app_id(),
            open_app,
            gui_clients: watch::Sender::new(0),
            state: Mutex::new(State::default()),
            myself: myself.clone(),
        })
    }

    /// Claude Code in `session` asked to open `url`. Anything but a sign-in page is ignored.
    /// Whether `url` became a new pending sign-in.
    pub(crate) fn opened(&self, instance: InstanceId, session: SessionId, url: &Url) -> bool {
        self.request(instance, session, url, None, false)
    }

    /// [`Self::opened`] while the account's Linux has no browser: it waits for one, however long
    /// that takes. `is_persons`: the person asked for it, not only a program in Linux.
    pub(crate) fn held(
        &self,
        instance: InstanceId,
        session: SessionId,
        url: &Url,
        is_persons: bool,
    ) -> bool {
        let waits = Some(LoginBrowser::Preparing);
        self.request(instance, session, url, waits, is_persons)
    }

    fn request(
        &self,
        instance: InstanceId,
        session: SessionId,
        url: &Url,
        browser: Option<LoginBrowser>,
        is_persons: bool,
    ) -> bool {
        let is_expected = self
            .state()
            .expected
            .get(&session)
            .is_none_or(|expected| urls::is_authorization(url, expected.email.as_deref()));
        if !is_expected {
            tracing::warn!(%instance, address = %urls::redacted(url), "ignoring a page that is not the sign-in asked for");
            return false;
        }
        if !urls::is_sign_in_page(url) {
            tracing::warn!(%instance, address = %urls::redacted(url), "ignoring a page that is not a Claude sign-in page");
            return false;
        }
        let is_held = browser.is_some();
        let request = LoginRequest {
            request_id: LoginRequestId::generate(),
            instance,
            url: url.as_str().to_owned(),
            created_at: Timestamp::now(),
            browser,
        };
        let mut dropped = Vec::new();
        let replaced = {
            let mut state = self.state();
            let is_repeat = state
                .pending
                .iter()
                .any(|pending| pending.session == session && pending.request.url == request.url);
            if is_repeat {
                return false;
            }
            if let Some(expected) = state.expected.get_mut(&session) {
                // One page for one sign-in, whatever else its program asks for.
                if expected.asked.is_some() {
                    return false;
                }
                expected.asked = Some(request.clone());
            }
            // Claude Code asks anew: it no longer waits for the page still held for it.
            let replaced = state
                .take(|pending| pending.session == session && pending.request.browser.is_some());
            // Only the newest few per account (and overall) stay pending.
            while state
                .pending
                .iter()
                .filter(|p| p.request.instance == instance)
                .count()
                >= MAX_PENDING_PER_ACCOUNT
                || state.pending.len() >= MAX_PENDING
            {
                let oldest = state
                    .pending
                    .iter()
                    .position(|p| p.request.instance == instance)
                    .unwrap_or(0);
                dropped.push(state.pending.remove(oldest).request);
            }
            state.pending.push(Pending {
                request: request.clone(),
                session,
                is_persons,
                expires: (!is_held).then(|| Instant::now() + REQUEST_LIFETIME),
            });
            replaced
        };
        for old in replaced {
            self.ended(&old, LoginOutcome::Dismissed);
        }
        for old in dropped {
            self.ended(&old, LoginOutcome::Expired);
        }
        tracing::info!(%instance, request = %request.request_id, address = %urls::redacted(url), is_held, "Claude Code asked to sign in");
        let id = request.request_id;
        self.events.publish(Event::LoginRequested(request));
        if !is_held {
            self.expire_later(id);
        }
        self.bring_up_app_unless_watched();
        true
    }

    /// The account's Linux has its browser: the pages held for it go on, and their time starts.
    pub(crate) fn browser_ready(&self, instance: InstanceId) {
        self.held_go_on(instance, None, |_| true);
    }

    /// The browser could not be installed: the pages held for it say why.
    pub(crate) fn browser_failed(&self, instance: InstanceId, error: &ApiError) {
        let failed = LoginBrowser::Failed {
            error: error.clone(),
        };
        self.held_go_on(instance, Some(failed), |waits| {
            *waits == LoginBrowser::Preparing
        });
    }

    /// The person wants the page of the held request `id`: it opens by itself once it can, and
    /// an installation that failed is tried again. False if it is not held.
    pub(crate) fn want_held(&self, id: LoginRequestId) -> bool {
        let instance = {
            let mut state = self.state();
            let Some(held) = state.pending.iter_mut().find(|pending| {
                pending.request.request_id == id && pending.request.browser.is_some()
            }) else {
                return false;
            };
            held.is_persons = true;
            held.request.instance
        };
        self.held_go_on(instance, Some(LoginBrowser::Preparing), |waits| {
            matches!(waits, LoginBrowser::Failed { .. })
        });
        true
    }

    /// Whether the person waits for the page to open, so that it may do so by itself.
    pub(crate) fn is_persons(&self, id: LoginRequestId) -> bool {
        self.state()
            .pending
            .iter()
            .any(|pending| pending.request.request_id == id && pending.is_persons)
    }

    /// Changes what the account's held pages wait for where it is what `is` says, and tells it.
    fn held_go_on(
        &self,
        instance: InstanceId,
        browser: Option<LoginBrowser>,
        is: impl Fn(&LoginBrowser) -> bool,
    ) {
        let is_waiting = browser == Some(LoginBrowser::Preparing);
        let expires = (!is_waiting).then(|| Instant::now() + REQUEST_LIFETIME);
        let changed: Vec<LoginRequest> = self
            .state()
            .pending
            .iter_mut()
            .filter(|pending| {
                pending.request.instance == instance
                    && pending.request.browser.as_ref().is_some_and(&is)
            })
            .map(|pending| {
                pending.request.browser.clone_from(&browser);
                pending.expires = expires;
                pending.request.clone()
            })
            .collect();
        for request in changed {
            if expires.is_some() {
                self.expire_later(request.request_id);
            }
            self.events.publish(Event::LoginRequested(request));
        }
    }

    /// Opens the app when no window of it listens to events, so it can show what one of them
    /// would have.
    pub(crate) fn bring_up_app_unless_watched(&self) {
        if *self.gui_clients.borrow() == 0 {
            self.bring_up_app();
        }
    }

    /// How many windows of the app listen to events.
    pub(crate) fn listening(&self) -> watch::Receiver<usize> {
        self.gui_clients.subscribe()
    }

    /// Opens the app for a small window alone: its main window stays away, and so does the
    /// focus. Whether the app could be opened.
    pub(crate) async fn open_app_in_background(&self) -> bool {
        let app_id = self.app_id;
        let open_app = Arc::clone(&self.open_app);
        let opened =
            tokio::task::spawn_blocking(move || open_app(app_id, AppLaunch::InBackground)).await;
        match opened {
            Ok(Ok(())) => {
                tracing::info!("opened the app out of the way, as no window of it listened");
                true
            }
            Ok(Err(error)) => {
                tracing::warn!(error = %Chain(&error), "could not open the app out of the way");
                false
            }
            Err(_) => false,
        }
    }

    /// `session` signs Claude Code in for the app: it may ask for the official page alone, once,
    /// for `email` when that is given.
    pub(crate) fn expect(&self, session: SessionId, email: Option<String>) {
        self.state()
            .expected
            .insert(session, Expected { email, asked: None });
    }

    /// Whether `session` signs Claude Code in for the app.
    pub(crate) fn is_expected(&self, session: SessionId) -> bool {
        self.state().expected.contains_key(&session)
    }

    /// The expected session whose page the request is.
    pub(crate) fn session_of(&self, id: LoginRequestId) -> Option<SessionId> {
        self.state()
            .expected
            .iter()
            .find(|(_, expected)| {
                expected
                    .asked
                    .as_ref()
                    .is_some_and(|asked| asked.request_id == id)
            })
            .map(|(session, _)| *session)
    }

    /// The page an expected session asked for, opened since or not.
    pub(crate) fn last_of(&self, session: SessionId) -> Option<LoginRequest> {
        self.state()
            .expected
            .get(&session)
            .and_then(|expected| expected.asked.clone())
    }

    /// The page at `url`, shown for the request `login` or because the person asked for it, waits
    /// for the Google Chrome of `instance`. A sign-in's goes with the session that asked for it,
    /// which may have ended by now; any other goes on waiting.
    pub(crate) fn page_waits(
        &self,
        instance: InstanceId,
        url: &str,
        login: Option<LoginRequestId>,
        page: WaitingPage,
    ) {
        let useless = {
            let mut state = self.state();
            let session = state.asker(|request| match login {
                Some(id) => request.request_id == id,
                None => request.instance == instance && request.url == url,
            });
            match session {
                // Claude Code asks anew, or the person does for the same page.
                Some(session) => state.waiting.insert(session, page),
                None => login.is_some().then_some(page),
            }
        };
        if let Some(page) = useless {
            page.take_back();
        }
    }

    /// The session ended, so its sign-in can no longer finish.
    pub(crate) fn session_ended(&self, session: SessionId) {
        let (ended, page) = {
            let mut state = self.state();
            state.expected.remove(&session);
            let page = state.waiting.remove(&session);
            (state.take(|pending| pending.session == session), page)
        };
        if let Some(page) = page {
            page.take_back();
        }
        for request in ended {
            self.ended(&request, LoginOutcome::Expired);
        }
    }

    /// Pending requests, oldest first.
    pub(crate) fn pending(&self) -> Vec<LoginRequest> {
        self.state()
            .pending
            .iter()
            .map(|pending| pending.request.clone())
            .collect()
    }

    /// Whether the request was pending not long ago and has ended since.
    pub(crate) fn has_ended(&self, id: LoginRequestId) -> bool {
        self.state().ended.contains(&id)
    }

    /// Ends a pending request; false if it was no longer pending.
    pub(crate) fn finish(&self, id: LoginRequestId, outcome: LoginOutcome) -> bool {
        let request = {
            let mut state = self.state();
            let Some(index) = state
                .pending
                .iter()
                .position(|p| p.request.request_id == id)
            else {
                return false;
            };
            state.pending.remove(index).request
        };
        self.ended(&request, outcome);
        true
    }

    /// Counts a window of the app that listens to events until the guard drops.
    pub(crate) fn gui_client(self: &Arc<Self>) -> GuiClient {
        self.gui_clients.send_modify(|count| *count += 1);
        GuiClient {
            logins: Arc::clone(self),
        }
    }

    fn ended(&self, request: &LoginRequest, outcome: LoginOutcome) {
        {
            let mut state = self.state();
            if state.ended.len() >= REMEMBERED_ENDINGS {
                state.ended.pop_front();
            }
            state.ended.push_back(request.request_id);
        }
        tracing::info!(instance = %request.instance, request = %request.request_id, ?outcome, "a sign-in request ended");
        self.events.publish(Event::LoginFinished(LoginFinished {
            request_id: request.request_id,
            instance: request.instance,
            outcome,
        }));
    }

    fn expire_later(&self, id: LoginRequestId) {
        let logins = self.myself.clone();
        tokio::spawn(async move {
            tokio::time::sleep(REQUEST_LIFETIME).await;
            // Its time may have started anew since.
            if let Some(logins) = logins.upgrade()
                && logins.is_too_old(id)
            {
                logins.finish(id, LoginOutcome::Expired);
            }
        });
    }

    fn is_too_old(&self, id: LoginRequestId) -> bool {
        let now = Instant::now();
        self.state().pending.iter().any(|pending| {
            pending.request.request_id == id && pending.expires.is_some_and(|at| at <= now)
        })
    }

    /// Opens the app; if that fails, what waits for it is in the snapshot for whenever it opens.
    fn bring_up_app(&self) {
        let app_id = self.app_id;
        let open_app = Arc::clone(&self.open_app);
        tokio::task::spawn_blocking(move || match open_app(app_id, AppLaunch::InFront) {
            Ok(()) => tracing::info!("opened the app, as no window of it listened"),
            Err(error) => {
                tracing::info!(error = %Chain(&error), "could not open the app");
            }
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the lists consistent, even one interrupted by a panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    /// The session whose sign-in `is` says: one that is pending, or of those that sign Claude Code
    /// in for the app.
    fn asker(&self, is: impl Fn(&LoginRequest) -> bool) -> Option<SessionId> {
        let mut pending = self.pending.iter();
        if let Some(pending) = pending.find(|pending| is(&pending.request)) {
            return Some(pending.session);
        }
        let mut expected = self.expected.iter();
        let asked_so = |expected: &Expected| expected.asked.as_ref().is_some_and(&is);
        let (session, _) = expected.find(|(_, expected)| asked_so(expected))?;
        Some(*session)
    }

    /// Takes the requests out of the pending ones that `is` says.
    fn take(&mut self, is: impl Fn(&Pending) -> bool) -> Vec<LoginRequest> {
        let (taken, kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.pending).into_iter().partition(is);
        self.pending = kept;
        taken.into_iter().map(|pending| pending.request).collect()
    }
}

/// A subscribed window of the app; dropping it stops counting it.
pub(crate) struct GuiClient {
    logins: Arc<Logins>,
}

impl Drop for GuiClient {
    fn drop(&mut self) {
        self.logins.gui_clients.send_modify(|count| *count -= 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streams::desktop::{DesktopSessions, Link};

    fn logins() -> (Arc<Logins>, tokio::sync::broadcast::Receiver<Event>) {
        let events = EventBus::new();
        let receiver = events.subscribe();
        let logins = Logins::new(events, Profile::Dev, Arc::new(|_, _| Ok(())));
        (logins, receiver)
    }

    fn page(state: &str) -> Url {
        Url::parse(&format!("https://claude.ai/oauth/authorize?state={state}")).unwrap()
    }

    #[tokio::test]
    async fn sign_in_pages_become_pending_until_their_session_ends() {
        let (logins, mut events) = logins();
        let instance = InstanceId::generate();
        let session = SessionId::generate();
        assert!(!logins.opened(
            instance,
            session,
            &Url::parse("https://example.com/").unwrap(),
        ));
        assert!(logins.pending().is_empty());
        assert!(logins.opened(instance, session, &page("a")));
        assert!(
            !logins.opened(instance, session, &page("a")),
            "a repeat is not new"
        );
        assert_eq!(logins.pending().len(), 1);
        let Ok(Event::LoginRequested(request)) = events.recv().await else {
            panic!("a request is announced");
        };
        assert_eq!(request.instance, instance);
        assert!(!logins.has_ended(request.request_id));
        logins.session_ended(session);
        assert!(logins.pending().is_empty());
        let Ok(Event::LoginFinished(finished)) = events.recv().await else {
            panic!("its end is announced");
        };
        assert_eq!(finished.outcome, LoginOutcome::Expired);
        assert!(logins.has_ended(request.request_id));
        assert!(!logins.has_ended(LoginRequestId::generate()));
    }

    #[tokio::test]
    async fn a_request_keeps_claude_codes_own_link() {
        let (logins, _events) = logins();
        let instance = InstanceId::generate();
        let local = "https://claude.ai/oauth/authorize?code=true\
            &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=s";
        // With or without a browser in Linux: nothing is made of it for another one.
        let page = Url::parse(local).unwrap();
        assert!(logins.opened(instance, SessionId::generate(), &page));
        assert!(logins.held(instance, SessionId::generate(), &page, true));
        assert!(logins.pending().iter().all(|request| request.url == local));
        // Only sign-in pages, as ever.
        let other = Url::parse("https://example.com/oauth/authorize").unwrap();
        let session = SessionId::generate();
        assert!(!logins.opened(instance, session, &other));
        assert!(!logins.held(instance, session, &other, true));
        assert_eq!(logins.pending().len(), 2);
        assert!(!logins.is_expected(session));
        logins.expect(session, None);
        assert!(logins.is_expected(session));
    }

    /// What the next event says of a request: its id, and what it waits for.
    async fn told(
        events: &mut tokio::sync::broadcast::Receiver<Event>,
    ) -> (LoginRequestId, Option<LoginBrowser>) {
        match events.recv().await {
            Ok(Event::LoginRequested(request)) => (request.request_id, request.browser),
            other => panic!("not a request: {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_request_keeps_no_time_until_there_is_a_browser() {
        let (logins, mut events) = logins();
        let (instance, other) = (InstanceId::generate(), InstanceId::generate());
        assert!(logins.held(instance, SessionId::generate(), &page("a"), true));
        assert!(logins.held(other, SessionId::generate(), &page("b"), false));
        let (id, waits) = told(&mut events).await;
        assert_eq!(waits, Some(LoginBrowser::Preparing));
        let (theirs, _) = told(&mut events).await;
        assert!(logins.is_persons(id));
        assert!(!logins.is_persons(theirs));

        // The installation takes longer than a request ever waits for its page.
        tokio::time::sleep(REQUEST_LIFETIME * 2).await;
        assert_eq!(logins.pending().len(), 2);
        logins.browser_ready(instance);
        assert_eq!(told(&mut events).await, (id, None), "the same request");
        tokio::time::sleep(REQUEST_LIFETIME - Duration::from_secs(1)).await;
        assert_eq!(logins.pending().len(), 2);
        tokio::time::sleep(Duration::from_secs(2)).await;
        let left = logins.pending();
        assert_eq!(left.len(), 1, "its time started with the browser");
        assert_eq!(left[0].request_id, theirs, "another account's still waits");
        assert!(logins.has_ended(id));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_installation_is_told_and_tried_again() {
        let (logins, mut events) = logins();
        let instance = InstanceId::generate();
        logins.held(instance, SessionId::generate(), &page("a"), false);
        let (id, _) = told(&mut events).await;
        let error = ApiError::internal("no room");
        logins.browser_failed(instance, &error);
        let failed = Some(LoginBrowser::Failed { error });
        assert_eq!(told(&mut events).await, (id, failed));

        // Long before it is too old the person tries again, and it takes as long as it takes.
        tokio::time::sleep(REQUEST_LIFETIME / 2).await;
        assert!(logins.want_held(id));
        assert_eq!(told(&mut events).await, (id, Some(LoginBrowser::Preparing)));
        assert!(logins.is_persons(id), "whoever asked first");
        assert!(logins.want_held(id), "again changes nothing");
        tokio::time::sleep(REQUEST_LIFETIME * 2).await;
        logins.browser_ready(instance);
        assert_eq!(told(&mut events).await, (id, None));
        assert!(!logins.want_held(id), "nothing holds it now");
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_left_of_a_held_request_claude_code_gave_up() {
        let (logins, mut events) = logins();
        let instance = InstanceId::generate();
        let session = SessionId::generate();
        logins.held(instance, session, &page("a"), true);
        let (first, _) = told(&mut events).await;
        // `/login` once more in the same terminal: the page before leads nowhere.
        logins.held(instance, session, &page("b"), true);
        let Ok(Event::LoginFinished(finished)) = events.recv().await else {
            panic!("the end of the first is announced");
        };
        assert_eq!(finished.request_id, first);
        assert_eq!(finished.outcome, LoginOutcome::Dismissed, "no news");
        let (second, _) = told(&mut events).await;
        logins.session_ended(session);
        let Ok(Event::LoginFinished(finished)) = events.recv().await else {
            panic!("the end of the second is announced");
        };
        assert_eq!(finished.request_id, second);
        assert_eq!(finished.outcome, LoginOutcome::Expired);
        // The browser comes too late for both.
        logins.browser_ready(instance);
        assert!(logins.pending().is_empty());
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_page_that_waits_goes_with_the_session_that_asked_for_it() {
        let (logins, _events) = logins();
        let browser = DesktopSessions::default();
        let instance = InstanceId::generate();
        let (terminal, apps) = (SessionId::generate(), SessionId::generate());
        let show = |url: &Url, login: Option<LoginRequestId>| {
            let link = Link {
                url: url.to_string(),
                from_guest: true,
            };
            let (_, page) = browser.show(instance, Some(link), false);
            logins.page_waits(instance, url.as_str(), login, page.unwrap());
        };
        let is_wanted = || !browser.wanted().is_empty();
        let asked = |session: SessionId, state: &str| {
            assert!(logins.opened(instance, session, &page(state)));
            logins.pending().pop().unwrap().request_id
        };
        // Nothing is pending any more once the page is handed on. Asked anew, both go.
        for state in ["a", "b"] {
            let id = asked(terminal, state);
            show(&page(state), Some(id));
            logins.finish(id, LoginOutcome::Dismissed);
        }
        logins.session_ended(SessionId::generate());
        assert!(is_wanted(), "somebody else's session");
        logins.session_ended(terminal);
        assert!(!is_wanted());

        // The app's own, whose page the person asks for once more.
        logins.expect(apps, None);
        let id = asked(apps, "c");
        logins.finish(id, LoginOutcome::Dismissed);
        show(&page("c"), None);
        assert!(is_wanted());
        logins.session_ended(apps);
        assert!(!is_wanted());

        // It ended while its page was on the way.
        let id = asked(terminal, "d");
        logins.session_ended(terminal);
        show(&page("d"), Some(id));
        assert!(!is_wanted());

        // Any other page is nobody's sign-in.
        show(&Url::parse("https://example.com/").unwrap(), None);
        logins.session_ended(terminal);
        assert!(is_wanted());
    }

    #[tokio::test]
    async fn only_a_few_requests_stay_pending() {
        let (logins, _events) = logins();
        let instance = InstanceId::generate();
        for index in 0..10 {
            logins.opened(instance, SessionId::generate(), &page(&index.to_string()));
        }
        let pending = logins.pending();
        assert_eq!(pending.len(), MAX_PENDING_PER_ACCOUNT);
        assert!(pending.last().unwrap().url.ends_with("state=9"));

        for _ in 0..MAX_PENDING {
            logins.opened(InstanceId::generate(), SessionId::generate(), &page("x"));
        }
        assert_eq!(logins.pending().len(), MAX_PENDING);
    }
}
