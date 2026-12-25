//! Keeps an account's line to its Codex server open while something needs it, reads over it what
//! is to be read, and has Codex's service rest once nobody needs it.
//!
//! It looks at the account once after Linux came up or Codex was installed; when somebody asks;
//! after a conversation's turns, and every ten minutes while there is one or somebody looks; and
//! when Codex says that its sign-in changed. Which conversations there are it reads as Codex
//! tells of them (`threads`). A line that breaks is opened again for what still goes on. Nothing
//! here starts Linux, or counts as its being used.

use std::sync::Arc;
use std::time::Duration;

use cm_instance::CodexInstall;
use cm_proto::CodexSignIn;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, sleep, sleep_until};

use super::line::Line;
use super::link::Link;
use super::look::{self, Cause};
use super::needs::Needs;
use super::threads::{self, Which};

/// Linux has enough to do right after it came up.
const AFTER_START: Duration = Duration::from_secs(2);
const QUOTA_EVERY: Duration = Duration::from_secs(10 * 60);
/// A conversation's turns use the quota up. The official program looks as often.
const QUOTA_AFTER_TURN: Duration = Duration::from_secs(60);
/// Codex says that its sign-in changed for what a look brings about as well.
const NEWS_EVERY: Duration = Duration::from_secs(30);
const NEWS_AFTER: Duration = Duration::from_secs(1);
/// How often somebody signing in in a terminal is looked for.
const TERMINAL_EVERY: Duration = Duration::from_secs(5);
/// Codex tells of a conversation a moment before its own list has it, and several things at once.
const THREADS_AFTER: Duration = Duration::from_millis(300);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LAST_RETRY: Duration = Duration::from_secs(60);
/// How long the service is there for whoever comes back.
const REST_AFTER: Duration = Duration::from_secs(3 * 60);
/// Somebody else uses it for now, or starts it: a `codex` in a terminal does.
const REST_AGAIN: Duration = Duration::from_secs(10 * 60);

/// Until the account is gone, or has no Codex any more.
pub(super) async fn keep(line: Arc<Line>) {
    let mut install = line.account.codex_install();
    while turned(&mut install, true).await {
        line.change_needs(|needs| {
            needs.want_look(Instant::now() + AFTER_START, Cause::default());
        });
        tokio::select! {
            () = Keeper::new(&line).serve() => {}
            _ = turned(&mut install, false) => {}
        }
        // Linux stopped, and the relay with it.
        line.change_needs(Needs::give_up);
        line.hang_up().await;
    }
}

/// Waits until Codex is installed in a Linux that runs, or is not any more; `false` once nobody
/// tells.
async fn turned(install: &mut watch::Receiver<CodexInstall>, is_ready: bool) -> bool {
    let is_so = |now: &CodexInstall| matches!(now, CodexInstall::Ready { .. }) == is_ready;
    install.wait_for(is_so).await.is_ok()
}

struct Keeper<'a> {
    line: &'a Line,
    needs: watch::Receiver<Needs>,
    heard: broadcast::Receiver<Arc<Value>>,
    /// A turn ended since the last look.
    has_turned: bool,
    /// When somebody signing in in a terminal was last looked for.
    polled_at: Option<Instant>,
}

impl<'a> Keeper<'a> {
    fn new(line: &'a Line) -> Self {
        Self {
            line,
            needs: line.needs(),
            heard: line.hear(),
            has_turned: false,
            polled_at: None,
        }
    }

    async fn serve(mut self) {
        loop {
            self.rest_until_needed().await;
            self.attend_while_needed().await;
            self.line.hang_up().await;
        }
    }

    async fn needs_now(&mut self) -> Needs {
        loop {
            let needs = self.needs.borrow_and_update().clone();
            if !needs.is_uncounted {
                return needs;
            }
            self.line.count_conversations().await;
        }
    }

    /// Until somebody needs the line. Meanwhile the service ends, unless somebody else uses it.
    async fn rest_until_needed(&mut self) {
        let mut rests_at = Instant::now() + REST_AFTER;
        loop {
            let wanted_at = self.needs_now().await.wanted_at(Instant::now());
            if wanted_at.is_some_and(|at| at <= Instant::now()) {
                return;
            }
            tokio::select! {
                _ = self.needs.changed() => {}
                () = until(wanted_at) => {}
                () = sleep_until(rests_at) => {
                    rests_at = Instant::now() + REST_AGAIN;
                    if !self.line.account.rest_codex().await {
                        // Whoever uses it may talk in new ones, which nobody hears of.
                        self.line.want_threads();
                    }
                }
            }
        }
    }

    /// Until nobody needs it any more.
    async fn attend_while_needed(&mut self) {
        let mut retry = FIRST_RETRY;
        loop {
            let needs = self.needs_now().await;
            if needs.wanted_at(Instant::now()).is_none() {
                // A crew member's conversation told nobody that it began.
                self.line.count_conversations().await;
                if !self.needs.borrow().is_talking {
                    return;
                }
                continue;
            }
            let is_hopeless = match self.line.link().await {
                Ok(link) => {
                    self.attend(&link, &needs).await;
                    if !link.is_over() {
                        retry = FIRST_RETRY;
                        continue;
                    }
                    // What broke it a few times would break it again.
                    retry > FIRST_RETRY * 2
                }
                // Whoever asked has their answer: there is none.
                Err(_) => true,
            };
            if is_hopeless {
                self.line.change_needs(Needs::give_up);
            }
            self.needs.mark_unchanged();
            tokio::select! {
                () = sleep(retry) => retry = (retry * 2).min(LAST_RETRY),
                _ = self.needs.changed() => {}
            }
        }
    }

