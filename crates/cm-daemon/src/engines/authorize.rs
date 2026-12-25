//! Signing Claude Code in to an engine's account with its own `claude auth login`
//! (`docs/engines.md`〈授權〉): the official page opens in the account's browser, as every sign-in
//! Claude Code asks for (`crate::login`), and the code it shows goes to Claude Code's prompt. Only
//! a person's click starts one, through the app's windows. No token passes here; the code goes
//! straight to Claude Code, never into a log, an event or an error.
//!
//! Where the account's browser is inside its Linux, the page returns to Claude Code there,
//! which signs in without any code. Its result is therefore always checked, also when it was
//! given up before a code went in.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use cm_instance::{EnginePlace, SignedInPlace};
use cm_model::{InstanceId, SessionId};
use cm_proto::{
    ApiError, ClaudeEngine, EngineAuthorization, EngineAuthorizationState, ErrorCode, Event,
    ExitStatus, LoginRequest, MAX_ENGINE_CODE_CHARS,
};
use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::launch::{is_same_email, key_comes_first};
use super::unverified::Unverified;
use crate::events::EventBus;
use crate::login::Logins;
use crate::runtime::{SessionInput, SessionIo, SessionOutput};

/// A page's link lasts this long (`crate::login`); so does waiting for its code.
const LIFETIME: Duration = Duration::from_secs(15 * 60);
/// One that ended is still shown this long.
const SHOWN: Duration = Duration::from_secs(5 * 60);
/// Claude Code asks for its page within this once it runs.
const PAGE_WAIT: Duration = Duration::from_secs(60);
/// How Claude Code asks, on a line of its own, for another code after one it cannot read.
const PROMPT_AGAIN: &str = "\nPaste code here";
const FAILED: &str = "Couldn't log in";
const MAX_OUTPUT: usize = 16 * 1024;
const MAX_REASON_CHARS: usize = 200;
/// Claude Code that was told to end is gone within this (`runtime::real::session`).
const END_WAIT: Duration = Duration::from_secs(6);
/// How often a result is asked for, and how long apart.
const VERIFY_TRIES: u32 = 3;
const VERIFY_EVERY: Duration = Duration::from_secs(3);

/// What an authorization needs of its account.
#[async_trait]
pub(crate) trait SignInPort: Send + Sync {
    /// Linux up, and where the engine's account signs in: whom for, when that is known.
    async fn prepare(&self, engine: ClaudeEngine) -> Result<Prepared, ApiError>;
    /// The account's browser, installed when Linux has none, which `installing` is told first.
    async fn prepare_browser(&self, installing: &(dyn Fn() + Send + Sync)) -> Result<(), ApiError>;
    /// `claude` with `args` in a terminal, in `place`, as `session`.
    async fn open(
        &self,
        place: EnginePlace,
        args: Vec<String>,
        session: SessionId,
    ) -> Result<SessionIo, ApiError>;
    async fn signed_in(&self, place: EnginePlace) -> Result<SignedInPlace, ApiError>;
    async fn sign_out(&self, place: EnginePlace) -> Result<(), ApiError>;
    /// Reads the account's sign-ins again.
    async fn read_again(&self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    pub(crate) place: EnginePlace,
    /// Claude Desktop's account: the only one that counts. For `cli`, whose sign-in ended.
    pub(crate) email: Option<String>,
    /// The engine's account is signed in already.
    pub(crate) is_done: bool,
    /// The browser reaches Claude Code's own listener (it is inside the account's Linux), so
    /// the sign-in can finish with no code passing here.
    pub(crate) may_finish_without_code: bool,
}

pub(crate) struct Authorizations {
    events: EventBus,
    logins: Arc<Logins>,
    unverified: Arc<Unverified>,
    entries: Mutex<HashMap<InstanceId, Entry>>,
    /// One at a time in an account, until its result is verified.
    turns: Mutex<HashMap<InstanceId, Arc<tokio::sync::Mutex<()>>>>,
}

struct Entry {
    view: EngineAuthorization,
    /// The official page, for opening it again; with the state of the sign-in in its query.
    page: Option<String>,
    codes: mpsc::Sender<SecretString>,
    cancel: CancellationToken,
}

impl Authorizations {
    pub(crate) fn new(
        events: EventBus,
        logins: Arc<Logins>,
        unverified: Arc<Unverified>,
    ) -> Arc<Self> {
        Arc::new(Self {
            events,
            logins,
            unverified,
            entries: Mutex::default(),
            turns: Mutex::default(),
        })
    }

