//! Signing an account's Codex in: on ChatGPT's page in the account's own Google Chrome, which
//! goes back to Codex by itself, or with a code typed on OpenAI's page. The official program does
//! it; this asks it to, shows the page, and shows how it goes (`CodexStatus.signing_in`).
//!
//! The address of a page and a code let somebody in: neither is ever logged.

use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_model::plain_text::plain_line;
use cm_proto::{
    ApiError, CodexSignIn, CodexSignInStep, CodexSignInWay, CodexSigningIn, DesktopApp, ErrorCode,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use url::Url;

use super::CodexAccounts;
use super::known::Known;
use super::line::{Line, MAX_WORDS, said};
use super::link::{Link, Unanswered, no_relay};
use super::look::{self, Cause};
use crate::guest_browser::{GuestBrowser, WaitingPage, validate_url};

/// How long somebody takes on the page, at most.
const LIMIT: Duration = Duration::from_secs(10 * 60);
const MAX_CODE: usize = 64;

/// A sign-in under way, or one that failed and still shows. Dropping it gives it up.
pub(super) struct Attempt {
    started_at: Timestamp,
    /// Where the person signs in, while they are awaited there.
    page: Option<Page>,
    _given_up: DropGuard,
}

/// Where the person signs in. Once this is dropped, the account's Google Chrome does not get it
/// any more; one that has it keeps it.
struct Page {
    url: Url,
    waiting: Option<WaitingPage>,
}

impl Page {
    fn new(url: Url) -> Self {
        Self { url, waiting: None }
    }

    /// Shows it in the account's Google Chrome, and once only however often it was asked for
    /// before that opens.
    fn show(&mut self, browser: &GuestBrowser, instance: InstanceId) {
        self.take_back();
        self.waiting = browser.show(instance, Some(&self.url));
    }

    fn take_back(&mut self) {
        if let Some(waiting) = self.waiting.take() {
            waiting.take_back();
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.take_back();
    }
}

/// Where the official program wants somebody to sign in.
struct Started {
    id: String,
    page: Url,
    code: Option<String>,
}

/// The official program waits for the sign-in `id` too.
struct Awaited {
    link: Arc<Link>,
    id: String,
}

/// How a sign-in ends without anybody signed in.
enum End {
    /// Shown until the person tries again or gives up.
    Failed(ApiError),
    /// Nothing to show: Linux stopped, or somebody signs in from elsewhere.
    Gone,
}

impl From<ApiError> for End {
    fn from(error: ApiError) -> Self {
        match error.code {
            ErrorCode::InstanceNotRunning => Self::Gone,
            _ => Self::Failed(error),
        }
    }
}

impl Line {
    /// Begins to sign in, in place of whatever sign-in there is. How it goes shows by itself.
    pub(super) async fn sign_in(self: &Arc<Self>, way: CodexSignInWay) -> Result<(), ApiError> {
        if self.shutdown.is_cancelled() {
            return Err(ApiError::disconnected());
        }
        let given_up = self.shutdown.child_token();
        let started_at = {
            let mut attempt = self.attempt();
            let now = Timestamp::now();
            // Clients tell one from the next by it.
            let started_at = attempt.as_ref().map_or(now, |before| {
                now.max(before.started_at + SignedDuration::from_millis(1))
            });
            *attempt = Some(Attempt {
                started_at,
                page: None,
                _given_up: given_up.clone().drop_guard(),
            });
            started_at
        };
        let step = CodexSignInStep::Starting {
            is_preparing_browser: false,
        };
        self.learn(|known| {
            known.signing_in = Some(CodexSigningIn {
                way,
                step,
                started_at,
            });
        })
        .await;
        tokio::spawn(run(Arc::clone(self), way, started_at, given_up));
        Ok(())
    }

    /// Shows the page where the sign-in under way waits for the person once more.
    pub(super) fn show_sign_in_page(&self) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        let mut attempt = self.attempt();
        let page = attempt.as_mut().and_then(|attempt| attempt.page.as_mut());
        let page = page.ok_or_else(|| ApiError::not_found("sign-in", self.id))?;
        page.show(&daemon.guest_browser, self.id);
        Ok(())
    }

    /// Nothing shows of it any more at once; the official program hears a moment later.
    pub(super) async fn give_up_sign_in(&self) {
        self.drop_sign_in();
        self.learn(|known| known.signing_in = None).await;
    }

    pub(super) fn drop_sign_in(&self) {
        let attempt = self.attempt().take();
        drop(attempt);
    }

    /// Signs Codex out as `codex logout` does. Claude's sign-ins are not its business.
    pub(super) async fn sign_out(&self) -> Result<(), ApiError> {
        self.give_up_sign_in().await;
        let _alone = self.alone().await;
        self.call("account/logout", Value::Null).await?;
        self.learn(|known| known.take_sign_in(CodexSignIn::SignedOut))
            .await;
        Ok(())
    }

    fn attempt(&self) -> MutexGuard<'_, Option<Attempt>> {
        self.attempt.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The attempt that began at `started_at` waits for the person at `url`, which opens by itself
    /// for the `way` by the browser. One that was given up by now opens nothing.
    fn await_at(
        &self,
        started_at: Timestamp,
        url: Url,
        way: CodexSignInWay,
    ) -> Result<(), ApiError> {
        let daemon = self.daemon()?;
        self.with_attempt(started_at, |attempt| {
            let page = attempt.page.insert(Page::new(url));
            if way == CodexSignInWay::Browser {
                page.show(&daemon.guest_browser, self.id);
            }
        });
        Ok(())
    }

    /// The attempt that began at `started_at` waits for nobody any more.
    fn await_nobody(&self, started_at: Timestamp) {
        self.with_attempt(started_at, |attempt| attempt.page = None);
    }

    /// Changes the attempt that began at `started_at`, unless it was given up or another took its
    /// place.
    fn with_attempt(&self, started_at: Timestamp, change: impl FnOnce(&mut Attempt)) {
        let mut attempt = self.attempt();
        if let Some(attempt) = attempt.as_mut()
            && attempt.started_at == started_at
        {
            change(attempt);
        }
    }

    async fn show_step(&self, started_at: Timestamp, step: CodexSignInStep) {
        self.learn(|known| {
            if let Some(signing_in) = shown(known, started_at) {
                signing_in.step = step;
            }
        })
        .await;
    }

    async fn stop_showing(&self, started_at: Timestamp) {
        self.learn(|known| {
            if shown(known, started_at).is_some() {
                known.signing_in = None;
            }
        })
        .await;
    }
}

/// What shows of the attempt that began at `started_at`.
fn shown(known: &mut Known, started_at: Timestamp) -> Option<&mut CodexSigningIn> {
    let signing_in = known.signing_in.as_mut();
    signing_in.filter(|signing_in| signing_in.started_at == started_at)
}

async fn run(
    line: Arc<Line>,
    way: CodexSignInWay,
    started_at: Timestamp,
    given_up: CancellationToken,
) {
    // The one before is given up first.
    let _turn = line.signing_in.lock().await;
    let mut awaited = None;
    let end = tokio::select! {
        biased;
        () = given_up.cancelled() => None,
        end = steps(&line, way, started_at, &mut awaited) => Some(end),
    };
    line.await_nobody(started_at);
    match end {
        None | Some(Ok(())) => {}
        Some(Err(End::Gone)) => line.stop_showing(started_at).await,
        Some(Err(End::Failed(error))) => {
            let step = CodexSignInStep::Failed { error };
            line.show_step(started_at, step).await;
        }
    }
    if let Some(Awaited { link, id }) = awaited {
        // One it knows to be over is not found, which is as good.
        let _ = link
            .ask("account/login/cancel", json!({ "loginId": id }))
            .await;
    }
}

/// Until somebody signed in, and shows. `awaited` is what the official program is still to give
/// up when this ends otherwise.
async fn steps(
    line: &Arc<Line>,
    way: CodexSignInWay,
    started_at: Timestamp,
    awaited: &mut Option<Awaited>,
) -> Result<(), End> {
    let accounts = line.accounts()?;
    accounts.ready(line.id).await?;
    drop(accounts);
    // Linux must not stop for being idle while somebody is at the page.
    let _linux = line.handle.hold().await?;
    let _open = line.hold();
    tokio::select! {
        biased;
        // The relay ends with Linux, which is no failure of the sign-in.
        () = line.stopped() => Err(End::Gone),
        end = in_linux(line, way, started_at, awaited) => end,
    }
}

async fn in_linux(
    line: &Line,
    way: CodexSignInWay,
    started_at: Timestamp,
    awaited: &mut Option<Awaited>,
) -> Result<(), End> {
    if way == CodexSignInWay::Browser && !line.account.has_browser().await {
        let is_preparing_browser = true;
        let step = CodexSignInStep::Starting {
            is_preparing_browser,
        };
        line.show_step(started_at, step).await;
        line.account
            .prepare_desktop(DesktopApp::Chrome, &mut |_| {})
            .await?;
    }
    let link = line.link().await?;
    let mut heard = line.hear();
    let Started { id, page, code } = start(line, &link, way).await?;
    *awaited = Some(Awaited {
        link: Arc::clone(&link),
        id: id.clone(),
    });
    line.await_at(started_at, page.clone(), way)?;
    // The page that comes back to Codex by itself is the account's browser's alone.
    let page = code.is_some().then(|| page.to_string());
    let step = CodexSignInStep::Waiting {
        user_code: code,
        page,
    };
    line.show_step(started_at, step).await;
    let account = line.account.command();
    tokio::select! {
        ended = signed_in(&mut heard, &id, &account) => ended?,
        () = link.over() => return Err(no_relay("the relay ended").into()),
    }
    *awaited = None;
    line.await_nobody(started_at);
    show_signed_in(line, &link, started_at).await;
    // Their models and their quota follow.
    let is_fresh = true;
    let cause = Cause {
        is_fresh,
        ..Cause::default()
    };
    line.change_needs(|needs| needs.want_look(Instant::now(), cause));
    Ok(())
}

/// Who signed in shows together with that nothing goes on any more, or it would look as if the
/// sign-in had come to nothing.
async fn show_signed_in(line: &Line, link: &Link, started_at: Timestamp) {
    let _alone = line.alone().await;
    let now = look::who(link, false).await;
    // It is certain that somebody is; who it is shows once Codex can tell.
    let now = now.filter(|now| matches!(now, CodexSignIn::SignedIn { .. }));
    let now = now.unwrap_or(CodexSignIn::SignedIn {
        email: None,
        plan: None,
        is_key: false,
    });
    line.learn(|known| {
        known.take_sign_in(now);
        if shown(known, started_at).is_some() {
            known.signing_in = None;
        }
    })
    .await;
}

async fn start(line: &Line, link: &Link, way: CodexSignInWay) -> Result<Started, End> {
    let account = line.account.command();
    let kind = match way {
        CodexSignInWay::Browser => "chatgpt",
        CodexSignInWay::DeviceCode => "chatgptDeviceCode",
    };
    match link
        .ask("account/login/start", json!({ "type": kind }))
        .await
    {
        Ok(answer) => {
            read(&answer, way).ok_or_else(|| failed(&account, "Codex did not say where to sign in"))
        }
        Err(Unanswered::Refused(error)) => Err(failed(&account, said(&error))),
        Err(Unanswered::Gone) => Err(no_relay("no answer").into()),
    }
}

fn read(answer: &Value, way: CodexSignInWay) -> Option<Started> {
    let text = |key: &str| answer[key].as_str();
    let (page, code) = match way {
        CodexSignInWay::Browser => (text("authUrl")?, None),
        CodexSignInWay::DeviceCode => {
            let code = plain_line(text("userCode")?, MAX_CODE);
            (text("verificationUrl")?, Some(code))
        }
    };
    Some(Started {
        id: text("loginId")?.to_owned(),
        page: validate_url(page).ok()?,
        code,
    })
}

/// Until somebody signed in as the sign-in `id` asks, for as long as that may take. `account` is
/// the account's command.
async fn signed_in(
    heard: &mut broadcast::Receiver<Arc<Value>>,
    id: &str,
    account: &str,
) -> Result<(), End> {
    match tokio::time::timeout(LIMIT, completed(heard, id)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(words)) => Err(failed(account, &words)),
        Err(_) => Err(End::Failed(timed_out())),
    }
}