    /// Whatever comes first while the line is open: an end, a change, news, or what is due.
    async fn attend(&mut self, link: &Link, needs: &Needs) {
        let now = Instant::now();
        let due = [
            needs.look.map(|due| due.at),
            needs.threads.as_ref().map(|due| due.at),
            self.reads_at(needs, now),
            self.polls_at(needs, now),
            needs.ends_at(now),
        ];
        tokio::select! {
            () = link.over() => {}
            _ = self.needs.changed() => {}
            news = self.heard.recv() => self.take(news).await,
            () = until(due.into_iter().flatten().min()) => self.act(link, needs).await,
        }
    }

    /// When the quota is to be read again; `None` while nobody uses the account's Codex.
    fn reads_at(&self, needs: &Needs, now: Instant) -> Option<Instant> {
        if !needs.is_used(now) {
            return None;
        }
        let every = if self.has_turned {
            QUOTA_AFTER_TURN
        } else {
            QUOTA_EVERY
        };
        Some(self.line.looked_at().map_or(now, |at| at + every))
    }

    fn polls_at(&self, needs: &Needs, now: Instant) -> Option<Instant> {
        let polled_at = needs.follows(now).then_some(self.polled_at)?;
        Some(polled_at.map_or(now, |at| at + TERMINAL_EVERY))
    }

    async fn act(&mut self, link: &Link, needs: &Needs) {
        let now = Instant::now();
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        if let Some(due) = needs.look.filter(|due| due.at <= now) {
            // Whoever asks from here on wants another one.
            self.line.change_needs(|needs| needs.look = None);
            self.look(due.cause).await;
        } else if is_due(needs.threads.as_ref().map(|due| due.at)) {
            self.read_threads().await;
        } else if is_due(self.reads_at(needs, now)) {
            // Nor did it tell that it ended.
            self.line.count_conversations().await;
            if self.needs.borrow().is_used(now) {
                let is_brief = true;
                let cause = Cause {
                    is_brief,
                    ..Cause::default()
                };
                self.look(cause).await;
            }
        } else if is_due(self.polls_at(needs, now)) {
            self.polled_at = Some(now);
            self.look_for_terminal(link).await;
        }
    }

    async fn look(&mut self, cause: Cause) {
        self.has_turned = false;
        if self.line.look(cause).await.is_err() {
            // The line broke: the next one is for this too.
            self.want_look(Instant::now(), cause);
        }
    }

    async fn read_threads(&self) {
        let mut due = None;
        self.line.change_needs(|needs| due = needs.threads.take());
        if let Some(due) = due {
            // One that opens after the line broke has all of them read.
            self.line.read_threads(&due.which).await;
        }
    }

    /// Whether somebody signed in in a terminal, which nothing tells.
    async fn look_for_terminal(&mut self, link: &Link) {
        let Some(now @ CodexSignIn::SignedIn { .. }) = look::who(link, false).await else {
            return;
        };
        if self.line.sign_in_seen().as_ref() == Some(&now) {
            return;
        }
        self.look(Cause::default()).await;
        if matches!(self.line.sign_in_seen(), Some(CodexSignIn::SignedIn { .. })) {
            self.line.change_needs(|needs| needs.follows_until = None);
        }
    }

    async fn take(&mut self, news: Result<Arc<Value>, RecvError>) {
        let now = Instant::now();
        let looked_at = self.line.looked_at();
        let soon = looked_at.map_or(now, |at| at + NEWS_EVERY);
        let soon = soon.max(now + NEWS_AFTER);
        let Ok(news) = news else {
            // Too much was told at once: a look tells what was missed.
            self.want_look(soon, Cause::default());
            self.want_threads(now, Which::All);
            return;
        };
        if let Some(thread) = threads::told_of(&news) {
            self.want_threads(now + THREADS_AFTER, Which::one(thread));
        }
        let params = &news["params"];
        match news["method"].as_str().unwrap_or_default() {
            "account/updated" if params["reason"] != "workspaceRoutingReady" => {
                self.want_look(soon, Cause::default());
            }
            "account/rateLimits/updated" => self.line.take_limits(params).await,
            "thread/status/changed" if params["status"]["type"] != "active" => {
                self.has_turned = true;
            }
            "thread/deleted" => {
                if let Some(thread) = threads::told_of(&news) {
                    let gone = thread.to_ascii_lowercase();
                    if let Ok(true) = self.line.forget_thread(&gone).await {
                        // One that is to be deleted may have waited for it.
                        self.want_threads(now + THREADS_AFTER, Which::All);
                    }
                }
            }
            _ => {}
        }
    }

    fn want_look(&self, at: Instant, cause: Cause) {
        self.line.change_needs(|needs| needs.want_look(at, cause));
    }

    fn want_threads(&self, at: Instant, which: Which) {
        self.line
            .change_needs(|needs| needs.want_threads(at, which));
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}