    fn turn(&self, instance: InstanceId) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(turns.entry(instance).or_default())
    }

    /// Starts one, in place of any of the account's under way.
    pub(crate) fn start(
        self: &Arc<Self>,
        port: Arc<dyn SignInPort>,
        instance: InstanceId,
        engine: ClaudeEngine,
        is_sso: bool,
    ) -> EngineAuthorization {
        let (codes, waiting) = mpsc::channel(4);
        let cancel = CancellationToken::new();
        let view = EngineAuthorization {
            id: crate::chat::launch::random_hex(16),
            instance,
            engine,
            email: None,
            is_sso,
            state: EngineAuthorizationState::Starting {
                is_preparing_browser: false,
            },
            started_at: Timestamp::now(),
        };
        let replaced = self.entries().insert(
            instance,
            Entry {
                view: view.clone(),
                page: None,
                codes,
                cancel: cancel.clone(),
            },
        );
        if let Some(replaced) = replaced {
            replaced.cancel.cancel();
            if !replaced.view.state.is_over() {
                self.tell(EngineAuthorization {
                    state: EngineAuthorizationState::Cancelled,
                    ..replaced.view
                });
            }
        }
        tracing::info!(%instance, id = %view.id, engine = engine.as_str(), is_sso, "a sign-in of Claude Code was asked for");
        self.tell(view.clone());
        let run = Run {
            authorizations: Arc::clone(self),
            port,
            id: view.id.clone(),
            instance,
            engine,
            is_sso,
            cancel,
            attempt: Mutex::default(),
        };
        tokio::spawn(run.run(waiting));
        view
    }

    /// Every one under way, and those that just ended.
    pub(crate) fn views(&self) -> Vec<EngineAuthorization> {
        self.entries()
            .values()
            .map(|entry| entry.view.clone())
            .collect()
    }

    /// Whether one of the account's is under way.
    pub(crate) fn is_under_way(&self, instance: InstanceId) -> bool {
        self.entries()
            .get(&instance)
            .is_some_and(|entry| !entry.view.state.is_over())
    }

    /// The code the page shows, on its way to Claude Code.
    pub(crate) fn submit(&self, id: &str, code: &str) -> Result<EngineAuthorization, ApiError> {
        let code = code.trim();
        let is_code = !code.is_empty()
            && code.chars().count() <= MAX_ENGINE_CODE_CHARS
            && code.chars().all(|character| character.is_ascii_graphic());
        if !is_code {
            return Err(ApiError::invalid_request("not a code of the sign-in page"));
        }
        let view = {
            let mut entries = self.entries();
            let entry = entries
                .values_mut()
                .find(|entry| entry.view.id == id)
                .ok_or_else(|| ApiError::not_found("authorization", "?"))?;
            if !matches!(entry.view.state, EngineAuthorizationState::Waiting { .. }) {
                return Err(over(id));
            }
            entry
                .codes
                .try_send(SecretString::from(code))
                .map_err(|_| over(id))?;
            // From here on: a second press is none.
            entry.view.state = EngineAuthorizationState::Checking;
            entry.view.clone()
        };
        self.tell(view.clone());
        Ok(view)
    }

    /// The page of one that waits.
    pub(crate) fn page(&self, id: &str) -> Result<(InstanceId, String), ApiError> {
        let entries = self.entries();
        let entry = find(&entries, id)?;
        match (&entry.page, entry.view.state.is_over()) {
            (Some(page), false) => Ok((entry.view.instance, page.clone())),
            _ => Err(over(id)),
        }
    }

    /// Gives it up; one that ended is left as it is.
    pub(crate) fn cancel(&self, id: &str) -> Result<(), ApiError> {
        find(&self.entries(), id)?.cancel.cancel();
        Ok(())
    }

