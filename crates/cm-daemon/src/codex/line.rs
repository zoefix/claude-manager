//! One account's own line to its Codex server: a relay that everybody who asks about the account
//! shares. Whoever needs it first has it opened, and `keeper` ends it once nobody does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_chat::codex::CodexRefusal;
use cm_conversations::is_uuid;
use cm_instance::CodexInstall;
use cm_model::plain_text::plain_line;
use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, CodexSignIn, ErrorCode, InstanceState};
use cm_store::CodexThreadsChange;
use jiff::Timestamp;
use serde_json::Value;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;

use super::kept::Copies;
use super::known::Known;
use super::link::{Heard, Link, Unanswered, no_relay};
use super::look::{self, Cause};
use super::needs::Needs;
use super::pictures::PictureOf;
use super::reading::Limits;
use super::reviews::Reviews;
use super::seen::{self, Seen};
use super::sign_in::Attempt;
use super::threads::{self, Which};
use super::{Accounts, not_installed};
use crate::daemon::Daemon;
use crate::instance::InstanceHandle;
use crate::runtime::Account;

/// Whoever asked for something may soon ask for more.
const LEASE: Duration = Duration::from_secs(2 * 60);
/// How long somebody takes to sign in in a terminal, at most.
const TERMINAL_SIGN_IN: Duration = Duration::from_secs(10 * 60);
/// What could not be read a moment ago is not asked for again at once.
const EVERYTHING_EVERY: Duration = Duration::from_secs(60);
/// How long a Linux that came up a moment ago may take to say whether it has Codex.
const LOOKED_FOR_WITHIN: Duration = Duration::from_secs(5);
/// Room for what the server tells: a conversation says something at every turn.
const NEWS_KEPT: usize = 256;
/// Of what the official program says, for the person alone: it can name them.
pub(super) const MAX_WORDS: usize = 300;

pub(super) struct Line {
    pub(super) id: InstanceId,
    pub(super) handle: InstanceHandle,
    pub(super) account: Account,
    /// Weak: what goes on here must not keep a daemon that stops.
    daemon: Weak<Daemon>,
    pub(super) shutdown: CancellationToken,
    link: tokio::sync::Mutex<Option<Arc<Link>>>,
    heard: Heard,
    needs: watch::Sender<Needs>,
    /// One at a time, so that whoever read last has the last word.
    reading: tokio::sync::Mutex<()>,
    /// The same of its conversations.
    listing: tokio::sync::Mutex<()>,
    last: Mutex<Last>,
    /// What the database has. Whoever saves writes what is known by then.
    saved: Arc<tokio::sync::Mutex<Seen>>,
    copies: Arc<Copies>,
    pub(super) attempt: Mutex<Option<Attempt>>,
    /// One sign-in at a time: the next waits here until the one before is given up.
    pub(super) signing_in: tokio::sync::Mutex<()>,
}

/// What came of the last look, for the news that follow it.
#[derive(Default)]
struct Last {
    looked_at: Option<Instant>,
    limits: Option<Limits>,
    /// When all of its conversations were last read, or were to be.
    listed_at: Option<Instant>,
    /// When each of those last changed, by the word of Codex.
    changed: HashMap<String, Timestamp>,
}

impl Line {
    /// Of the account whose database row has `saved`.
    pub(super) fn new(
        id: InstanceId,
        handle: InstanceHandle,
        account: Account,
        daemon: &Arc<Daemon>,
        saved: Arc<tokio::sync::Mutex<Seen>>,
        copies: Arc<Copies>,
    ) -> Self {
        Self {
            id,
            handle,
            account,
            daemon: Arc::downgrade(daemon),
            shutdown: daemon.shutdown.clone(),
            link: tokio::sync::Mutex::default(),
            heard: broadcast::channel(NEWS_KEPT).0,
            needs: watch::Sender::new(Needs::uncounted()),
            reading: tokio::sync::Mutex::default(),
            listing: tokio::sync::Mutex::default(),
            last: Mutex::default(),
            saved,
            copies,
            attempt: Mutex::default(),
            signing_in: tokio::sync::Mutex::default(),
        }
    }

