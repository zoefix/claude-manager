//! The Codex of a simulated account. As a real one's, it is installed in the background, step by
//! step, once the account is to have it, and there for good from then on; its service listens a
//! step after somebody asks, and answers as OpenAI's own does (`official`). Nothing really runs,
//! and what goes wrong is what a test says.

mod conversation;
mod official;
mod threads;

use std::sync::{Arc, Mutex};

use cm_instance::{CodexError, CodexInstall, InstanceError};
use cm_model::InstanceId;
use cm_proto::ApiError;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

pub(super) use self::conversation::is_relay;
pub use self::official::{CodexPerson, CodexTroubles};
use self::official::{Official, Relay};
use super::{FakeAccount, FakeRuntime, lock};
use crate::codex::official::Turns;
use crate::mcp::GuestPipe;
use crate::runtime::real::mapping;

const VERSION: &str = "0.180.0";
/// Lines queued each way of a relay.
const LINES: usize = 16;

/// What an account's Linux holds of it, running or not.
#[derive(Default)]
pub(super) struct Held {
    /// The account had it when it last started, or got it since.
    is_there: bool,
    is_installed: bool,
    /// What keeps it from being used, where a test says.
    trouble: Option<CodexError>,
    /// Where the conversations were about to open that it was to be ready for.
    opens_in: Vec<String>,
    official: Official,
}

/// How it fares in the Linux that runs now.
pub(super) struct Now {
    install: watch::Sender<CodexInstall>,
    /// The account is to have it, by what this runtime was told: a change of the account's
    /// configuration alone says nothing here.
    is_wanted: watch::Sender<bool>,
    /// Goes up when somebody wants an installation that failed tried again.
    asked: watch::Sender<u64>,
    /// Cancelled while Linux is stopped.
    stopped: Mutex<CancellationToken>,
}

impl Now {
    /// Of an account that is to have it, or not.
    pub(super) fn new(is_wanted: bool) -> Self {
        let stopped = CancellationToken::new();
        stopped.cancel();
        Self {
            install: watch::Sender::new(CodexInstall::Waiting),
            is_wanted: watch::Sender::new(is_wanted),
            asked: watch::Sender::new(0),
            stopped: Mutex::new(stopped),
        }
    }
}

impl FakeAccount {
    /// Linux comes up with Codex, or without it; it ends with `stopped`.
    pub(super) fn take_codex(&self, stopped: &CancellationToken) {
        self.with_codex(|held| {
            held.is_there = *self.codex.is_wanted.borrow();
            held.official.end();
        });
        *lock(&self.codex.stopped) = stopped.clone();
        let installation = Installation {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            install: self.codex.install.clone(),
            wanted: self.codex.is_wanted.subscribe(),
            asked: self.codex.asked.subscribe(),
        };
        let (install, stopped) = (self.codex.install.clone(), stopped.clone());
        tokio::spawn(async move {
            stopped.run_until_cancelled(installation.run()).await;
            install.send_replace(CodexInstall::Waiting);
        });
    }

    /// Whether the account had Codex when it last started, or got it since; not before its first
    /// start.
    pub(crate) fn has_codex(&self) -> bool {
        self.with_codex(|held| held.is_there)
    }

    pub(crate) fn codex_install(&self) -> watch::Receiver<CodexInstall> {
        self.codex.install.subscribe()
    }

    pub(crate) fn want_codex(&self) {
        self.codex.asked.send_modify(|asked| *asked += 1);
        self.codex.is_wanted.send_replace(true);
        if !self.is_codex_stopped() {
            self.with_codex(|held| held.is_there = true);
        }
    }

    /// Refused in the very words of a real account.
    pub(crate) async fn codex_ready(&self) -> Result<(), ApiError> {
        self.while_up(self.codex_listens()).await
    }

    pub(crate) async fn codex_ready_in(&self, folder: &str) -> Result<(), ApiError> {
        self.with_codex(|held| held.opens_in.push(folder.to_owned()));
        self.codex_ready().await
    }

    #[cfg(test)]
    pub(crate) fn codex_opens_in(&self) -> Vec<String> {
        self.with_codex(|held| held.opens_in.clone())
    }