    /// Gives up the account's, if one is under way: whoever shows it hears so.
    pub(crate) fn give_up(&self, instance: InstanceId) {
        if let Some(entry) = self.entries().get(&instance) {
            entry.cancel.cancel();
        }
    }

    /// The account's sign-ins were deleted: none is left to be verified.
    pub(crate) async fn signed_out(&self, instance: InstanceId) {
        self.unverified.verified(instance).await;
    }

    /// The account goes away.
    pub(crate) fn forget(&self, instance: InstanceId) {
        if let Some(entry) = self.entries().remove(&instance) {
            entry.cancel.cancel();
        }
    }

    /// Changes the one called `id` while it is the account's; whether it was.
    fn change(&self, instance: InstanceId, id: &str, change: impl FnOnce(&mut Entry)) -> bool {
        let view = {
            let mut entries = self.entries();
            let Some(entry) = entries
                .get_mut(&instance)
                .filter(|entry| entry.view.id == id)
            else {
                return false;
            };
            let before = entry.view.clone();
            change(entry);
            (entry.view != before).then(|| entry.view.clone())
        };
        if let Some(view) = view {
            self.tell(view);
        }
        true
    }

    fn tell(&self, view: EngineAuthorization) {
        self.events
            .publish(Event::EngineAuthorization(Box::new(view)));
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<InstanceId, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn find<'a>(entries: &'a HashMap<InstanceId, Entry>, id: &str) -> Result<&'a Entry, ApiError> {
    entries
        .values()
        .find(|entry| entry.view.id == id)
        .ok_or_else(|| ApiError::not_found("authorization", "?"))
}

fn over(_id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::LoginExpired,
        "the sign-in does not wait for anything now",
    )
}

/// One authorization from its click to its end.
struct Run {
    authorizations: Arc<Authorizations>,
    port: Arc<dyn SignInPort>,
    id: String,
    instance: InstanceId,
    engine: ClaudeEngine,
    is_sso: bool,
    cancel: CancellationToken,
    /// What Claude Code was started for.
    attempt: Mutex<Option<Attempt>>,
}

#[derive(Clone)]
struct Attempt {
    prepared: Prepared,
    /// A code went in: Claude Code may have signed in, whatever it said.
    has_code: bool,
    /// The page it asked for returns to its own listener: it may sign in without a code.
    has_listener: bool,
    /// Claude Code ended by itself, and said how.
    exit: Option<ExitStatus>,
}

impl Run {
    async fn run(self, mut codes: mpsc::Receiver<SecretString>) {
        let cancel = self.cancel.clone();
        let turn = self.authorizations.turn(self.instance);
        let ended = tokio::select! {
            turn = turn.lock_owned() => Some(turn),
            () = cancel.cancelled() => None,
        };
        let ended = match ended {
            None => EngineAuthorizationState::Cancelled,
            Some(_turn) => {
                let ended = tokio::select! {
                    ended = self.sign_in(&mut codes) => ended,
                    () = cancel.cancelled() => EngineAuthorizationState::Cancelled,
                };
                if ended == EngineAuthorizationState::Cancelled {
                    self.set(EngineAuthorizationState::Cancelled);
                }
                self.verified(ended).await
            }
        };
        tracing::info!(instance = %self.instance, id = %self.id, ended = word(&ended), "a sign-in of Claude Code ended");
        self.set(ended);
        self.port.read_again().await;
        tokio::time::sleep(SHOWN).await;
        let mut entries = self.authorizations.entries();
        if entries
            .get(&self.instance)
            .is_some_and(|entry| entry.view.id == self.id)
        {
            entries.remove(&self.instance);
        }
    }

    fn attempted(&self, change: impl FnOnce(&mut Attempt)) {
        let mut attempt = self.attempt.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(attempt) = &mut *attempt {
            change(attempt);
        }
    }

