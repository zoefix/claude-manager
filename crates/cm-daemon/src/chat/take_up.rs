//! A phone takes up again a conversation that runs nowhere (`chat.resume`, remote.md 手機接續):
//! the service starts it in a host of its own for the phone, as a phone's new conversation runs
//! (`phone_hosts.rs`), on the same path [繼續] takes (`--resume`, what the daemon kept of it,
//! `resume.rs`), and its first message goes in as a new conversation's does.
//!
//! - Under the account it belongs to (`owners.rs`), whichever account the phone named, as long
//!   as that account sees it here too; one whose Linux runs as the Claude sign-in its record
//!   names comes first, so that Claude Code asks nobody whose it is (`session_owner`). One with
//!   Codex is its own account's alone.
//! - In the folder it ran in, which must still be one its account may start in (`chat.start`'s
//!   check); a worktree that is gone gives way to its repository, as [繼續] goes back.
//! - In the mode and with the model it last ran with; the phone's switches decide whether the
//!   mode stands (the caller's `ModeFor`).
//! - One `claude` for one conversation (`claims.rs`): under the lock `chat.start` holds, one the
//!   service runs is not started again (the message goes to it), and one a tab on the app's own
//!   engine holds is refused. One whose `claude` is on its way out, its tab just closed, is
//!   neither joined nor started beside it: the lock is let go and it is waited for
//!   ([`LEAVES_WITHIN`]), then the conversation goes on as one that ended; past that it is in
//!   use, and nothing was sent. So is one with Codex that was let go, until what it runs is
//!   stopped; its relay, which has no part in the conversation any more, may end after that.
//! - Codex may not open it: put away, at work in a terminal, or its account signed out. It says so
//!   within moments ([`OPENS_WITHIN`]), and the message goes in after that alone, so that the
//!   phone still has what was not sent.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_chat::codex::CodexRefusal;
use cm_model::Provider;
use cm_proto::chat::{CannotResume, ChatCommandResult, ChatRef, PermissionModeId};
use cm_proto::{ApiError, ChatRecord};
use tokio::time::Instant;

use super::archive::RecordPlace;
use super::codex;
use super::owners::Sharing;
use super::resume::Kept;
use super::runners::{LaunchChoice, LaunchStart, RunnerConfig};
use super::service::{ChatService, Found, Live};
use super::session_owner::Taker;
use super::start::FirstMessage;
use super::viewers::Viewer;
use crate::chat_host::Host;

/// How long a phone waits, in all, for the `claude` of a conversation that is ending.
const LEAVES_WITHIN: Duration = Duration::from_secs(8);
/// How often it is looked at meanwhile: its host, its record and its runner each tell a part.
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How long a phone's message waits for Codex to open its conversation: with an account whose
/// Linux has to start first it goes in before that.
const OPENS_WITHIN: Duration = Duration::from_secs(10);

/// What a phone asks to go on with.
pub(crate) struct PhoneTakeUp {
    /// As the phone named it: the account may not be the one it belongs to.
    pub(crate) chat: ChatRef,
    pub(crate) key: String,
    pub(crate) text: String,
    pub(crate) images: Vec<String>,
}

/// The mode it goes on in, given the one it last ran in.
pub(crate) type ModeFor = Box<dyn FnOnce(Option<PermissionModeId>) -> PermissionModeId + Send>;

/// What came of it.
pub(crate) enum TakenUp {
    /// Started again, in `mode`; `last` is the mode it last ran in, when known; `sent` is what
    /// it made of the message.
    Started {
        chat: ChatRef,
        mode: PermissionModeId,
        last: Option<PermissionModeId>,
        sent: Result<ChatCommandResult, ApiError>,
    },
    /// The service runs it already: nothing was started, and the message is the caller's to
    /// send as to any live conversation.
    Running {
        chat: ChatRef,
        mode: Option<PermissionModeId>,
    },
}

/// Why it cannot go on from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Block {
    NoRecord,
    FolderGone,
    /// Codex has it in its archive.
    Archived,
    /// Codex does not have it any more.
    Missing,
}

impl Block {
    pub(super) fn reason(self) -> CannotResume {
        match self {
            Self::NoRecord => CannotResume::NoRecord,
            Self::FolderGone => CannotResume::FolderGone,
            Self::Archived => CannotResume::Archived,
            Self::Missing => CannotResume::Missing,
        }
    }

    /// What a phone hears, without a path.
    pub(super) fn refusal(self) -> ApiError {
        match self {
            Self::NoRecord => super::service::unknown_chat(),
            Self::FolderGone => ApiError::not_found("folder", "?"),
            Self::Archived => codex::refusal(CodexRefusal::Archived),
            Self::Missing => codex::refusal(CodexRefusal::Missing),
        }
    }
}