/// Until the official program says that the sign-in `id` is over: its words where it failed.
async fn completed(heard: &mut broadcast::Receiver<Arc<Value>>, id: &str) -> Result<(), String> {
    loop {
        let news = match heard.recv().await {
            Ok(news) => news,
            Err(RecvError::Lagged(_)) => continue,
            // The line itself tells, and is there.
            Err(RecvError::Closed) => return std::future::pending().await,
        };
        let params = &news["params"];
        if news["method"] != "account/login/completed" || params["loginId"] != id {
            continue;
        }
        if params["success"] == true {
            return Ok(());
        }
        let words = params["error"].as_str().unwrap_or("it failed");
        return Err(words.to_owned());
    }
}

/// Why it failed, by the official program's words, which the person sees with it.
fn failed(account: &str, words: &str) -> End {
    let words = plain_line(words, MAX_WORDS);
    if words.ends_with("Login cancelled") || words.ends_with("Login was not completed") {
        return End::Gone;
    }
    if words.ends_with("Login timed out") || words.contains("device auth timed out") {
        return End::Failed(timed_out());
    }
    let code = if words.contains("device code login is not enabled") {
        ErrorCode::CodexDeviceCodeOff
    } else {
        ErrorCode::LoginCallbackFailed
    };
    let error = ApiError::new(code, without_queries(&words));
    End::Failed(error.with_param("account", account))
}