    /// For a moment only: never while waiting for anything in Linux.
    pub(super) fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        let daemon = self.daemon.upgrade();
        daemon.ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    pub(super) fn accounts(&self) -> Result<Arc<Accounts>, ApiError> {
        Ok(Arc::clone(&self.daemon()?.codex))
    }

    pub(super) fn needs(&self) -> watch::Receiver<Needs> {
        self.needs.subscribe()
    }

    /// What is kept of its conversations.
    pub(super) fn copies(&self) -> &Arc<Copies> {
        &self.copies
    }

    pub(super) fn change_needs(&self, change: impl FnOnce(&mut Needs)) {
        self.needs.send_modify(change);
    }

    pub(super) fn hear(&self) -> broadcast::Receiver<Arc<Value>> {
        self.heard.subscribe()
    }

    pub(super) fn is_running(&self) -> bool {
        self.handle
            .with_status(|status| status.state == InstanceState::Running)
    }

    /// Once Linux does not run any more.
    pub(super) async fn stopped(&self) {
        let mut status = self.handle.watch_status();
        // An account that is gone runs no more either.
        let _ = status
            .wait_for(|status| status.state != InstanceState::Running)
            .await;
    }

    pub(super) fn is_installed(&self) -> bool {
        matches!(
            *self.account.codex_install().borrow(),
            CodexInstall::Ready { .. }
        )
    }

    /// Waits for a Linux that came up a moment ago to have looked for Codex. An installation takes
    /// longer than anybody waits here.
    async fn looked_for(&self) {
        let mut install = self.account.codex_install();
        let looked = install.wait_for(|now| !matches!(now, CodexInstall::Waiting));
        tokio::select! {
            _ = timeout(LOOKED_FOR_WITHIN, looked) => {}
            () = self.stopped() => {}
        }
    }

    /// Whether anything can be asked of it as it is now.
    fn can_be_asked(&self) -> bool {
        self.is_running() && self.is_installed()
    }

    /// Somebody looks at the account's Codex, or uses it, and may go on doing so.
    pub(super) fn lease(&self) {
        let until = Some(Instant::now() + LEASE);
        self.change_needs(|needs| needs.until = until);
    }

    /// Keeps the line open for a sign-in.
    pub(super) fn hold(self: &Arc<Self>) -> Hold {
        self.change_needs(|needs| needs.sign_ins += 1);
        Hold(Arc::clone(self))
    }

    /// Conversations may have begun or ended.
    pub(super) fn recount(&self) {
        self.needs
            .send_if_modified(|needs| !std::mem::replace(&mut needs.is_uncounted, true));
    }

    /// Whether there is any conversation with Codex. The hosts are asked, for those of the crew's
    /// members tell nobody when they begin or end.
    pub(super) async fn count_conversations(&self) {
        self.change_needs(|needs| needs.is_uncounted = false);
        let Ok(hosts) = self.daemon().map(|daemon| Arc::clone(&daemon.chat_hosts)) else {
            return;
        };
        let hosts = hosts.with(self.id, Provider::Codex).await;
        let is_talking = hosts.iter().any(|host| host.lock().is_live());
        self.needs.send_if_modified(|needs| {
            let has_changed = needs.is_talking != is_talking;
            needs.is_talking = is_talking;
            has_changed
        });
    }

    /// A conversation was refused for its sign-in.
    pub(super) fn doubt(&self) {
        if self.can_be_asked() {
            self.needs
                .send_if_modified(|needs| needs.doubt(Instant::now()));
        }
    }

    /// Conversation `thread` is not as the list has it.
    pub(super) fn doubt_thread(&self, thread: &str) {
        // One that is none would have Codex refuse the others asked for with it.
        if self.can_be_asked() && is_uuid(thread) {
            self.change_needs(|needs| needs.want_threads(Instant::now(), Which::one(thread)));
        }
    }