    /// `ended`, once nothing Claude Code may have signed in to is left unverified: whatever the
    /// run ended as, another account than Claude Desktop's is signed out again.
    async fn verified(&self, ended: EngineAuthorizationState) -> EngineAuthorizationState {
        let attempt = self
            .attempt
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(attempt) = attempt.filter(|_| self.engine == ClaudeEngine::Desktop) else {
            return ended;
        };
        let is_known = matches!(
            ended,
            EngineAuthorizationState::Done { .. } | EngineAuthorizationState::WrongAccount { .. }
        );
        let may_have_signed_in =
            attempt.has_code || attempt.has_listener || attempt.prepared.may_finish_without_code;
        if is_known || !may_have_signed_in {
            self.authorizations.unverified.verified(self.instance).await;
            return ended;
        }
        if attempt.exit.is_none() {
            tokio::time::sleep(END_WAIT).await;
        }
        for left in (0..VERIFY_TRIES).rev() {
            match self.check(&attempt.prepared).await {
                Ok(found) => {
                    self.authorizations.unverified.verified(self.instance).await;
                    let is_news = match found {
                        EngineAuthorizationState::WrongAccount { .. } => true,
                        // Its first answer did not come.
                        EngineAuthorizationState::Done { .. } => {
                            attempt.exit == Some(ExitStatus::Code(0))
                        }
                        _ => false,
                    };
                    let is_cancelled = ended == EngineAuthorizationState::Cancelled;
                    return if is_news && !is_cancelled {
                        found
                    } else {
                        ended
                    };
                }
                Err(error) if left == 0 => {
                    tracing::warn!(instance = %self.instance, id = %self.id, code = %error.code, "a sign-in could not be verified; nothing uses it until it is");
                }
                Err(_) => tokio::time::sleep(VERIFY_EVERY).await,
            }
        }
        self.authorizations.unverified.ended(self.instance);
        ended
    }

    fn set(&self, state: EngineAuthorizationState) {
        self.authorizations
            .change(self.instance, &self.id, |entry| entry.view.state = state);
    }

    async fn sign_in(&self, codes: &mut mpsc::Receiver<SecretString>) -> EngineAuthorizationState {
        match self.claude(codes).await {
            Ok(state) => state,
            Err(error) => EngineAuthorizationState::Failed { error },
        }
    }

    async fn claude(
        &self,
        codes: &mut mpsc::Receiver<SecretString>,
    ) -> Result<EngineAuthorizationState, ApiError> {
        let prepared = self.port.prepare(self.engine).await?;
        self.authorizations
            .change(self.instance, &self.id, |entry| {
                entry.view.email.clone_from(&prepared.email);
            });
        if prepared.is_done {
            return Ok(EngineAuthorizationState::Done {
                email: prepared.email,
            });
        }
        // Before Claude Code starts: its page is only good while it waits, and opens nowhere else.
        self.port
            .prepare_browser(&|| {
                self.set(EngineAuthorizationState::Starting {
                    is_preparing_browser: true,
                });
            })
            .await?;
        *self.attempt.lock().unwrap_or_else(PoisonError::into_inner) = Some(Attempt {
            prepared: prepared.clone(),
            has_code: false,
            has_listener: false,
            exit: None,
        });
        if self.engine == ClaudeEngine::Desktop
            && prepared.place == EnginePlace::Own
            && let Some(email) = &prepared.email
        {
            let unverified = &self.authorizations.unverified;
            unverified.begin(self.instance, email).await?;
        }
        let session = SessionId::generate();
        let logins = Arc::clone(&self.authorizations.logins);
        // Before Claude Code can ask for anything: only its own page, for this account.
        logins.expect(session, prepared.email.clone());
        let _session = EndOfSession {
            logins: Arc::clone(&logins),
            session,
        };
        let events = self.authorizations.events.subscribe();
        let io = self
            .port
            .open(
                prepared.place,
                login_args(prepared.email.as_deref(), self.is_sso),
                session,
            )
            .await?;
        let exit = self.follow(io, session, events, codes).await?;
        match exit {
            Follow::Exited { is_fine: true, .. } => self.check(&prepared).await,
            Follow::Exited { reason, .. } => Ok(EngineAuthorizationState::Failed {
                error: login_failed(reason),
            }),
            Follow::Expired => Ok(EngineAuthorizationState::Expired),
        }
    }