    async fn codex_listens(&self) -> Result<(), InstanceError> {
        let mut wanted = self.codex.is_wanted.subscribe();
        let mut install = self.codex.install.subscribe();
        let mut has_asked = false;
        loop {
            if !*wanted.borrow_and_update() {
                return Err(CodexError::NotInstalled("the account has no Codex".into()).into());
            }
            let now = install.borrow_and_update().clone();
            match now {
                CodexInstall::Ready { .. } => break,
                CodexInstall::Failed { detail } if has_asked => {
                    return Err(CodexError::NotInstalled(detail).into());
                }
                CodexInstall::Failed { .. } => {
                    has_asked = true;
                    self.codex.asked.send_modify(|asked| *asked += 1);
                }
                CodexInstall::Waiting | CodexInstall::Installing { .. } => {}
            }
            // The account itself keeps both senders.
            tokio::select! {
                _ = install.changed() => {}
                _ = wanted.changed() => {}
            }
        }
        tokio::time::sleep(self.runtime.step).await;
        self.with_codex(|held| match &held.trouble {
            Some(trouble @ (CodexError::Settings(_) | CodexError::Service(_))) => {
                Err(trouble.clone().into())
            }
            Some(CodexError::NotInstalled(_)) | None => {
                held.official.start();
                Ok(())
            }
        })
    }

    pub(crate) fn codex_relay(&self) -> Result<GuestPipe, ApiError> {
        let stopped = lock(&self.codex.stopped).clone();
        if stopped.is_cancelled() {
            return Err(self.refusal(InstanceError::NotRunning));
        }
        let (input, asked) = mpsc::channel(LINES);
        let (answers, output) = mpsc::channel(LINES);
        let relay = Relay {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            input: asked,
            output: answers,
        };
        tokio::spawn(async move { stopped.run_until_cancelled(relay.run()).await });
        Ok(GuestPipe { input, output })
    }

    pub(crate) fn rest_codex(&self) -> bool {
        self.is_codex_stopped() || self.with_codex(|held| held.official.rest())
    }

    pub(crate) async fn remove_codex(&self, deletes_records: bool) -> Result<(), ApiError> {
        self.while_up(async {
            self.codex.is_wanted.send_replace(false);
            tokio::time::sleep(self.runtime.step).await;
            self.with_codex(|held| {
                held.official.end();
                if held.official.troubles.cannot_be_removed {
                    return Err(InstanceError::CodexNotRemoved {
                        is_linked: false,
                        reason: "a test keeps it there".into(),
                    });
                }
                (held.is_there, held.is_installed) = (false, false);
                if deletes_records {
                    held.official.set_person(CodexPerson::Nobody);
                    held.official.threads.forget();
                }
                Ok(())
            })
        })
        .await
    }

    async fn while_up<T>(
        &self,
        work: impl Future<Output = Result<T, InstanceError>>,
    ) -> Result<T, ApiError> {
        let stopped = lock(&self.codex.stopped).clone();
        let result = tokio::select! {
            biased;
            () = stopped.cancelled() => Err(InstanceError::NotRunning),
            result = work => result,
        };
        result.map_err(|error| self.refusal(error))
    }

    fn refusal(&self, error: InstanceError) -> ApiError {
        mapping::instance_error(error, &self.command())
    }

    fn is_codex_stopped(&self) -> bool {
        lock(&self.codex.stopped).is_cancelled()
    }

    fn with_codex<T>(&self, use_it: impl FnOnce(&mut Held) -> T) -> T {
        use_it(lock(&self.runtime.codex).entry(self.id).or_default())
    }
}

/// What a test brings about, or wants to know.
impl FakeAccount {
    /// Codex cannot be used in this account for `trouble` from now on, or can again: one that is
    /// installed already stays so.
    pub(crate) fn break_codex(&self, trouble: Option<CodexError>) {
        self.with_codex(|held| held.trouble = trouble);
    }

    /// Its disk is that of `before`, the same account of a daemon that has ended: the program is
    /// there, the conversations it has, and who is signed in.
    pub(crate) fn take_codex_disk(&self, before: &Self) {
        before.with_codex(|left| {
            self.with_codex(|held| {
                (held.is_there, held.is_installed) = (left.is_there, left.is_installed);
                held.official.take_disk(&mut left.official);
            });
        });
    }

    /// From now on this does not work, and all else does.
    pub(crate) fn trouble_codex(&self, troubles: CodexTroubles) {
        self.with_codex(|held| held.official.troubles = troubles);
    }