    /// OpenAI's sign-in page was asked for in the account's Linux: nothing tells how it ends.
    pub(super) fn follow_terminal(&self) {
        if self.can_be_asked() {
            let until = Some(Instant::now() + TERMINAL_SIGN_IN);
            self.change_needs(|needs| needs.follows_until = until);
        }
    }

    /// Somebody looks at what was read long ago, or never.
    pub(super) fn want_everything(&self) {
        let is_recent = self
            .looked_at()
            .is_some_and(|at| at.elapsed() < EVERYTHING_EVERY);
        if !is_recent && self.can_be_asked() {
            self.change_needs(|needs| needs.want_look(Instant::now(), Cause::default()));
        }
    }

    /// Somebody looks at the account's list: what nobody told of since it was read shows soon.
    pub(super) fn want_threads(&self) {
        if !self.can_be_asked() {
            return;
        }
        let (now, is_open) = (Instant::now(), self.is_open());
        {
            let mut last = self.last();
            if !threads::is_old(last.listed_at, now, is_open) {
                return;
            }
            // Nor is it tried again at once where that fails.
            last.listed_at = Some(now);
        }
        self.change_needs(|needs| needs.want_threads(now, Which::All));
    }

    /// The same for whom the line is not opened: that would start Codex's service where it rests.
    pub(super) fn want_threads_while_open(&self) {
        if self.is_open() {
            self.want_threads();
        }
    }

    /// Whether the line is open, or somebody opens it.
    fn is_open(&self) -> bool {
        self.link.try_lock().map_or(true, |link| {
            link.as_ref().is_some_and(|open| !open.is_over())
        })
    }

    /// The link that is open, or a new one, for which Codex's service starts if it does not run.
    /// Never starts Linux, and does not wait for an installation.
    pub(super) async fn link(&self) -> Result<Arc<Link>, ApiError> {
        self.looked_for().await;
        let mut link = self.link.lock().await;
        if let Some(open) = link.as_ref().filter(|open| !open.is_over()) {
            return Ok(Arc::clone(open));
        }
        *link = None;
        if !self.is_running() {
            return Err(self.not_running());
        }
        if !self.is_installed() {
            return Err(not_installed());
        }
        let ready = self.account.codex_ready().await;
        self.accounts()?.reached(self, &ready);
        ready?;
        let pipe = self.account.codex_relay().await?;
        let opened = Arc::new(Link::open(pipe, self.heard.clone()).await?);
        *link = Some(Arc::clone(&opened));
        // Nobody told what became of its conversations until now.
        self.change_needs(|needs| needs.want_threads(Instant::now(), Which::All));
        Ok(opened)
    }

    /// The link that is open; none is opened for whoever asks.
    pub(super) async fn opened(&self) -> Option<Arc<Link>> {
        let link = self.link.lock().await;
        link.as_ref().filter(|open| !open.is_over()).cloned()
    }

    /// The relay ends once whoever still waits for an answer has it.
    pub(super) async fn hang_up(&self) {
        *self.link.lock().await = None;
    }