    /// Claude Code's terminal until it ends.
    async fn follow(
        &self,
        mut io: SessionIo,
        session: SessionId,
        mut events: tokio::sync::broadcast::Receiver<Event>,
        codes: &mut mpsc::Receiver<SecretString>,
    ) -> Result<Follow, ApiError> {
        let _end = io.terminate.clone().drop_guard();
        if let Some(ready) = io.ready.take() {
            ready
                .await
                .map_err(|_| ApiError::internal("Claude Code did not start"))??;
        }
        let expires = Instant::now() + LIFETIME;
        let mut page_due = Some(Instant::now() + PAGE_WAIT);
        let mut screen = Screen::default();
        loop {
            let deadline = page_due.map_or(expires, |due| due.min(expires));
            tokio::select! {
                output = io.output.recv() => match output {
                    Some(SessionOutput::Stdout(bytes) | SessionOutput::Stderr(bytes)) => {
                        if screen.read(&bytes) && let Some(request) = self.pending(session) {
                            self.set(EngineAuthorizationState::Waiting {
                                request: request.request_id,
                                is_code_refused: true,
                                is_automatic: false,
                            });
                        }
                    }
                    Some(SessionOutput::Clipboard(_)) => {}
                    Some(SessionOutput::Exit(status)) => {
                        self.attempted(|attempt| attempt.exit = Some(status));
                        return Ok(Follow::Exited {
                            is_fine: status == ExitStatus::Code(0),
                            reason: screen.reason(),
                        });
                    }
                    None => return Ok(Follow::Exited { is_fine: false, reason: None }),
                },
                event = events.recv() => match event {
                    Ok(Event::LoginRequested(request)) if page_due.is_some() => {
                        if self.authorizations.logins.session_of(request.request_id) == Some(session) {
                            page_due = None;
                            self.waits(&request);
                        }
                    }
                    Ok(_) => {}
                    // Behind: the page may have come meanwhile.
                    Err(RecvError::Lagged(_)) => {
                        if page_due.is_some() && let Some(request) = self.pending(session) {
                            page_due = None;
                            self.waits(&request);
                        }
                    }
                    Err(RecvError::Closed) => return Err(ApiError::internal("the daemon is stopping")),
                },
                code = codes.recv() => {
                    let Some(code) = code else { return Ok(Follow::Expired) };
                    self.attempted(|attempt| attempt.has_code = true);
                    screen.sent(&code);
                    let line = format!("{}\r", code.expose_secret());
                    if io.input.send(SessionInput::Data(Bytes::from(line))).await.is_err() {
                        return Ok(Follow::Exited { is_fine: false, reason: None });
                    }
                }
                () = tokio::time::sleep_until(deadline) => {
                    if page_due.is_some() && Instant::now() < expires {
                        return Err(ApiError::internal("Claude Code did not ask for its sign-in page"));
                    }
                    return Ok(Follow::Expired);
                }
            }
        }
    }

    /// The session's page while it is remembered: after the browser opened it, what the entry
    /// kept says where it went.
    fn pending(&self, session: SessionId) -> Option<LoginRequest> {
        self.authorizations.logins.last_of(session)
    }

    fn waits(&self, request: &LoginRequest) {
        let is_automatic = crate::login::has_listener_redirect(&request.url);
        if is_automatic {
            self.attempted(|attempt| attempt.has_listener = true);
        }
        self.authorizations
            .change(self.instance, &self.id, |entry| {
                entry.page = Some(request.url.clone());
                entry.view.state = EngineAuthorizationState::Waiting {
                    request: request.request_id,
                    is_code_refused: false,
                    is_automatic,
                };
            });
    }

    /// Claude Code says it signed in: as whom, by its own word.
    async fn check(&self, prepared: &Prepared) -> Result<EngineAuthorizationState, ApiError> {
        let signed_in = self.port.signed_in(prepared.place).await?;
        if !signed_in.is_signed_in {
            return Ok(EngineAuthorizationState::Failed {
                error: if signed_in.has_key {
                    key_comes_first(prepared.email.as_deref())
                } else {
                    login_failed(None)
                },
            });
        }
        if self.engine == ClaudeEngine::Cli {
            return Ok(EngineAuthorizationState::Done {
                email: signed_in.email,
            });
        }
        let Some(expected) = &prepared.email else {
            return Err(ApiError::internal("no account to compare with"));
        };
        let is_expected = signed_in
            .email
            .as_deref()
            .is_some_and(|email| is_same_email(email, expected));
        if is_expected {
            return Ok(EngineAuthorizationState::Done {
                email: signed_in.email,
            });
        }
        // Never used as Claude Desktop's: out again, as `claude auth logout` does.
        tracing::warn!(instance = %self.instance, id = %self.id, "another account than Claude Desktop's was signed in; signing it out");
        self.port.sign_out(prepared.place).await?;
        if self.port.signed_in(prepared.place).await?.is_signed_in {
            return Err(ApiError::internal("Claude Code could not be signed out"));
        }
        Ok(EngineAuthorizationState::WrongAccount {
            expected: expected.clone(),
            got: signed_in.email,
        })
    }
}