    /// Somebody else is signed in from now on, which nothing tells.
    pub(crate) fn set_codex_person(&self, person: CodexPerson) {
        self.with_codex(|held| held.official.set_person(person));
    }

    /// Its Codex has the conversation `row` names from now on, or it reads so, which nothing
    /// tells.
    pub(crate) fn put_codex_thread(&self, row: Value) {
        self.with_codex(|held| held.official.threads.put(row));
    }

    pub(crate) fn codex_thread(&self, id: &str) -> Option<Value> {
        self.with_codex(|held| held.official.threads.get(id))
    }

    /// These are all the turns that this one of its Codex has had, oldest first.
    pub(crate) fn put_codex_turns(&self, id: &str, turns: Vec<Value>) {
        self.with_codex(|held| held.official.threads.put_turns(id, Turns(turns)));
    }

    /// A message of this one of its Codex has this picture there.
    pub(crate) fn put_codex_picture(&self, id: &str, reference: &str, index: u32, bytes: &[u8]) {
        self.with_codex(|held| {
            let threads = &mut held.official.threads;
            threads.put_picture(id, reference, index, bytes);
        });
    }

    /// Its Codex has this one no more, which nothing tells.
    pub(crate) fn lose_codex_thread(&self, id: &str) {
        self.with_codex(|held| held.official.threads.lose(id));
    }

    pub(crate) fn set_codex_used(&self, percent: u8) {
        self.with_codex(|held| held.official.set_used(percent));
    }

    /// The five hours are used up until `resets_at`, in seconds: the turn that runs in `thread`
    /// ends there.
    pub(crate) fn use_up_codex(&self, thread: &str, resets_at: i64) {
        self.with_codex(|held| held.official.use_up(thread, resets_at));
    }

    /// The conversation and the turn, of those that run, that was given a message with `words`.
    pub(crate) fn codex_turn_given(&self, words: &str) -> Option<(String, String)> {
        self.with_codex(|held| held.official.turn_given(words))
    }

    /// Everything the conversation `thread` was given, oldest first.
    pub(crate) fn codex_given(&self, thread: &str) -> Vec<String> {
        self.with_codex(|held| held.official.given(thread))
    }

    /// How `thread` was opened last: `{how, params}`; `null` for one that is not loaded.
    pub(crate) fn codex_opened(&self, thread: &str) -> Value {
        self.with_codex(|held| held.official.opened(thread))
    }

    pub(crate) fn is_codex_turn_running(&self, turn: &str) -> bool {
        self.with_codex(|held| held.official.is_running(turn))
    }

    /// Item `kind` comes in the turn that runs in `thread`, as `began` and then as `ended`.
    pub(crate) fn show_in_codex(&self, thread: &str, kind: &str, began: Value, ended: Value) {
        self.with_codex(|held| held.official.show(thread, kind, began, ended));
    }

    /// The turn that runs in `thread` asks something; the number its answer comes under.
    pub(crate) fn ask_in_codex(
        &self,
        thread: &str,
        method: &str,
        params: Value,
        flag: &str,
    ) -> Option<usize> {
        self.with_codex(|held| held.official.ask(thread, method, params, flag))
    }

    pub(crate) fn codex_answer_to(&self, number: usize) -> Option<Value> {
        self.with_codex(|held| held.official.answer_to(number))
    }

    /// The turn that runs in `thread` is over: it went through, or ended in `error`.
    pub(crate) fn finish_codex_turn(&self, thread: &str, error: Option<Value>) {
        self.with_codex(|held| held.official.finish(thread, error));
    }

    /// The person signs in, with this email, on the page that waits for them; or the page fails
    /// with these words. `false` when none waits.
    pub(crate) fn finish_codex_login(&self, end: Result<String, String>) -> bool {
        self.with_codex(|held| held.official.finish_login(end))
    }

    /// The service tells everybody connected to it.
    pub(crate) fn tell_codex(&self, method: &str, params: Value) {
        self.with_codex(|held| held.official.tell(method, params));
    }

    /// The service ends by itself.
    pub(crate) fn crash_codex(&self) {
        self.with_codex(|held| held.official.end());
    }

    pub(crate) fn is_codex_up(&self) -> bool {
        !self.is_codex_stopped() && self.with_codex(|held| held.official.is_up())
    }

    /// The requests it got, and forgets them.
    pub(crate) fn take_codex_asked(&self) -> Vec<(String, Value)> {
        self.with_codex(|held| held.official.take_asked())
    }
}