    /// One official request, for whoever asks from elsewhere in the daemon.
    pub(super) async fn call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.lease();
        let thread = params["threadId"].as_str().map(str::to_owned);
        let answer = self.link().await?.ask(method, params).await;
        let error = match answer {
            Ok(answer) => return Ok(answer),
            Err(Unanswered::Refused(error)) => refused(&error),
            Err(Unanswered::Gone) => return Err(no_relay("no answer")),
        };
        let is_of_thread = matches!(
            error.code,
            ErrorCode::CodexConversationArchived | ErrorCode::CodexConversationMissing
        );
        if let Some(thread) = thread.filter(|_| is_of_thread) {
            self.doubt_thread(&thread);
        }
        Err(error)
    }

    /// A picture of an old message, in base64; nothing where Codex's record has none.
    pub(super) async fn picture(&self, picture: PictureOf) -> Result<Option<String>, ApiError> {
        self.lease();
        let read = self.link().await?.picture(picture).await;
        read.map_err(|_| no_relay("no answer"))
    }

    /// Nobody else reads who is signed in meanwhile: what they began to read before would bring
    /// back what was.
    pub(super) async fn alone(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.reading.lock().await
    }

    /// Reads what `cause` is about, and shows what comes of it. Fails only when nothing could be
    /// asked; what Codex cannot tell stays as it was.
    pub(super) async fn look(&self, cause: Cause) -> Result<(), ApiError> {
        let _alone = self.alone().await;
        let link = self.link().await?;
        let before = self.sign_in_seen().unwrap_or(CodexSignIn::Unread);
        let found = look::look(&link, &before, cause).await;
        if link.is_over() {
            return Err(no_relay("the relay ended"));
        }
        self.last().looked_at = Some(Instant::now());
        if found.limits.is_some() {
            self.last().limits.clone_from(&found.limits);
        }
        self.learn(|known| known.take_found(found, Timestamp::now()))
            .await;
        Ok(())
    }

    /// Nobody else reads which conversations it has meanwhile, or changes them there.
    pub(super) async fn list_alone(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.listing.lock().await
    }

    /// Reads which of `which` Codex has now, and tells it what the person did to them here that
    /// it does not know yet.
    pub(super) async fn read_threads(&self, which: &Which) {
        let _alone = self.list_alone().await;
        let Ok(link) = self.link().await else {
            return;
        };
        let Some(change) = self.take_in(&link, which).await else {
            return;
        };
        self.tell_titles(&link).await;
        if *which == Which::All || change >= CodexThreadsChange::Rows {
            let mut reviews = Reviews::new(self.id);
            self.delete_waiting(&link, &mut reviews).await;
        }
    }

    /// Takes in what Codex has now of `which` of its conversations, and tells everybody who shows
    /// them where a list reads otherwise for it; what is kept of them follows (`kept`). `None`
    /// where that could not be read, or kept.
    pub(super) async fn take_in(&self, link: &Link, which: &Which) -> Option<CodexThreadsChange> {
        let Some(found) = threads::read(link, which).await else {
            tracing::debug!(instance = %self.id, "an account's Codex did not list its conversations");
            return None;
        };
        {
            let mut last = self.last();
            if *which == Which::All {
                last.listed_at = Some(Instant::now());
                last.changed.clear();
            }
            last.changed.extend(found.changed);
        }
        let daemon = self.daemon().ok()?;
        let mut found: Vec<_> = found.threads.into_values().collect();
        for thread in found.iter_mut().filter(|thread| thread.is_headless) {
            // Somebody talks in it here, so it does not run by itself alone any more.
            let live = daemon.chat.live_session(self.id, &thread.thread);
            thread.is_headless = live.is_none();
        }
        let (id, asked) = (self.id, which.ids());
        let saved = daemon
            .store
            .call(move |store| store.save_codex_threads(id, asked.as_deref(), &found))
            .await;
        let change = saved
            .inspect_err(|error| {
                tracing::warn!(instance = %id, code = %error.code, "an account's conversations with Codex could not be kept");
            })
            .ok()?;
        if change == CodexThreadsChange::Titles {
            let _ = crate::conversations::labels_changed(&daemon, id).await;
        }
        // For their times alone, the lists that somebody shows are made again every few seconds.
        if change >= CodexThreadsChange::Rows {
            crate::conversations::index_changed(&daemon, id);
        }
        self.change_needs(Needs::listed);
        Some(change)
    }

    /// When conversation `thread` last changed, as far as Codex was heard to say.
    pub(super) fn changed_at(&self, thread: &str) -> Option<Timestamp> {
        self.last().changed.get(thread).copied()
    }

    pub(super) fn looked_at(&self) -> Option<Instant> {
        self.last().looked_at
    }

    /// Who was signed in when somebody last read it.
    pub(super) fn sign_in_seen(&self) -> Option<CodexSignIn> {
        Some(self.accounts().ok()?.seen(self.id)?.sign_in)
    }

    /// Takes in what a turn changed of the quota, by the server's own word.
    pub(super) async fn take_limits(&self, params: &Value) {
        let quota = {
            let mut last = self.last();
            let Some(limits) = last.limits.as_mut() else {
                return;
            };
            if !limits.update(params) {
                return;
            }
            limits.quota(Timestamp::now())
        };
        self.learn(|known| {
            // Whoever it was may be gone since.
            if known.seen.quota.is_some() {
                known.seen.quota = Some(quota);
            }
        })
        .await;
    }

    /// Changes what is known of the account's Codex, shows it and keeps it for later. `None` when
    /// the account has none any more.
    pub(super) async fn learn<T>(&self, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let learned = self.accounts().ok()?.change(self, change);
        self.save().await;
        learned
    }

    /// Whoever is last writes what is known by then, so nothing older ever replaces it.
    async fn save(&self) {
        let mut saved = self.saved.lock().await;
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let Some(now) = daemon.codex.seen(self.id) else {
            return;
        };
        let store = daemon.store.clone();
        drop(daemon);
        seen::save(&store, self.id, &saved, &now).await;
        *saved = now;
    }

    pub(super) fn not_running(&self) -> ApiError {
        ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
            .with_param("account", self.account.command())
    }

    fn last(&self) -> MutexGuard<'_, Last> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps an account's line open for as long as it is there.
