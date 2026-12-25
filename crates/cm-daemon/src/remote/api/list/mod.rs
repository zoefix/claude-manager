//! The remote methods of an account's list (remote.md, 對話列表): its pages, more of a project,
//! a path to copy, its stream, and what a phone changes in it ([`act`]). The dispatcher checked
//! the phone's switches against the request; each is checked again as they are when its work
//! runs, and every change is recorded.

mod act;
mod home;

use std::sync::{Arc, Mutex, PoisonError};

use cm_remote::Message;
use cm_remote::api::{
    AccountList, ApiError, ApiRequest, ApiResponse, GetList, ListChange, ListChanges, ListPath,
    ListPathQuery, ListRowsQuery, Method, Missing, Streams, WatchList, limits,
};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;

use super::session::{Session, allowed_now};
use super::work::Job;
use crate::remote::list::build::Built;
use crate::remote::list::feed::{FeedKey, ListBatch, ListFeeds, Watching};
use crate::remote::list::pages::{self, Item};
use crate::remote::service::Answer;

/// What a session holds of a list.
#[derive(Default)]
pub(crate) struct ListSession {
    watching: Option<Watching>,
    /// The watched list's batches, as a task of the session's hears them.
    heard: Option<Heard>,
    pages: Arc<Mutex<Pages>>,
    /// The phone fell behind: `reload` goes out once it caught up.
    owes_reload: bool,
}

struct Heard {
    /// The list watched now: batches of any other are left.
    key: Arc<Mutex<Option<FeedKey>>>,
    receiver: mpsc::UnboundedReceiver<Option<Arc<ListBatch>>>,
    task: AbortHandle,
}

impl Drop for Heard {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Follows every list's batches, keeping those of the one `key` names and waking the session;
/// `None` when some were missed.
fn hear(
    feeds: &ListFeeds,
    key: Arc<Mutex<Option<FeedKey>>>,
    work: &mut super::work::Work,
    wake: crate::remote::service::Wake,
) -> (mpsc::UnboundedReceiver<Option<Arc<ListBatch>>>, AbortHandle) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let mut batches = feeds.subscribe();
    let task = work.spawn(async move {
        loop {
            let heard = match batches.recv().await {
                Ok(batch) => {
                    let watched = *key.lock().unwrap_or_else(PoisonError::into_inner);
                    if watched != Some(batch.key) {
                        continue;
                    }
                    Some(batch)
                }
                Err(broadcast::error::RecvError::Lagged(_)) => None,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if sender.send(heard).is_err() {
                return;
            }
            wake.wake();
        }
    });
    (receiver, task)
}

/// The pages of the last `list.get` not read yet.
#[derive(Default)]
struct Pages {
    number: u64,
    left: Option<Left>,
}

struct Left {
    key: FeedKey,
    built: Arc<Built>,
    items: Vec<Item>,
    at: usize,
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

impl Pages {
    fn cursor(&self, at: usize) -> String {
        format!("l{}-{at}", self.number)
    }

    /// The page at `left`'s place, and the cursor of the next.
    fn take(&mut self, mut left: Left) -> AccountList {
        let (mut page, next) = pages::page(&left.built, &left.items, left.at);
        match next {
            Some(at) => {
                page.next = Some(self.cursor(at));
                left.at = at;
                self.left = Some(left);
            }
            None => self.left = None,
        }
        page
    }

    fn begin(&mut self, key: FeedKey, built: Arc<Built>, rows: u32) -> AccountList {
        self.number = self.number.wrapping_add(1);
        let items = pages::items(&built, rows);
        self.take(Left {
            key,
            built,
            items,
            at: 0,
        })
    }

    fn after(&mut self, key: FeedKey, cursor: &str) -> Result<AccountList, ApiError> {
        let Some(left) = self.left.take() else {
            return Err(invalid("after"));
        };
        if left.key != key || cursor != self.cursor(left.at) {
            self.left = Some(left);
            return Err(invalid("after"));
        }
        Ok(self.take(left))
    }
}

impl Session {
    pub(super) fn list_key(&self, account: cm_chat_proto::InstanceId, background: bool) -> FeedKey {
        FeedKey {
            account,
            background,
            language: self.shared.language(self.phone),
        }
    }