/// `claude auth login`, with the address as one argument of its own.
fn login_args(email: Option<&str>, is_sso: bool) -> Vec<String> {
    let mut args: Vec<String> = ["auth", "login", "--claudeai"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    if is_sso {
        args.push("--sso".to_owned());
    }
    if let Some(email) = email {
        args.push(format!("--email={email}"));
    }
    args
}

/// Ends the session's sign-in requests however the run ends.
struct EndOfSession {
    logins: Arc<Logins>,
    session: SessionId,
}

impl Drop for EndOfSession {
    fn drop(&mut self) {
        self.logins.session_ended(self.session);
    }
}

enum Follow {
    Exited {
        is_fine: bool,
        reason: Option<String>,
    },
    Expired,
}

fn login_failed(reason: Option<String>) -> ApiError {
    let error = ApiError::new(
        ErrorCode::LoginCallbackFailed,
        "Claude Code did not finish signing in",
    );
    match reason {
        Some(reason) => error.with_param("detail", reason),
        None => error,
    }
}

fn word(state: &EngineAuthorizationState) -> &'static str {
    match state {
        EngineAuthorizationState::Starting { .. }
        | EngineAuthorizationState::Waiting { .. }
        | EngineAuthorizationState::Checking => "under_way",
        EngineAuthorizationState::Done { .. } => "done",
        EngineAuthorizationState::WrongAccount { .. } => "wrong_account",
        EngineAuthorizationState::Failed { .. } => "failed",
        EngineAuthorizationState::Cancelled => "cancelled",
        EngineAuthorizationState::Expired => "expired",
    }
}

/// What Claude Code prints, read for its prompt and its reason alone, and kept only here.
#[derive(Default)]
struct Screen {
    text: String,
    code: Option<SecretString>,
}

impl Screen {
    /// A code goes in: what is printed from here on answers it.
    fn sent(&mut self, code: &SecretString) {
        self.text.clear();
        self.code = Some(code.clone());
    }

    /// Whether Claude Code wants another code than the one it got.
    fn read(&mut self, bytes: &[u8]) -> bool {
        self.text
            .push_str(&strip_controls(&String::from_utf8_lossy(bytes)));
        if self.text.len() > MAX_OUTPUT {
            let keep = self.text.len() - MAX_OUTPUT / 2;
            let from = (keep..=self.text.len())
                .find(|at| self.text.is_char_boundary(*at))
                .unwrap_or(0);
            self.text.drain(..from);
        }
        if self.code.is_some() && self.text.contains(PROMPT_AGAIN) {
            self.text.clear();
            self.code = None;
            return true;
        }
        false
    }

    /// Claude Code's own words for why it failed, never the line the code is on.
    fn reason(&self) -> Option<String> {
        let line = self
            .text
            .lines()
            .map(str::trim)
            .rfind(|line| line.starts_with(FAILED))?;
        let has_code = self
            .code
            .as_ref()
            .is_some_and(|code| line.contains(code.expose_secret()));
        (!has_code).then(|| line.chars().take(MAX_REASON_CHARS).collect())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.text.zeroize();
    }
}

/// Text without the terminal's control sequences.
fn strip_controls(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => match characters.next() {
                Some('[') => {
                    for next in characters.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(next) = characters.next() {
                        if next == '\u{7}' {
                            break;
                        }
                        if next == '\u{1b}' {
                            characters.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => plain.push('\n'),
            other if other.is_control() => {}
            other => plain.push(other),
        }
    }
    plain
}

#[cfg(test)]
#[path = "authorize_tests.rs"]
mod tests;