pub(super) struct Hold(Arc<Line>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.change_needs(|needs| needs.sign_ins -= 1);
    }
}

/// `error`, which the official program answered with, as the rest of the daemon hears of it.
pub(super) fn refused(error: &Value) -> ApiError {
    let (code, message) = match CodexRefusal::of(error) {
        CodexRefusal::BusyElsewhere(_) => return busy_elsewhere(),
        CodexRefusal::Archived => (
            ErrorCode::CodexConversationArchived,
            "Codex has the conversation in its archive",
        ),
        CodexRefusal::Missing => (
            ErrorCode::CodexConversationMissing,
            "Codex does not have the conversation",
        ),
        _ => (
            ErrorCode::CodexServerFailed,
            "the account's Codex refused a request",
        ),
    };
    ApiError::new(code, message).with_param("reason", plain_line(said(error), MAX_WORDS))
}

/// Another program of the account's Linux is at work in the conversation, such as `codex exec` in
/// a terminal. Codex neither opens, archives nor deletes it until that is over, and nothing here
/// can end it: the place is not `linux`, which the person may have ended.
pub(crate) fn busy_elsewhere() -> ApiError {
    let words = "another program is at work in the conversation";
    ApiError::new(ErrorCode::ConversationInUse, words).with_param("place", "terminal")
}

/// What the official program says of an error it answered with.
pub(super) fn said(error: &Value) -> &str {
    error["message"].as_str().unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_refusal_tells_an_archived_conversation_from_one_that_is_gone() {
        let refused = |words: &str| refused(&json!({ "code": -32600, "message": words }));
        for (words, code) in [
            (
                "session 01a2 is archived. Run `codex unarchive 01a2` to unarchive it first.",
                ErrorCode::CodexConversationArchived,
            ),
            (
                "thread not loaded: 01a2",
                ErrorCode::CodexConversationMissing,
            ),
            (
                "no rollout found for thread id 01a2",
                ErrorCode::CodexConversationMissing,
            ),
            ("invalid cursor: 01a2", ErrorCode::CodexServerFailed),
        ] {
            let error = refused(words);
            assert_eq!((error.code, error.param("reason")), (code, Some(words)));
        }
        let busy = refused("thread 01a2 already has an active writer");
        assert_eq!(busy.code, ErrorCode::ConversationInUse);
        assert_eq!(busy.param("place"), Some("terminal"));
    }
}