    /// Refuses an account the computer does not have, or one this phone does not hear of.
    pub(super) fn check_account(&self, account: cm_chat_proto::InstanceId) -> Result<(), ApiError> {
        if self.shared.machine.has_account(account) == Some(false) {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        self.ears().check(account)
    }

    pub(super) fn serve_list(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        match request {
            ApiRequest::GetList(get) => self.serve_get_list(get),
            ApiRequest::ListRows(query) => self.serve_list_rows(query),
            ApiRequest::ListPath(query) => self.serve_list_path(query),
            request => self.serve_list_act(request),
        }
    }

    fn serve_get_list(&mut self, get: GetList) -> Result<ApiResponse, ApiError> {
        self.check_account(get.account)?;
        let key = self.list_key(get.account, get.background);
        let pages = Arc::clone(&self.list.pages);
        if let Some(cursor) = get.after {
            let page = pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .after(key, &cursor)?;
            return Ok(ApiResponse::GetList(page));
        }
        let feeds = Arc::clone(&self.shared.lists);
        let allowed = Arc::clone(&self.allowed);
        let rows = get.rows.unwrap_or(limits::LIST_FIRST_ROWS);
        self.later(Job::Free(Box::pin(async move {
            let needed = Method::GetList.capabilities();
            allowed_now(&allowed).require(needed)?;
            let built = feeds
                .fresh(key)
                .await
                .map_err(|error| act::to_phone(&error))?;
            allowed_now(&allowed).require(needed)?;
            let page = pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .begin(key, built, rows);
            Ok(Answer::ready(ApiResponse::GetList(page)))
        })))
    }

    fn serve_list_rows(&mut self, query: ListRowsQuery) -> Result<ApiResponse, ApiError> {
        self.check_account(query.account)?;
        let key = self.list_key(query.account, query.background);
        let feeds = Arc::clone(&self.shared.lists);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            let needed = Method::ListRows.capabilities();
            allowed_now(&allowed).require(needed)?;
            let built = feeds
                .holding(key, |built| built.project(&query.project).is_some())
                .await
                .map_err(|error| act::to_phone(&error))?;
            if built.project(&query.project).is_none() {
                return Err(ApiError::NotFound {
                    what: Missing::Project,
                });
            }
            let limit = query.limit.unwrap_or(limits::LIST_ROWS_PAGE);
            let rows = pages::rows(&built, &query.project, query.offset, limit);
            Ok(Answer::ready(ApiResponse::ListRows(rows)))
        })))
    }

    fn serve_list_path(&mut self, query: ListPathQuery) -> Result<ApiResponse, ApiError> {
        self.check_account(query.account)?;
        // Every project and conversation is in the list with the background ones.
        let key = self.list_key(query.account, true);
        let feeds = Arc::clone(&self.shared.lists);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            let needed = Method::ListPath.capabilities();
            allowed_now(&allowed).require(needed)?;
            let holds = |built: &Built| match (&query.project, &query.session) {
                (Some(project), _) => built.project_paths.contains_key(project),
                (None, Some(session)) => built.cwds.contains_key(session),
                (None, None) => true,
            };
            let built = feeds
                .holding(key, holds)
                .await
                .map_err(|error| act::to_phone(&error))?;
            let path = match (&query.project, &query.session) {
                (Some(project), _) => {
                    built.project_paths.get(project).ok_or(ApiError::NotFound {
                        what: Missing::Project,
                    })?
                }
                (None, Some(session)) => built.cwds.get(session).ok_or(ApiError::NotFound {
                    what: Missing::Conversation,
                })?,
                (None, None) => return Err(invalid("project")),
            };
            let path = home::shown_path(path, &feeds.lists().home());
            Ok(Answer::ready(ApiResponse::ListPath(ListPath { path })))
        })))
    }

    pub(super) fn serve_watch_list(&mut self, request: &WatchList) -> Result<(), ApiError> {
        self.check_account(request.account)?;
        let key = self.list_key(request.account, request.background);
        let feeds = Arc::clone(&self.shared.lists);
        if self.list.heard.is_none() {
            let watched = Arc::new(Mutex::new(None));
            let (receiver, task) = hear(
                &feeds,
                Arc::clone(&watched),
                &mut self.work,
                self.wake.clone(),
            );
            self.list.heard = Some(Heard {
                key: watched,
                receiver,
                task,
            });
        }
        if let Some(heard) = &self.list.heard {
            *heard.key.lock().unwrap_or_else(PoisonError::into_inner) = Some(key);
        }
        if self.list.watching.as_ref().map(Watching::key) != Some(key) {
            self.list.watching = Some(feeds.watch(key));
        }
        self.list.owes_reload = false;
        Ok(())
    }

    pub(super) fn serve_unwatch_list(&mut self) {
        self.list = ListSession {
            pages: Arc::clone(&self.list.pages),
            ..ListSession::default()
        };
    }

    /// What changed in the list the phone watches, as it goes out; `reload` instead while it
    /// lags, and once it caught up.
    pub(super) fn take_list_events(
        &mut self,
        streams: &mut Streams,
        queued_bytes: usize,
    ) -> Vec<Message> {
        // The dispatcher closed it, as without the switch to view.
        if !streams.is_watching_list() {
            if self.list.watching.is_some() {
                self.serve_unwatch_list();
            }
            return Vec::new();
        }
        let Some(key) = self.list.watching.as_ref().map(Watching::key) else {
            return Vec::new();
        };
        let Some(heard) = &mut self.list.heard else {
            return Vec::new();
        };
        let mut said = Vec::new();
        let mut new_rows = 0;
        while let Ok(batch) = heard.receiver.try_recv() {
            match batch {
                Some(batch) if batch.key == key => {
                    new_rows += batch.new_rows;
                    said.push(batch.changes.clone());
                }
                Some(_) => {}
                None => self.list.owes_reload = true,
            }
        }
        if queued_bytes > limits::MAX_LAG_BYTES {
            if !said.is_empty() && !self.list.owes_reload {
                tracing::info!(account = %key.account, queued_bytes, "held a list's changes back while a phone catches up");
            }
            self.list.owes_reload |= !said.is_empty();
            return Vec::new();
        }
        if self.list.owes_reload {
            self.list.owes_reload = false;
            said = vec![ListChanges {
                account: key.account,
                background: key.background,
                revision: said.last().map_or(0, |last| last.revision),
                changes: vec![ListChange::Reload],
            }];
        }
        let mut messages = Vec::new();
        let changes: usize = said.iter().map(|batch| batch.changes.len()).sum();
        let is_reload = said.iter().any(|batch| {
            batch
                .changes
                .iter()
                .any(|change| matches!(change, ListChange::Reload))
        });
        for changes in &said {
            match streams.list_event(changes) {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "a change of a list did not fit"),
            }
        }
        if !messages.is_empty() {
            tracing::info!(
                account = %key.account,
                batches = messages.len(),
                changes,
                new_rows,
                is_reload,
                "told a phone what changed in a list"
            );
        }
        messages
    }
}
