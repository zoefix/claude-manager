//! The id a phone is answered with, by which it goes on asking: nothing tells it of another. A
//! conversation with Codex that is begun or copied goes by a stand-in until the official server
//! names it (`start.rs`), and a copy with Claude until its plugin does as Claude Code comes up,
//! so the answer waits for that, for less time than a phone waits for its answer.
//!
//! - One Codex's server refuses is let go of, and the phone hears why instead. Nothing was said
//!   in it: the server names a conversation before it takes a message, so that whoever starts it
//!   again says nothing twice.
//! - One that has no name in time, as where the account's Linux is still starting, is answered
//!   by its stand-in: it goes on, and is found by that for as long as it runs. Once it has its
//!   own, lists name the stand-in as an id it had before (`list.rs`), which leads the phone on.
//!   A copy that takes the place of its original is not answered so, as the original would be
//!   gone for one that may never be; with Claude such a copy has its own id before it runs.
//! - One that is taken up before a turn of it was heard may be gone from the server, which makes
//!   another in its place (`take_up.rs`): it is answered once the server has it open.
//!
//! A phone that has an id from before the last one goes on finding the conversation by it, also
//! once nothing runs it any more ([`FormerIds`]).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::chat::{ChatRef, ChatStarted, StartChat};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::{Instant, timeout, timeout_at};

use super::handle::RunnerStatus;
use super::runners::WorktreeLaunch;
use super::service::{ChatService, Found, Live};
use super::viewers::Viewer;

/// How long an answer waits for the id, from when it was asked for: a phone waits for 30 seconds.
const NAMED_WITHIN: Duration = Duration::from_secs(20);
/// How long the phone's answer waits for one that is let go of; it goes on ending after that.
const ENDS_WITHIN: Duration = Duration::from_secs(5);
/// Former ids remembered.
const FORMER_KEPT: usize = 512;

/// When a request that came just now stops waiting for the id.
pub(super) fn named_by() -> Instant {
    Instant::now() + NAMED_WITHIN
}

fn never_named() -> ApiError {
    ApiError::new(
        ErrorCode::CodexServerFailed,
        "Codex did not name the conversation",
    )
}

/// The ids that conversations which no longer run went by before their last one, each with the
/// one that came after it: those with Codex, and the stand-ins of copies with Claude.
#[derive(Default)]
pub(super) struct FormerIds(VecDeque<(ChatRef, ChatRef)>);

impl FormerIds {
    /// What went by `former` goes by `now`, its last id.
    pub(super) fn keep(&mut self, former: ChatRef, now: ChatRef) {
        // The last id leads nowhere, so that following them always ends.
        self.0
            .retain(|(known, _)| *known != former && *known != now);
        if self.0.len() == FORMER_KEPT {
            self.0.pop_front();
        }
        self.0.push_back((former, now));
    }

    /// The last id of what went by `chat`; none where that is no id of before.
    pub(super) fn last(&self, chat: &ChatRef) -> Option<&ChatRef> {
        let after = |chat: &ChatRef| {
            let kept = self.0.iter().find(|(former, _)| former == chat);
            kept.map(|(_, now)| now)
        };
        let mut last = after(chat)?;
        while let Some(later) = after(last) {
            last = later;
        }
        Some(last)
    }
}

impl Live {
    /// Where it stands once `is_there` holds, or it is over, or `until` came.
    async fn stands(
        &self,
        until: Instant,
        is_there: impl Fn(&RunnerStatus) -> bool,
    ) -> RunnerStatus {
        let mut status = self.runner.status();
        let is_told = |now: &RunnerStatus| now.ended.is_some() || is_there(now);
        let _ = timeout_at(until, status.wait_for(is_told)).await;
        status.borrow().clone()
    }

    /// Where it stands once it goes by its own id.
    pub(super) async fn named(&self, until: Instant) -> RunnerStatus {
        self.stands(until, |now| !self.is_stand_in(&now.chat)).await
    }

    /// Where it stands once its program has it open.
    pub(super) async fn linked(&self, until: Instant) -> RunnerStatus {
        self.stands(until, |now| now.is_linked).await
    }

    /// Where it stands by `until`, for a phone to be answered by the id it has then. Its own may
    /// come at any time after that: lists have to know first that they are to name the other too.
    async fn named_for_phone(&self, until: Instant) -> RunnerStatus {
        let now = self.named(until).await;
        if !self.is_stand_in(&now.chat) {
            return now;
        }
        self.is_stand_in_told.store(true, Ordering::SeqCst);
        self.runner.status().borrow().clone()
    }