fn timed_out() -> ApiError {
    ApiError::new(
        ErrorCode::CodexSignInTimedOut,
        "nobody signed in to Codex in time",
    )
}

/// The words with every address cut where its parameters begin: they can let somebody in.
fn without_queries(words: &str) -> String {
    let cut = words.split(' ').map(|word| {
        let is_address = word.contains("://");
        let end = word.find(['?', '#']).filter(|_| is_address);
        end.map_or(word, |end| &word[..end])
    });
    cut.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_official_program_answers_says_where_to_sign_in() {
        let page = "https://auth.example.com/oauth/authorize?state=one";
        let answer = json!({ "type": "chatgpt", "loginId": "a1", "authUrl": page });
        let started = read(&answer, CodexSignInWay::Browser).unwrap();
        assert_eq!((started.id.as_str(), started.page.as_str()), ("a1", page));
        assert_eq!(started.code, None);

        let page = "https://auth.example.com/codex/device";
        let answer = json!({
            "type": "chatgptDeviceCode", "loginId": "a2", "verificationUrl": page,
            "userCode": "ABCD-EFGH",
        });
        let started = read(&answer, CodexSignInWay::DeviceCode).unwrap();
        assert_eq!(started.code.as_deref(), Some("ABCD-EFGH"));
        assert_eq!(started.page.as_str(), page);

        for answer in [
            json!({}),
            json!({ "loginId": "a1", "authUrl": "file:///etc/passwd" }),
            json!({ "authUrl": page }),
        ] {
            assert!(read(&answer, CodexSignInWay::Browser).is_none());
        }
    }

    #[tokio::test]
    async fn only_its_own_end_ends_it() {
        let ended = |id: &str, success: bool, error: Value| {
            let params = json!({ "loginId": id, "success": success, "error": error });
            Arc::new(json!({ "method": "account/login/completed", "params": params }))
        };
        for (news, expected) in [
            (ended("a1", true, Value::Null), Ok(())),
            (ended("a1", false, json!("no")), Err("no".to_owned())),
        ] {
            let (tell, mut heard) = broadcast::channel(8);
            tell.send(ended("a0", false, json!("another"))).unwrap();
            tell.send(Arc::new(json!({ "method": "account/updated" })))
                .unwrap();
            tell.send(news).unwrap();
            assert_eq!(completed(&mut heard, "a1").await, expected);
        }
    }

    fn code(end: End) -> Option<ErrorCode> {
        match end {
            End::Failed(error) => Some(error.code),
            End::Gone => None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_is_waited_for_longer_than_ten_minutes() {
        let (_tell, mut heard) = broadcast::channel(8);
        let began = Instant::now();
        let end = signed_in(&mut heard, "a1", "claude2").await.unwrap_err();
        assert_eq!(code(end), Some(ErrorCode::CodexSignInTimedOut));
        assert_eq!(began.elapsed(), Duration::from_secs(600));
    }

    #[test]
    fn each_failure_has_its_code_and_a_sign_in_given_up_shows_none() {
        let is_off = "device code login is not enabled for this Codex server. Use the browser \
                      login or verify the server URL.";
        let is_taken = "failed to start login server: Port 127.0.0.1:1457 is already in use";
        for (words, expected) in [
            ("Login server error: Login cancelled", None),
            ("Login server error: Login was not completed", None),
            (
                "Login server error: Login timed out",
                Some(ErrorCode::CodexSignInTimedOut),
            ),
            (
                "Login server error: device auth timed out after 15 minutes",
                Some(ErrorCode::CodexSignInTimedOut),
            ),
            (is_off, Some(ErrorCode::CodexDeviceCodeOff)),
            (is_taken, Some(ErrorCode::LoginCallbackFailed)),
            (
                "Login server error: Sign-in failed: no",
                Some(ErrorCode::LoginCallbackFailed),
            ),
        ] {
            assert_eq!(code(failed("claude2", words)), expected, "{words}");
        }
        let End::Failed(error) = failed("claude2", is_taken) else {
            panic!("that is a failure");
        };
        assert_eq!(error.param("account"), Some("claude2"));
        assert_eq!(error.message, is_taken);
    }

    #[test]
    fn an_address_in_the_words_loses_what_lets_somebody_in() {
        let words = "Sign-in failed: see https://auth.example.com/a?code=SECRET&b=1 (why?)";
        let left = "Sign-in failed: see https://auth.example.com/a (why?)";
        assert_eq!(without_queries(words), left);
        assert_eq!(without_queries("nothing to cut?"), "nothing to cut?");
    }
}