struct Installation {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    install: watch::Sender<CodexInstall>,
    wanted: watch::Receiver<bool>,
    asked: watch::Receiver<u64>,
}

impl Installation {
    /// Never ends: Linux stops, and this with it.
    async fn run(mut self) {
        let mut wanted = self.wanted.clone();
        loop {
            became(&mut self.wanted, true).await;
            tokio::select! {
                () = self.have_it() => {}
                () = became(&mut wanted, false) => {}
            }
            self.install.send_replace(CodexInstall::Waiting);
        }
    }

    async fn have_it(&mut self) {
        let step = self.runtime.step;
        tokio::time::sleep(step).await;
        while !self.is_done() {
            for percent in [None, Some(0), Some(50), Some(100)] {
                self.install
                    .send_replace(CodexInstall::Installing { percent });
                tokio::time::sleep(step).await;
            }
            if let Some(detail) = self.finish() {
                self.asked.borrow_and_update();
                self.install.send_replace(CodexInstall::Failed { detail });
                let _ = self.asked.changed().await;
            }
        }
        let version = VERSION.to_owned();
        self.install.send_replace(CodexInstall::Ready { version });
        std::future::pending().await
    }

    fn is_done(&self) -> bool {
        let codex = lock(&self.runtime.codex);
        codex.get(&self.id).is_some_and(|held| held.is_installed)
    }

    /// It is there now, or why it is not.
    fn finish(&self) -> Option<String> {
        let mut codex = lock(&self.runtime.codex);
        let held = codex.entry(self.id).or_default();
        if let Some(CodexError::NotInstalled(why)) = &held.trouble {
            return Some(why.clone());
        }
        held.is_installed = true;
        None
    }
}