/// How it would go on.
pub(super) struct Plan {
    pub(super) owner: cm_model::InstanceId,
    /// The folder to start in, as `chat.start` checks it.
    pub(super) cwd: String,
    /// What the daemon kept of it, when it kept anything.
    kept: Option<Kept>,
    pub(super) last: LaunchChoice,
    /// The accounts that see it here, any of which may have run it.
    seen_by: Vec<cm_model::InstanceId>,
}

fn model_id(instance: cm_proto::chat::InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(instance.as_uuid())
}

fn chat_id(instance: cm_model::InstanceId) -> cm_proto::chat::InstanceId {
    cm_proto::chat::InstanceId::from(instance.as_uuid())
}

/// The id `live`, just taken up, goes on by: Codex may give one that nothing was said in another
/// now. Why, where Codex would not open it.
async fn gone_on(live: &Live) -> Result<ChatRef, ApiError> {
    match live.host.provider {
        Provider::Claude => return Ok(live.chat()),
        Provider::Codex => {}
    }
    let now = live.linked(Instant::now() + OPENS_WITHIN).await;
    if now.ended.is_none() {
        return Ok(now.chat);
    }
    let why = live.host.bridge_failure();
    Err(why.unwrap_or_else(super::service::ended))
}

fn phone_record() -> ChatRecord {
    super::phone_hosts::record()
}

impl ChatService {
    /// Whether the service runs `chat` now, under whichever account: a `claude` that has not
    /// ended.
    pub(crate) fn runs(&self, chat: &ChatRef) -> bool {
        match self.find(&self.resolve(&lowered(chat))) {
            Found::Live(live) => live.runner.status().borrow().ended.is_none(),
            Found::Ended { .. } | Found::Closed => false,
        }
    }

    /// Why the conversation `chat`, which runs nowhere, cannot be taken up again now; none when
    /// it can, or when it runs. Where it is in use the snapshot already says so.
    pub(crate) async fn resume_block(&self, chat: &ChatRef) -> Option<CannotResume> {
        let chat = self.last_id(lowered(chat));
        let ended = match self.find(&self.resolve(&chat)) {
            Found::Live(live) if live.runner.status().borrow().ended.is_none() => return None,
            Found::Live(live) => Some(live),
            Found::Ended { .. } | Found::Closed => None,
        };
        self.plan(&chat, ended.as_ref())
            .await
            .err()
            .map(Block::reason)
    }

