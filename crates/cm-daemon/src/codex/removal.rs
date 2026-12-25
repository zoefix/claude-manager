//! Deletes an account's conversations with Codex, there and here. One that others were forked
//! from Codex keeps for as long as they are there, since they have their past from it: it goes
//! into Codex's archive then, which takes it off the list, and is deleted with the last that
//! needs it. Until then the person may have it back. What reviews in it left goes when it does.

use std::sync::Arc;

use cm_chat::codex::{CodexRefusal, is_needed_by_forks};
use cm_proto::ApiError;
use serde_json::{Value, json};

use super::line::{Line, refused};
use super::link::{Link, Unanswered, no_relay};
use super::reviews::Reviews;
use super::threads::Which;
use crate::errors::internal;

/// What became of a conversation the person deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Removed {
    /// It is gone for good.
    Gone { was_there: bool },
    /// Others that were forked from it need it still.
    KeptForForks,
}

/// What Codex made of being told to delete one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deleted {
    Now,
    /// It did not have it any more.
    Before,
    /// Others need it.
    NotYet,
}

impl Line {
    /// Whether a turn of `thread` goes on, one that a terminal began too.
    pub(super) async fn is_at_work(&self, thread: &str) -> Result<bool, ApiError> {
        self.lease();
        let link = self.link().await?;
        match link.ask("thread/read", of(thread)).await {
            Ok(read) => Ok(read["thread"]["status"]["type"] == "active"),
            Err(why) if is_missing(&why) => Ok(false),
            Err(why) => Err(failed(why)),
        }
    }

    /// Deletes `thread`, whatever goes on in it; where others need it, it is taken off the list
    /// at once and goes later.
    pub(super) async fn delete_thread(&self, thread: &str) -> Result<Removed, ApiError> {
        self.lease();
        let _alone = self.list_alone().await;
        let link = self.link().await?;
        let mut reviews = Reviews::new(self.id);
        let deleted = delete(&link, thread, &mut reviews).await?;
        if deleted == Deleted::NotYet {
            self.put_away(&link, thread).await?;
            return Ok(Removed::KeptForForks);
        }
        let was_known = self.forget_thread(thread).await?;
        // It may have been the last that needed another.
        self.delete_waiting(&link, &mut reviews).await;
        Ok(Removed::Gone {
            was_there: was_known || deleted == Deleted::Now,
        })
    }

    async fn put_away(&self, link: &Link, thread: &str) -> Result<(), ApiError> {
        match link.ask("thread/archive", of(thread)).await {
            Ok(_) => {}
            // Codex has it, so it is there already.
            Err(why) if is_missing(&why) => {}
            Err(why) => return Err(failed(why)),
        }
        // One that was never listed would not be known to wait.
        self.take_in(link, &Which::one(thread)).await;
        let daemon = self.daemon()?;
        let (id, one) = (self.id, thread.to_owned());
        daemon
            .store
            .call(move |store| store.want_codex_thread_deleted(id, &one))
            .await?;
        crate::conversations::index_changed(&daemon, id);
        Ok(())
    }

    /// Deletes those that waited for others to go, as far as nothing needs them any more. Whoever
    /// asks has the list for themselves ([`Line::list_alone`]).
    pub(super) async fn delete_waiting(&self, link: &Link, reviews: &mut Reviews) {
        let mut waiting = self.waiting().await;
        if waiting.is_empty() {
            return;
        }
        // One that somebody brought back in a terminal is not to go any more.
        if self.take_in(link, &Which::these(waiting)).await.is_none() {
            return;
        }
        loop {
            waiting = self.waiting().await;
            let mut has_gone = false;
            for thread in &waiting {
                match delete(link, thread, reviews).await {
                    Ok(Deleted::NotYet) => {}
                    Ok(Deleted::Now | Deleted::Before) => {
                        if self.forget_thread(thread).await.is_err() {
                            return;
                        }
                        has_gone = true;
                    }
                    Err(_) => return,
                }
            }
            if !has_gone {
                return;
            }
            tracing::info!(instance = %self.id, "deleted conversations with Codex that nothing needs any more");
        }
    }

    /// Those that wait, the last begun first: it may be a fork of another.
    async fn waiting(&self) -> Vec<String> {
        let (id, Ok(daemon)) = (self.id, self.daemon()) else {
            return Vec::new();
        };
        let waiting = daemon
            .store
            .call(move |store| store.codex_threads_to_delete(id))
            .await;
        waiting.unwrap_or_default()
    }

    /// Codex does not have `thread` any more, for good: nothing here is about it from now on.
    /// Whether anything was.
    pub(super) async fn forget_thread(&self, thread: &str) -> Result<bool, ApiError> {
        let (copies, gone) = (Arc::clone(self.copies()), thread.to_owned());
        tokio::task::spawn_blocking(move || copies.delete(&gone))
            .await
            .map_err(|error| internal("deleting a kept conversation stopped", &error))?;
        let daemon = self.daemon()?;
        crate::conversations::forget_codex(&daemon, self.id, thread).await
    }

    /// Brings `thread` back from Codex's archive into the list, and it is not to be deleted any
    /// more. Nothing for one that is not in there.
    pub(super) async fn bring_back(&self, thread: &str) -> Result<(), ApiError> {
        self.lease();
        let _alone = self.list_alone().await;
        let link = self.link().await?;
        let daemon = self.daemon()?;
        let (id, one) = (self.id, thread.to_owned());
        daemon
            .store
            .call(move |store| store.keep_codex_thread(id, &one))
            .await?;
        drop(daemon);
        match link.ask("thread/unarchive", of(thread)).await {
            Ok(_) => {}
            // Whoever opens it next hears whether Codex has it at all.
            Err(why) if is_missing(&why) => {}
            Err(why) => return Err(failed(why)),
        }
        self.take_in(&link, &Which::one(thread)).await;
        Ok(())
    }
}

/// With what reviews in it left, once it is gone itself.
async fn delete(link: &Link, thread: &str, reviews: &mut Reviews) -> Result<Deleted, ApiError> {
    let deleted = match link.ask("thread/delete", of(thread)).await {
        Ok(_) => Deleted::Now,
        Err(Unanswered::Refused(error)) if is_needed_by_forks(&error) => {
            return Ok(Deleted::NotYet);
        }
        Err(why) if is_missing(&why) => Deleted::Before,
        Err(why) => return Err(failed(why)),
    };
    reviews.delete_of(link, thread).await;
    Ok(deleted)
}

pub(super) fn of(thread: &str) -> Value {
    json!({ "threadId": thread })
}

pub(super) fn is_missing(why: &Unanswered) -> bool {
    matches!(why, Unanswered::Refused(error) if CodexRefusal::of(error) == CodexRefusal::Missing)
}

fn failed(why: Unanswered) -> ApiError {
    match why {
        Unanswered::Refused(error) => refused(&error),
        Unanswered::Gone => no_relay("no answer"),
    }
}