async fn became(is_wanted: &mut watch::Receiver<bool>, expected: bool) {
    // An account that is gone wants nothing any more.
    if is_wanted.wait_for(|now| *now == expected).await.is_err() {
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_model::{Instance, ProxyId};
    use cm_proto::ErrorCode;
    use serde_json::json;

    use super::*;
    use crate::children::ChildRegistry;
    use crate::mcp::ToGuest;
    use crate::runtime::ProgressFn;
    use crate::runtime::fake::FakeMachine;

    fn instance(has_codex: bool) -> Instance {
        serde_json::from_value(json!({
            "id": InstanceId::generate(),
            "slot": 1,
            "name": "Work",
            "color": "blue",
            "proxyId": ProxyId::generate(),
            "environment": { "timezone": "Etc/UTC", "locale": "en_US.UTF-8" },
            "resources": cm_model::Resources::DEFAULT,
            "shareSessions": false,
            "hasCodex": has_codex,
            "sortOrder": 0,
            "createdAt": jiff::Timestamp::UNIX_EPOCH,
            "updatedAt": jiff::Timestamp::UNIX_EPOCH,
        }))
        .unwrap()
    }

    fn runtime() -> Arc<FakeRuntime> {
        Arc::new(FakeRuntime::new(
            Duration::from_millis(10),
            ChildRegistry::new(std::env::temp_dir().join("cm-fake-codex-unused")),
        ))
    }

    fn account(instance: &Instance) -> FakeAccount {
        runtime().account(instance, Box::new(|_| {}))
    }

    async fn start(account: &FakeAccount, instance: &Instance) -> FakeMachine {
        let progress: ProgressFn = Box::new(|_, _| {});
        account
            .boot(instance, &progress, &CancellationToken::new())
            .await
            .unwrap()
    }

    /// Every step of the installation until it is over.
    async fn steps(account: &FakeAccount) -> Vec<CodexInstall> {
        let mut install = account.codex_install();
        let mut steps = Vec::new();
        loop {
            let now = install.borrow_and_update().clone();
            let is_over = matches!(
                now,
                CodexInstall::Ready { .. } | CodexInstall::Failed { .. }
            );
            steps.push(now);
            if is_over {
                return steps;
            }
            install.changed().await.unwrap();
        }
    }

    fn ready() -> CodexInstall {
        CodexInstall::Ready {
            version: VERSION.into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_account_has_codex_as_it_was_when_it_last_started() {
        let runtime = runtime();
        let (with, without) = (instance(true), instance(false));
        let work = runtime.account(&with, Box::new(|_| {}));
        let other = runtime.account(&without, Box::new(|_| {}));
        assert!(!work.has_codex(), "it has not started yet");

        let machine = start(&work, &with).await;
        let _other = start(&other, &without).await;
        assert!(work.has_codex());
        assert!(!other.has_codex());

        work.stop(machine, &CancellationToken::new()).await;
        assert!(work.has_codex(), "its disk still holds it");
    }

    #[tokio::test(start_paused = true)]
    async fn it_comes_and_goes_as_this_runtime_is_told_while_linux_runs_or_not() {
        let (with, without) = (instance(true), instance(false));
        for is_up in [true, false] {
            let account = runtime().account(&without, Box::new(|_| {}));
            let mut machine = None;
            if is_up {
                // What the account's configuration says is not looked at.
                machine = Some(start(&account, &with).await);
                tokio::time::sleep(Duration::from_secs(1)).await;
                assert_eq!(*account.codex_install().borrow(), CodexInstall::Waiting);
            }
            account.want_codex();
            assert_eq!(account.has_codex(), is_up);
            let _machine = match machine {
                Some(machine) => machine,
                None => start(&account, &with).await,
            };
            account.codex_ready().await.unwrap();
            assert!(account.has_codex() && account.is_codex_up());

            account.remove_codex(false).await.unwrap();
            assert!(!account.has_codex() && !account.is_codex_up());
            let refused = account.codex_ready().await.unwrap_err();
            assert_eq!(refused.code, ErrorCode::CodexNotInstalled);
            assert_eq!(*account.codex_install().borrow(), CodexInstall::Waiting);
            // It is installed all over.
            account.want_codex();
            assert!(
                steps(&account)
                    .await
                    .contains(&CodexInstall::Installing { percent: None })
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn who_is_signed_in_stays_unless_the_records_go_too() {
        let instance = instance(true);
        let account = account(&instance);
        let refused = account.remove_codex(true).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
        let _machine = start(&account, &instance).await;
        account.set_codex_person(CodexPerson::Key);
        for (deletes, expected) in [(false, "apikey"), (true, "")] {
            account.remove_codex(deletes).await.unwrap();
            account.want_codex();
            account.codex_ready().await.unwrap();
            let mut relay = Relayed::open(&account).await;
            let status = relay.ask("getAuthStatus", json!({})).await.unwrap();
            assert_eq!(status["authMethod"].as_str().unwrap_or(""), expected);
        }
        account.trouble_codex(CodexTroubles {
            cannot_be_removed: true,
            ..CodexTroubles::default()
        });
        account.remove_codex(false).await.unwrap_err();
        assert!(account.has_codex(), "it is still there");
    }

    #[tokio::test(start_paused = true)]
    async fn the_service_rests_only_while_nobody_is_connected() {
        let instance = instance(true);
        let account = account(&instance);
        let _machine = start(&account, &instance).await;
        account.codex_ready().await.unwrap();
        let mut relay = Relayed::open(&account).await;
        assert!(!account.rest_codex());
        assert!(account.is_codex_up());
        account.crash_codex();
        assert_eq!(relay.read().await, json!({ "type": "closed" }));
        assert_eq!(relay.0.output.recv().await, None);

        let mut relay = Relayed(account.codex_relay().unwrap());
        assert_eq!(relay.read().await["reason"], "no_server");
        account.codex_ready().await.unwrap();
        drop(Relayed::open(&account).await);
        tokio::task::yield_now().await;
        assert!(account.rest_codex());
        assert!(!account.is_codex_up());
    }

    #[tokio::test(start_paused = true)]
    async fn a_sign_in_ends_as_a_test_says_and_everybody_hears() {
        let instance = instance(true);
        let account = account(&instance);
        let _machine = start(&account, &instance).await;
        account.codex_ready().await.unwrap();
        let (mut one, mut other) = (Relayed::open(&account).await, Relayed::open(&account).await);
        let begin = json!({ "type": "chatgpt" });
        let first = one.ask("account/login/start", begin.clone()).await.unwrap();
        let second = one.ask("account/login/start", begin).await.unwrap();
        for relay in [&mut one, &mut other] {
            let cancelled = relay.hear("account/login/completed").await;
            assert_eq!(cancelled["loginId"], first["loginId"]);
            assert_eq!(cancelled["error"], "Login server error: Login cancelled");
        }
        let cancel = |id: &Value| json!({ "loginId": id });
        let gone = other.ask("account/login/cancel", cancel(&first["loginId"]));
        assert_eq!(gone.await.unwrap()["status"], "notFound");
        assert!(account.finish_codex_login(Ok("zoe@example.com".into())));
        assert!(!account.finish_codex_login(Ok("zoe@example.com".into())));
        for relay in [&mut one, &mut other] {
            let done = relay.hear("account/login/completed").await;
            assert_eq!(
                (&done["loginId"], &done["success"]),
                (&second["loginId"], &json!(true))
            );
        }
        let read = other.ask("account/read", json!({})).await.unwrap();
        assert_eq!(read["account"]["email"], "zoe@example.com");
    }

    /// A relay as the daemon uses it.
    struct Relayed(GuestPipe);

    impl Relayed {
        async fn open(account: &FakeAccount) -> Self {
            let mut relay = Self(account.codex_relay().unwrap());
            assert_eq!(relay.read().await["type"], "ready");
            relay
        }

        async fn read(&mut self) -> Value {
            serde_json::from_slice(&self.0.output.recv().await.unwrap()).unwrap()
        }

        /// The answer, past whatever is told meanwhile.
        async fn ask(&mut self, method: &str, params: Value) -> Result<Value, Value> {
            let request = json!({ "id": 7, "method": method, "params": params });
            let line = ToGuest::Data(format!("{request}\n").into());
            self.0.input.send(line).await.unwrap();
            loop {
                let mut message = self.read().await;
                if message["id"] != 7 {
                    continue;
                }
                return match message.get_mut("error") {
                    Some(error) => Err(error.take()),
                    None => Ok(message["result"].take()),
                };
            }
        }

        async fn hear(&mut self, method: &str) -> Value {
            loop {
                let mut message = self.read().await;
                if message["method"] == method {
                    return message["params"].take();
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn it_is_installed_once_and_then_there_at_every_start() {
        let instance = instance(true);
        let account = account(&instance);
        let machine = start(&account, &instance).await;
        let installing = |percent| CodexInstall::Installing { percent };
        assert_eq!(
            steps(&account).await,
            [
                CodexInstall::Waiting,
                installing(None),
                installing(Some(0)),
                installing(Some(50)),
                installing(Some(100)),
                ready(),
            ]
        );
        account.codex_ready().await.unwrap();

        account.stop(machine, &CancellationToken::new()).await;
        assert_eq!(*account.codex_install().borrow(), CodexInstall::Waiting);
        let _machine = start(&account, &instance).await;
        assert_eq!(steps(&account).await, [CodexInstall::Waiting, ready()]);
    }

    #[tokio::test(start_paused = true)]
    async fn without_codex_or_with_linux_stopped_nobody_waits() {
        let instance = instance(false);
        let account = account(&instance);
        let refused = account.codex_ready().await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
        assert_eq!(refused.param("account"), Some("claude1"));
        let _machine = start(&account, &instance).await;
        let refused = account.codex_ready().await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::CodexNotInstalled);
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_linux_ends_the_wait() {
        let instance = instance(true);
        let account = account(&instance);
        let machine = start(&account, &instance).await;
        let stops = async {
            tokio::time::sleep(Duration::from_millis(15)).await;
            account.stop(machine, &CancellationToken::new()).await;
        };
        let (waited, ()) = tokio::join!(account.codex_ready(), stops);
        assert_eq!(waited.unwrap_err().code, ErrorCode::InstanceNotRunning);
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_test_breaks_is_told_and_can_be_mended() {
        let instance = instance(true);
        let account = account(&instance);
        account.break_codex(Some(CodexError::NotInstalled("no room".into())));
        let _machine = start(&account, &instance).await;
        let refused = account.codex_ready().await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::CodexNotInstalled);
        assert_eq!(refused.param("detail"), Some("no room"));

        account.break_codex(None);
        account.codex_ready().await.unwrap();
        for (trouble, code) in [
            (
                CodexError::Settings("line 3".into()),
                ErrorCode::CodexSettingsBroken,
            ),
            (
                CodexError::Service("no port".into()),
                ErrorCode::CodexServerFailed,
            ),
        ] {
            account.break_codex(Some(trouble));
            assert_eq!(account.codex_ready().await.unwrap_err().code, code);
        }
        account.break_codex(None);
        account.codex_ready().await.unwrap();
    }
}