    /// `chat.resume` for `viewer`, a phone.
    pub(crate) async fn take_up_for_phone(
        self: &Arc<Self>,
        viewer: &Viewer,
        request: PhoneTakeUp,
        mode_for: ModeFor,
    ) -> Result<TakenUp, ApiError> {
        let asked = self.last_id(lowered(&request.chat));
        let session = asked.session.clone();
        let archive = &self.surroundings.archive;
        let asked_under = model_id(asked.instance);
        // A disk takes its time to answer: the starts of other accounts do not wait for it. Where
        // the conversation is open is asked last: that it is open nowhere holds for seconds only.
        let mut disks = HashMap::from([(asked_under, archive.check_ready(asked_under).await)]);
        let deadline = Instant::now() + LEAVES_WITHIN;
        let mut accounts = archive.with_claude_desktop();
        accounts.push(asked_under);
        // The one that ended and was let go of here, waited for until its programs are gone.
        let mut let_go: Option<Arc<Live>> = None;
        let (starts, ended, plan) = loop {
            let ahead = self.ahead(&asked, self.held_elsewhere(&asked)).await;
            let starts = self.starts.lock().await;
            self.refuse_what_goes_to_desktop(&session)?;
            if self.is_leaving(&asked, &accounts, deadline) {
                // Every account's starts wait for the lock; all is looked at again after.
                drop(starts);
                self.until_left(&asked, &accounts, deadline).await?;
                continue;
            }
            let ended = match self.find(&self.resolve(&asked)) {
                Found::Live(live) if live.runner.status().borrow().ended.is_none() => {
                    let status = live.runner.status().borrow().clone();
                    return Ok(TakenUp::Running {
                        chat: status.chat,
                        mode: status.running.mode,
                    });
                }
                Found::Live(live) => Some(live),
                Found::Ended { .. } | Found::Closed => let_go.clone(),
            };
            if self.surroundings.hosts.app_runs_claude(&session)
                || self.held_as_known(&session).is_some()
                || self
                    .still(ahead, self.held_elsewhere(&asked))
                    .await
                    .is_some()
            {
                return Err(super::service::in_use());
            }
            let plan = self
                .plan_as(&asked, ended.as_ref(), true)
                .await
                .map_err(Block::refusal)?;
            if self.is_leaving(&asked, &plan.seen_by, deadline) {
                // Under another account that sees it: waited for as above.
                accounts.extend(plan.seen_by);
                continue;
            }
            if let Some(ready) = disks.get(&plan.owner) {
                ready.clone()?;
                match &ended {
                    // Its `claude` went on in the terminal, or is slow to go: it ends first.
                    Some(live) if live.host.has_claude() => {
                        drop(starts);
                        live.runner.close().await;
                        tokio::time::timeout_at(deadline, live.host.until_claude_ended())
                            .await
                            .map_err(|_| super::service::in_use())?;
                        let_go = Some(Arc::clone(live));
                        continue;
                    }
                    _ => break (starts, ended, plan),
                }
            }
            // Another account's: its disk is asked with the lock let go, and all the rest is
            // looked at again. Each account's is asked once, so this ends.
            drop(starts);
            let ready = archive.check_ready(plan.owner).await;
            disks.insert(plan.owner, ready);
        };
        let mode = mode_for(plan.last.mode);
        let images = self.images.take(asked.instance, &request.images)?;
        let kept = match ended {
            // It stays readable no longer: what it kept is taken up once it is let go.
            Some(live) => {
                live.runner.give_way().await;
                Kept::of(Arc::clone(&live.host)).await
            }
            None => plan.kept,
        };
        let provider = plan.last.provider;
        let host = match self.phone_host(plan.owner, provider, &plan.cwd).await {
            Ok(host) => host,
            Err(error) => {
                self.images.put_back(asked.instance, &request.images);
                return Err(error);
            }
        };
        let mut config = match &kept {
            Some(kept) => kept.config(&host).await,
            None => None,
        }
        .unwrap_or_else(|| {
            RunnerConfig::new(
                LaunchStart::Resume {
                    session: session.clone(),
                },
                LaunchChoice {
                    provider,
                    ..LaunchChoice::default()
                },
            )
        });
        config.launch.mode = Some(mode);
        config.launch.model.clone_from(&plan.last.model);
        config.launch.effort = plan.last.effort.clone().or(config.launch.effort);
        config.launch.tier = plan.last.tier.clone().or(config.launch.tier);
        config.launch.engine = plan.last.engine.or(config.launch.engine);
        config.launch.last_engine = plan.last.last_engine.or(config.launch.last_engine);
        if config.launch.engine.is_none() {
            config.launch.engine = self.engine_of(plan.owner, &session).await;
        }
        if config.launch.last_engine.is_none() {
            config.launch.last_engine = self.last_engine_of(plan.owner, &session).await;
        }
        config.recovery = self.recovery();
        let is_stand_in = !provider.is_claude() && config.has_stand_in();
        let runner = match self.starter().start(Arc::clone(&host), config) {
            Ok(runner) => runner,
            Err(error) => {
                self.images.put_back(asked.instance, &request.images);
                self.surroundings.hosts.remove(&host).await;
                return Err(error);
            }
        };
        if let Some(kept) = kept {
            self.retire(kept).await;
        }
        let live = Arc::new(Live::new(runner, host, is_stand_in));
        self.add(Arc::clone(&live));
        super::monitor::spawn(self, &live);
        tracing::info!(host = %live.host.id, instance = %plan.owner, ?mode, "took a conversation up again for a phone");
        drop(starts);
        let chat = match gone_on(&live).await {
            Ok(chat) => chat,
            Err(why) => {
                self.images.put_back(asked.instance, &request.images);
                return Err(why);
            }
        };
        let message = FirstMessage {
            key: request.key,
            text: request.text,
            images: request.images,
        };
        let sent = self
            .first_message(viewer, &live, chat.clone(), message, images)
            .await;
        Ok(TakenUp::Started {
            chat,
            mode,
            last: plan.last.mode,
            sent,
        })
    }

    /// Whether a `claude` of `chat`, or what runs it with Codex, is on its way out, under one of
    /// `accounts` if its host was removed. What it is told by then goes with it, and another
    /// beside it would write the same record. A tab that says it closes counts until `deadline`
    /// (`Live::is_leaving`).
    fn is_leaving(
        &self,
        chat: &ChatRef,
        accounts: &[cm_model::InstanceId],
        deadline: Instant,
    ) -> bool {
        if let Found::Live(live) = self.find(&self.resolve(chat)) {
            if live.is_leaving(Instant::now() >= deadline) {
                return true;
            }
            // It runs, whatever else of it ends.
            if live.runner.status().borrow().ended.is_none() {
                return false;
            }
        }
        let hosts = &self.surroundings.hosts;
        let is_removed = |account: &cm_model::InstanceId| {
            let leaving = hosts.leaving(*account, &chat.session);
            !leaving.is_empty()
        };
        // One whose runner was let go has nothing left to run for.
        let is_let_go = |host: &Arc<Host>| {
            !self.runs_in(&host.id) && host.has_claude() && host.lock().is_daemons()
        };
        accounts.iter().any(is_removed) || hosts.running(&chat.session).iter().any(is_let_go)
    }

