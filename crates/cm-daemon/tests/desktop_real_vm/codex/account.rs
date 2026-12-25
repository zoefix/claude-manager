//! The account as a window of the app sees it: what its status said and when, and the requests
//! its settings make. What a sign-in shows the person is said to be there, never printed.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_client::{Client, ConnectOptions, EventStream};
use cm_model::{InstanceId, Provider};
use cm_proto::{
    AddProvider, ChatHostTarget, ClaudeInstructions, CodexSetup, CodexSignInStep, CodexSignInWay,
    CodexStatus, ConversationDeleted, ConversationIndex, DeleteConversation, DesktopApp, ErrorCode,
    Event, InstanceState, InstanceStatus, InstanceTarget, RemoveProvider, RenameConversation,
    SetClaudeInstructions, SetupState, SignInToCodex, StartInstance, StopInstance, method,
};
use tokio::sync::watch;
use tokio_util::task::AbortOnDropHandle;

use super::guest::Guest;
use crate::report::Report;

const BOOT_LIMIT: Duration = Duration::from_secs(10 * 60);

/// What the status said at a time since the run began, and what had come through the proxy
/// since Linux started.
#[derive(Clone)]
pub struct Moment {
    pub at: Duration,
    pub received: u64,
    pub status: InstanceStatus,
}

pub struct Account {
    pub window: Arc<Client>,
    pub options: ConnectOptions,
    pub id: InstanceId,
    pub report: Arc<Report>,
    history: Arc<Mutex<Vec<Moment>>>,
    received: Arc<AtomicU64>,
    /// How often the window was asked to open the account's browser.
    browser_wanted: Arc<AtomicU64>,
    now: watch::Receiver<InstanceStatus>,
    _watcher: AbortOnDropHandle<()>,
}

impl Account {
    pub async fn watch(options: ConnectOptions, id: InstanceId, report: &Arc<Report>) -> Self {
        let window = Arc::new(Client::connect(&options).await.unwrap());
        let events = window.subscribe(Some(id.to_string())).await.unwrap();
        let view = window.call::<method::InstanceGet>(target(id)).await;
        let first = view.unwrap().status;
        let history = Arc::new(Mutex::new(vec![Moment {
            at: report.elapsed(),
            received: 0,
            status: first.clone(),
        }]));
        let (sender, now) = watch::channel(first);
        let received = Arc::new(AtomicU64::new(0));
        let browser_wanted = Arc::new(AtomicU64::new(0));
        let watcher = Watcher {
            id,
            report: Arc::clone(report),
            history: Arc::clone(&history),
            received: Arc::clone(&received),
            browser_wanted: Arc::clone(&browser_wanted),
            now: sender,
        };
        Self {
            window,
            options,
            id,
            report: Arc::clone(report),
            history,
            received,
            browser_wanted,
            now,
            _watcher: AbortOnDropHandle::new(tokio::spawn(watcher.follow(events))),
        }
    }

    pub fn status(&self) -> InstanceStatus {
        self.now.borrow().clone()
    }

    pub fn codex(&self) -> Option<CodexStatus> {
        self.status().codex
    }