    /// The stand-in, once a phone was answered by it.
    pub(super) fn told_stand_in(&self) -> Option<&ChatRef> {
        let is_told = self.is_stand_in_told.load(Ordering::SeqCst);
        self.stand_in.as_ref().filter(|_| is_told)
    }

    /// The id it has by `until`, the stand-in's where it has no other yet; why there is none,
    /// once it ended without one.
    async fn id_by(&self, until: Instant) -> Result<ChatRef, ApiError> {
        let now = self.named_for_phone(until).await;
        if now.ended.is_some() && self.is_stand_in(&now.chat) {
            return Err(self.host.bridge_failure().unwrap_or_else(never_named));
        }
        Ok(now.chat)
    }
}

impl ChatService {
    /// [`Self::start_in_worktree`] for a phone.
    pub(crate) async fn start_for_phone(
        self: &Arc<Self>,
        viewer: &Viewer,
        start: StartChat,
        worktree: Option<WorktreeLaunch>,
    ) -> Result<ChatStarted, ApiError> {
        let until = named_by();
        let (instance, key, images) = (start.instance, start.key.clone(), start.images.clone());
        let started = self.start_in_worktree(viewer, start, worktree).await?;
        let Found::Live(live) = self.find(&started.chat) else {
            return Ok(started);
        };
        if !live.is_stand_in(&started.chat) {
            return Ok(started);
        }
        match live.id_by(until).await {
            Ok(chat) => {
                self.renamed(&live.host.id, &chat);
                let named = ChatStarted {
                    chat,
                    host: started.host.clone(),
                };
                // Sent again, it is answered so too, whether anything runs it by then or not.
                self.change_start(instance, &key, &started, Some(named.clone()))
                    .await;
                Ok(named)
            }
            Err(why) => {
                self.change_start(instance, &key, &started, None).await;
                self.images.put_back(instance, &images);
                self.end_unnamed(&live).await;
                Err(why)
            }
        }
    }

    /// The id a phone's copy `live` is answered with; `takes_place` where its original ends for
    /// it. One with Codex is gone where there is none; one with Claude stays, however it stands.
    pub(super) async fn id_of_copy(
        self: &Arc<Self>,
        live: &Arc<Live>,
        until: Instant,
        takes_place: bool,
    ) -> Result<ChatRef, ApiError> {
        let id = match live.host.provider {
            Provider::Claude => Ok(live.named_for_phone(until).await.chat),
            Provider::Codex => match live.id_by(until).await {
                Ok(chat) if takes_place && live.is_stand_in(&chat) => Err(never_named()),
                id => id,
            },
        };
        match &id {
            // The phone asks for it by that at once, maybe before the monitor heard of it.
            Ok(chat) => self.renamed(&live.host.id, chat),
            Err(_) => self.end_unnamed(live).await,
        }
        id
    }

    /// Ends one nobody will hear of.
    async fn end_unnamed(self: &Arc<Self>, live: &Arc<Live>) {
        tracing::warn!(host = %live.host.id, "let go of a phone's conversation that Codex never named");
        let (service, live) = (Arc::clone(self), Arc::clone(live));
        let ending = tokio::spawn(async move { service.end_and_remove(&live).await });
        let _ = timeout(ENDS_WITHIN, ending).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(session: &str) -> ChatRef {
        ChatRef {
            instance: uuid::Uuid::nil().into(),
            session: session.to_owned(),
        }
    }

    #[test]
    fn an_id_of_before_leads_to_the_last_one() {
        let mut ids = FormerIds::default();
        ids.keep(chat("a"), chat("b"));
        ids.keep(chat("b"), chat("c"));
        for former in ["a", "b"] {
            assert_eq!(ids.last(&chat(former)), Some(&chat("c")), "{former}");
        }
        for other in ["c", "d"] {
            assert_eq!(ids.last(&chat(other)), None, "{other}");
        }
        // Never round and round, whatever is named what.
        ids.keep(chat("c"), chat("a"));
        assert_eq!(ids.last(&chat("b")), Some(&chat("a")));
        assert_eq!(ids.last(&chat("a")), None);
    }

    #[test]
    fn the_oldest_make_room() {
        let mut ids = FormerIds::default();
        for n in 0..=FORMER_KEPT {
            ids.keep(chat(&format!("former {n}")), chat("now"));
        }
        assert_eq!(ids.last(&chat("former 0")), None);
        assert_eq!(ids.last(&chat("former 1")), Some(&chat("now")));
    }
}