    /// Waits until none of `chat` is on its way out any more ([`Self::is_leaving`]); in use when
    /// one still is at `deadline`. Never under the lock of `starts`.
    async fn until_left(
        &self,
        chat: &ChatRef,
        accounts: &[cm_model::InstanceId],
        deadline: Instant,
    ) -> Result<(), ApiError> {
        while self.is_leaving(chat, accounts, deadline) {
            if Instant::now() >= deadline {
                tracing::info!("a phone was kept from a conversation that did not end in time");
                return Err(super::service::in_use());
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        Ok(())
    }

    /// How `chat` would go on: under which account, in which folder, from what was kept.
    /// `ended` is the service's own conversation that ended, still readable.
    pub(super) async fn plan(
        &self,
        chat: &ChatRef,
        ended: Option<&Arc<Live>>,
    ) -> Result<Plan, Block> {
        self.plan_as(chat, ended, false).await
    }

    /// As [`plan`](Self::plan); `by_sign_in` prefers the accounts whose Linux runs as the Claude
    /// sign-in the record names, as Claude Code asks none of them whose it is.
    async fn plan_as(
        &self,
        chat: &ChatRef,
        ended: Option<&Arc<Live>>,
        by_sign_in: bool,
    ) -> Result<Plan, Block> {
        if let Some(live) = ended {
            let status = live.runner.status().borrow().clone();
            if live.host.provider == Provider::Codex {
                self.refuse_blocked(live.host.instance, &status.chat.session)
                    .await?;
            }
            let kept = Kept::of(Arc::clone(&live.host)).await;
            let saved = kept.as_ref().map(|kept| kept.saved().last_known());
            let last = LaunchChoice {
                provider: live.host.provider,
                mode: status.running.mode.or_else(|| saved.as_ref()?.mode),
                model: status
                    .running
                    .model
                    .clone()
                    .or_else(|| saved.as_ref()?.model.clone()),
                effort: status
                    .running
                    .effort
                    .clone()
                    .or_else(|| saved.as_ref()?.effort.clone()),
                tier: status
                    .running
                    .tier
                    .clone()
                    .or_else(|| saved.as_ref()?.tier.clone()),
                worktree: None,
                engine: status.running.engine.or_else(|| saved.as_ref()?.engine),
                last_engine: status
                    .running
                    .last_engine
                    .or_else(|| saved.as_ref()?.last_engine),
                plugin: status
                    .running
                    .plugin
                    .clone()
                    .or_else(|| saved.as_ref()?.plugin.clone()),
            };
            let owner = live.host.instance;
            let cwd = self.start_in(owner, &live.host.cwd, None).await?;
            return Ok(Plan {
                owner,
                cwd,
                kept: None,
                last,
                seen_by: vec![owner],
            });
        }
        let provider = self.whose(chat, &Found::Closed).await;
        let anywhere = self.kept_anywhere(&chat.session).await;
        let (owner, seen_by) = match provider {
            Provider::Claude => {
                let archive = &self.surroundings.archive;
                let sharing = archive
                    .sharing(&chat.session)
                    .await
                    .map_err(|_| Block::NoRecord)?;
                let owner = self
                    .owner(chat, &sharing, anywhere.as_ref(), by_sign_in)
                    .await?;
                let seen_by: Vec<_> = sharing.accounts.iter().copied().map(model_id).collect();
                (owner, seen_by)
            }
            Provider::Codex => {
                let owner = model_id(chat.instance);
                self.refuse_blocked(owner, &chat.session).await?;
                (owner, vec![owner])
            }
        };
        let kept = anywhere.filter(|kept| kept.host().instance == owner);
        let (cwd, place) = match &kept {
            Some(kept) => (kept.host().cwd.clone(), None),
            None => {
                let archive = &self.surroundings.archive;
                let place = archive
                    .record_place(owner, &chat.session)
                    .await
                    .ok()
                    .flatten()
                    .ok_or(Block::NoRecord)?;
                (place.cwd.clone(), Some(place))
            }
        };
        let cwd = self.start_in(owner, &cwd, place.as_ref()).await?;
        let last = kept
            .as_ref()
            .map(|kept| kept.saved().last_known())
            .unwrap_or_else(|| LaunchChoice {
                provider,
                ..LaunchChoice::default()
            });
        Ok(Plan {
            owner,
            cwd,
            kept,
            last,
            seen_by,
        })
    }

    /// Fails where `account`'s Codex would not open `session`, as far as that is known.
    async fn refuse_blocked(
        &self,
        account: cm_model::InstanceId,
        session: &str,
    ) -> Result<(), Block> {
        match self.codex_block(account, session).await {
            Some(block) => Err(block),
            None => Ok(()),
        }
    }

    /// The account `chat` belongs to, as the list says, when the account it was asked under
    /// sees it too: in a record here, or in what a host of that account kept. `by_sign_in`
    /// prefers those signed in as its record names ([`Sharing::taker`]).
    async fn owner(
        &self,
        chat: &ChatRef,
        sharing: &Sharing,
        kept: Option<&Kept>,
        by_sign_in: bool,
    ) -> Result<cm_model::InstanceId, Block> {
        let kept_by = kept.map(|kept| chat_id(kept.host().instance));
        if !sharing.accounts.contains(&chat.instance) && kept_by != Some(chat.instance) {
            return Err(Block::NoRecord);
        }
        if sharing.accounts.is_empty() {
            return Ok(model_id(chat.instance));
        }
        let known = self.known(&chat.session).await;
        let signed_in = if by_sign_in && known.running.is_none() {
            self.signed_in_as_owner(&chat.session, sharing).await
        } else {
            Vec::new()
        };
        sharing
            .taker(known, &signed_in)
            .map(model_id)
            .ok_or(Block::NoRecord)
    }

    /// Those of `sharing`'s accounts whose Linux runs that run as the Claude sign-in `session`'s
    /// record names, with the engine each would take it up with.
    async fn signed_in_as_owner(
        &self,
        session: &str,
        sharing: &Sharing,
    ) -> Vec<cm_proto::chat::InstanceId> {
        let mut takers = Vec::new();
        for account in &sharing.accounts {
            if !sharing.up.contains(account) {
                continue;
            }
            let account = model_id(*account);
            takers.push(Taker {
                account,
                choice: self.engine_of(account, session).await,
                last: self.last_engine_of(account, session).await,
            });
        }
        if takers.is_empty() {
            return Vec::new();
        }
        let archive = &self.surroundings.archive;
        let found = archive.signed_in_as_owner(session, &takers).await;
        found.into_iter().map(chat_id).collect()
    }

    /// The folder to start in for `owner`, checked as `chat.start` checks one; a worktree that
    /// is gone gives way to its repository.
    pub(super) async fn start_in(
        &self,
        owner: cm_model::InstanceId,
        cwd: &str,
        place: Option<&RecordPlace>,
    ) -> Result<String, Block> {
        let archive = &self.surroundings.archive;
        if let Ok(folder) = archive.start_folder(owner, cwd).await {
            return Ok(folder);
        }
        match place {
            Some(place) if place.worktree.is_some() && place.project != cwd => archive
                .start_folder(owner, &place.project)
                .await
                .map_err(|_| Block::FolderGone),
            _ => Err(Block::FolderGone),
        }
    }

    /// A new host for the phone, as its own new conversation gets.
    pub(super) async fn phone_host(
        &self,
        owner: cm_model::InstanceId,
        provider: Provider,
        cwd: &str,
    ) -> Result<Arc<Host>, ApiError> {
        let made = self
            .surroundings
            .hosts
            .create(
                owner,
                provider,
                cwd.to_owned(),
                phone_record(),
                cm_proto::VERSION.to_owned(),
            )
            .await?;
        self.surroundings
            .hosts
            .get(&made.id, |account| (self.surroundings.accounts)(account))
            .await
    }

    /// The host it was kept in let it go: one the service made for a phone goes, another (a
    /// tab's) keeps no queue.
    async fn retire(&self, kept: Kept) {
        if super::phone_hosts::is_own(kept.host()) {
            let host = Arc::clone(kept.host());
            tracing::info!(host = %host.id, "removed the host a phone's conversation went on from");
            self.surroundings.hosts.remove(&host).await;
        } else {
            kept.forget_queue().await;
        }
    }
}

fn lowered(chat: &ChatRef) -> ChatRef {
    ChatRef {
        instance: chat.instance,
        session: chat.session.to_ascii_lowercase(),
    }
}

#[cfg(test)]
#[path = "take_up_tests.rs"]
mod tests;