    pub fn received(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    pub fn browser_wanted(&self) -> u64 {
        self.browser_wanted.load(Ordering::Relaxed)
    }

    /// What the status said since `since`, each time it changed.
    pub fn history(&self, since: Duration) -> Vec<Moment> {
        let history = self.history.lock().unwrap();
        let later = history.iter().filter(|moment| moment.at >= since);
        later.cloned().collect()
    }

    /// Its Linux, where commands run in `folder`.
    pub fn guest(&self, folder: PathBuf) -> Guest {
        Guest::new(self.options.clone(), self.id.to_string(), folder)
    }

    /// Waits until the status is as `is_so` says; how long that took.
    pub async fn until(
        &self,
        what: &str,
        limit: Duration,
        is_so: impl Fn(&InstanceStatus) -> bool,
    ) -> Result<Duration, String> {
        let began = Instant::now();
        let mut now = self.now.clone();
        let found = tokio::time::timeout(limit, now.wait_for(is_so))
            .await
            .map(|seen| seen.is_ok());
        match found {
            Ok(true) => Ok(began.elapsed()),
            Ok(false) => Err(format!("{what}: the daemon tells nothing any more")),
            Err(_) => Err(format!(
                "{what}: not within {} s; it is {}",
                limit.as_secs(),
                words(&self.status())
            )),
        }
    }

    pub async fn until_codex(
        &self,
        what: &str,
        limit: Duration,
        is_so: impl Fn(&CodexStatus) -> bool,
    ) -> Result<Duration, String> {
        let is_so = |status: &InstanceStatus| status.codex.as_ref().is_some_and(&is_so);
        self.until(what, limit, is_so).await
    }

    /// Until Linux runs.
    pub async fn start(&self) -> Result<Duration, String> {
        let began = Instant::now();
        let start = StartInstance {
            instance: self.id.to_string(),
            wait: true,
        };
        let started = self.window.call::<method::InstanceStart>(start).await;
        started.map_err(|error| format!("instance.start: {} {error}", error.code))?;
        let is_running = |status: &InstanceStatus| status.state == InstanceState::Running;
        self.until("Linux runs", BOOT_LIMIT, is_running).await?;
        Ok(began.elapsed())
    }

    pub async fn stop(&self) -> Result<Duration, String> {
        let began = Instant::now();
        let stop = StopInstance {
            instance: self.id.to_string(),
            force: false,
        };
        let stopped = self.window.call::<method::InstanceStop>(stop).await;
        stopped.map_err(|error| format!("instance.stop: {} {error}", error.code))?;
        let is_stopped = |status: &InstanceStatus| status.state == InstanceState::Stopped;
        self.until("Linux is stopped", crate::STOP_LIMIT, is_stopped)
            .await?;
        Ok(began.elapsed())
    }

    /// Also what 「try again」 does after an installation that failed.
    pub async fn add(&self, provider: Provider) -> Result<(), String> {
        let add = AddProvider {
            instance: self.id.to_string(),
            provider,
        };
        let added = self.window.call::<method::InstanceAddProvider>(add).await;
        added
            .map(|_| ())
            .map_err(|error| format!("instance.addProvider: {} {error}", error.code))
    }

    /// Until it is gone.
    pub async fn remove(
        &self,
        provider: Provider,
        deletes_records: bool,
    ) -> Result<Duration, String> {
        let began = Instant::now();
        let remove = RemoveProvider {
            instance: self.id.to_string(),
            provider,
            deletes_records,
        };
        let removed = self.window.call::<method::InstanceRemoveProvider>(remove);
        let view = removed.await.map_err(|error| {
            let reason = error.param("reason").unwrap_or("no reason");
            format!("instance.removeProvider: {} ({reason}) {error}", error.code)
        })?;
        let is_there = match provider {
            Provider::Claude => view.instance.has_claude || view.status.engines.is_some(),
            Provider::Codex => view.instance.has_codex || view.status.codex.is_some(),
        };
        match is_there {
            true => Err(format!(
                "the account is said to have {} still",
                provider.name()
            )),
            false => Ok(began.elapsed()),
        }
    }

    pub async fn sign_in(&self, way: CodexSignInWay) -> Result<(), String> {
        let ask = SignInToCodex {
            instance: self.id.to_string(),
            way,
        };
        let begun = self.window.call::<method::CodexSignInStart>(ask).await;
        begun
            .map(|_| ())
            .map_err(|error| format!("codex.signIn: {} {error}", error.code))
    }

    /// What its Codex is told in every conversation.
    pub async fn instructions(&self) -> Result<ClaudeInstructions, String> {
        let read = self
            .window
            .call::<method::CodexInstructionsGet>(target(self.id));
        read.await
            .map_err(|error| format!("codex.instructions: {} {error}", error.code))
    }

    /// Tells it `content` in place of what was read before as `revision`.
    pub async fn instruct(&self, content: &str, revision: Option<String>) -> Result<(), String> {
        let set = SetClaudeInstructions {
            instance: self.id.to_string(),
            content: content.to_owned(),
            revision,
        };
        let saved = self.window.call::<method::CodexInstructionsSet>(set).await;
        saved
            .map(|_| ())
            .map_err(|error| format!("codex.saveInstructions: {} {error}", error.code))
    }

    /// Its conversations, as the list beside the tabs has them.
    pub async fn index(&self) -> Result<ConversationIndex, String> {
        let index = self
            .window
            .call::<method::ConversationsIndex>(target(self.id));
        index
            .await
            .map_err(|error| format!("conversations.index: {} {error}", error.code))
    }

    pub async fn rename(&self, session: &str, title: &str) -> Result<(), String> {
        let rename = RenameConversation {
            instance: self.id.to_string(),
            session: session.to_owned(),
            title: Some(title.to_owned()),
        };
        let renamed = self
            .window
            .call::<method::ConversationsRename>(rename)
            .await;
        renamed
            .map(|_| ())
            .map_err(|error| format!("conversations.rename: {} {error}", error.code))
    }

    /// `stop`: the person agreed to end it where it is open.
    pub async fn delete(
        &self,
        session: &str,
        stop: bool,
    ) -> Result<ConversationDeleted, (ErrorCode, String)> {
        let delete = DeleteConversation {
            instance: self.id.to_string(),
            session: session.to_owned(),
            stop,
        };
        let deleted = self
            .window
            .call::<method::ConversationsDelete>(delete)
            .await;
        deleted.map_err(|error| (error.code, error.to_string()))
    }

    /// Closes a tab by its host.
    pub async fn end_host(&self, host: String) -> Result<(), String> {
        let target = ChatHostTarget { host };
        let ended = self.window.call::<method::ChatHostEnd>(target).await;
        ended.map_err(|error| format!("chatHost.end: {} {error}", error.code))
    }

    pub async fn cancel_sign_in(&self) -> Result<(), String> {
        let target = target(self.id);
        let cancelled = self.window.call::<method::CodexCancelSignIn>(target).await;
        cancelled
            .map(|_| ())
            .map_err(|error| format!("codex.cancelSignIn: {} {error}", error.code))
    }
}

pub fn target(id: InstanceId) -> InstanceTarget {
    InstanceTarget {
        instance: id.to_string(),
    }
}

struct Watcher {
    id: InstanceId,
    report: Arc<Report>,
    history: Arc<Mutex<Vec<Moment>>>,
    received: Arc<AtomicU64>,
    browser_wanted: Arc<AtomicU64>,
    now: watch::Sender<InstanceStatus>,
}

impl Watcher {
    async fn follow(self, mut events: EventStream) {
        let mut said = String::new();
        while let Some(event) = events.next_event().await {
            match event {
                Event::InstanceStatus(change) if change.instance == self.id => {
                    let status = change.status;
                    let now = words(&status);
                    if now != said {
                        self.report.line(format!("status: {now}"));
                        said = now;
                    }
                    self.history.lock().unwrap().push(Moment {
                        at: self.report.elapsed(),
                        received: self.received.load(Ordering::Relaxed),
                        status: status.clone(),
                    });
                    self.now.send_replace(status);
                }
                Event::InstanceTraffic(sample) if sample.instance == self.id => {
                    self.received.store(sample.received, Ordering::Relaxed);
                }
                Event::DesktopWanted(wanted)
                    if wanted.instance == self.id && wanted.app == DesktopApp::Chrome =>
                {
                    self.report.line("the window is asked to open the browser");
                    self.browser_wanted.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        self.report.line("the daemon tells no more news");
    }
}

/// What a person would see change, without how far a download is.
fn words(status: &InstanceStatus) -> String {
    let mut words = vec![match &status.state {
        InstanceState::Failed { error } => format!("failed ({} {error})", error.code),
        state => format!("{state:?}"),
    }];
    match &status.setup {
        None => {}
        Some(SetupState::Running { step, .. }) => words.push(format!("setup {step:?}")),
        Some(SetupState::Failed { error }) => {
            words.push(format!("setup failed ({} {error})", error.code));
        }
        Some(setup) => words.push(format!("setup {setup:?}")),
    }
    if let Some(version) = status.claude_code.as_ref().and_then(|c| c.version.as_ref()) {
        words.push(format!("Claude Code {version}"));
    }
    if let Some(health) = &status.proxy_health {
        words.push(format!("proxy {health:?}"));
    }
    if let Some(codex) = &status.codex {
        words.push(codex_words(codex));
    }
    words.join(", ")
}

/// The same of its Codex. The code and the page of a sign-in are nobody's to read here.
pub fn codex_words(codex: &CodexStatus) -> String {
    let setup = match &codex.setup {
        CodexSetup::Installing { .. } => "installing".to_owned(),
        CodexSetup::Failed { error } => format!("failed ({} {error})", error.code),
        setup => format!("{setup:?}"),
    };
    let version = codex.version.as_deref().unwrap_or("no version");
    let mut words = format!("Codex {setup} {version} {:?}", codex.sign_in);
    if let Some(signing_in) = &codex.signing_in {
        let step = match &signing_in.step {
            CodexSignInStep::Waiting { user_code, page } => format!(
                "waits for the person (code: {}, page: {})",
                user_code.is_some(),
                page.is_some()
            ),
            CodexSignInStep::Failed { error } => format!("failed ({})", error.code),
            step => format!("{step:?}"),
        };
        words.push_str(&format!("; sign-in {:?} {step}", signing_in.way));
    }
    words
}
