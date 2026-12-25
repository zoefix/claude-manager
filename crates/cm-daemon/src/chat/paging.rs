//! `chat.items`: older items, first from memory (cursors `o…`, the engine's), then from the
//! record, where the engine's `history_boundary` says it goes on: before the oldest message of
//! the person's memory holds whose `user_ref` came (`hb.u-<uuid>`), or before everything when
//! all of the record is older (`hn`, as a conversation taken up starts); not at all when memory
//! holds the whole conversation. The cursor is given whether or not the record can be read
//! now: a conversation with a past never looks like a new one, and its page says what keeps it
//! away. A record page is before one of the record's items (`hb.<item>`) or carries the record's
//! own cursor (`h1.…`). Where memory began mid-turn, the record repeats the end of that turn once.
//! Codex's own history (`codex/past.rs`) goes on by its items alone, for which its ids do.

use std::collections::HashSet;
use std::time::Duration;

use cm_chat::conversation::HistoryBoundary;
use cm_conversations::history::HistoryError;
use cm_model::Provider;
use cm_proto::chat::limits::{MAX_PAGE_ITEMS, SNAPSHOT_ITEMS};
use cm_proto::chat::{
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatRef, ChatSnapshot, ItemBody,
    ViewerRequest,
};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::timeout;

use super::archive::from_history;
use super::handlers::check;
use super::runners::EndedChat;
use super::service::{ChatService, Found, Live, gone};
use super::viewers::Viewer;

/// Pages of memory looked through for its oldest message of the person's.
const MAX_MEMORY_PAGES: usize = 20;
/// How long whoever opens a conversation that is over waits for the past it ended without.
const LAST_LOOK: Duration = Duration::from_secs(8);
const NEWEST: &str = "hn";
pub(super) const BEFORE: &str = "hb.";

/// Where a live or ended conversation's memory is.
pub(super) enum Memory<'a> {
    Live(&'a Live),
    Ended(&'a EndedChat),
}

impl Memory<'_> {
    async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        match self {
            Self::Live(live) => live.runner.items(query).await.map_err(gone),
            Self::Ended(ended) => Ok(ended.items(&query)),
        }
    }

    async fn reference_of(&self, item: &str) -> Option<String> {
        match self {
            Self::Live(live) => live
                .runner
                .reference_of(item.to_owned())
                .await
                .ok()
                .flatten(),
            Self::Ended(ended) => ended.reference_of(item),
        }
    }

    async fn history_boundary(&self) -> Option<HistoryBoundary> {
        match self {
            Self::Live(live) => live.runner.history_boundary().await.ok(),
            Self::Ended(ended) => Some(ended.history_boundary()),
        }
    }

    /// The cursor into the record past what memory gives, when the conversation has a past there.
    async fn record_cursor(&self) -> Option<String> {
        match self.history_boundary().await? {
            HistoryBoundary::None => None,
            HistoryBoundary::Latest => Some(NEWEST.to_owned()),
            HistoryBoundary::Before { reference, .. } => {
                Some(format!("{BEFORE}{}", person(&reference)))
            }
        }
    }
}

fn no_cursor() -> ApiError {
    ApiError::invalid_request("the cursor is no longer good")
}

fn is_person(item: &ChatItem) -> bool {
    matches!(item.body, ItemBody::User { .. })
}

pub(super) fn empty() -> ChatItemsPage {
    ChatItemsPage {
        items: Vec::new(),
        earlier: None,
        kept: None,
    }
}

impl ChatService {
    /// `chat.items`, without what `viewer` is not given.
    pub(crate) async fn items(
        &self,
        viewer: &Viewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        let owned = match viewer.as_plugin() {
            Some(plugin) => {
                let live = self.live(&self.resolve(&query.chat))?;
                super::plugin_chats::check_owner(plugin, &live)?;
                Some((plugin, live))
            }
            None => None,
        };
        let mut page = self.page(query).await?;
        page.redact_for(&viewer.capabilities);
        if let Some((plugin, live)) = owned {
            // What the person typed in the terminal may have come in while the page was read:
            // its takeover is marked before its item, so a page that holds it fails here.
            super::plugin_chats::check_owner(plugin, &live)?;
            super::plugin_chats::cut_page(&mut page);
        }
        Ok(page)
    }

    pub(super) async fn page(&self, mut query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        check(query.validate())?;
        query.chat = self.resolve(&query.chat);
        let limit = query.limit.unwrap_or(MAX_PAGE_ITEMS);
        let chat = query.chat.clone();
        let cursor = query.cursor.clone();
        if cursor.starts_with('o') {
            return match self.find(&chat) {
                Found::Live(live) => memory_page(&Memory::Live(&live), query).await,
                Found::Ended { ended, .. } => memory_page(&Memory::Ended(&ended), query).await,
                Found::Closed => Err(no_cursor()),
            };
        }
        if let Some(item) = cursor.strip_prefix(BEFORE) {
            return self.before(&chat, item.to_owned(), limit).await;
        }
        if cursor == NEWEST {
            let found = match self.find(&chat) {
                Found::Live(live) => oldest_reference(&chat, &Memory::Live(&live)).await,
                Found::Ended { ended, .. } => oldest_reference(&chat, &Memory::Ended(&ended)).await,
                Found::Closed => None,
            };
            return match found {
                Some(reference) => self.before(&chat, person(&reference), limit).await,
                None => self.recorded(&chat, None, limit).await,
            };
        }
        let own = self.recorded(&chat, Some(cursor.clone()), limit).await;
        // Given before a fork had a record of its own, the cursor is good in the other's.
        let origin = match &own {
            Err(error) if error.code == ErrorCode::InvalidRequest => self.origin_of(&chat),
            _ => None,
        };
        match origin {
            Some(origin) => self.recorded(&origin, Some(cursor), limit).await.or(own),
            None => own,
        }
    }

    /// The page of the record of `chat` its own `cursor` leads to; without one, the newest.
    async fn recorded(
        &self,
        chat: &ChatRef,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ChatItemsPage, ApiError> {
        match (self.whose(chat, &self.find(chat)).await, cursor) {
            (Provider::Codex, None) => self.codex_page(chat, None, Some(limit)).await,
            (Provider::Codex, Some(_)) => Err(no_cursor()),
            (Provider::Claude, cursor) => {
                self.with_history(chat, move |history| {
                    history
                        .page(cursor.as_deref(), Some(limit))
                        .map_err(|error| from_history(&error))
                })
                .await
            }
        }
    }

    /// A snapshot that holds all of memory leads into the record too.
    pub(super) async fn lead_into_record(&self, live: &Live, opened: &mut ChatOpened) {
        let ChatOpened::Snapshot(snapshot) = opened else {
            return;
        };
        if snapshot.earlier.is_some() {
            return;
        }
        snapshot.earlier = Memory::Live(live).record_cursor().await;
        let is_past_missed =
            !snapshot.status.is_live && snapshot.earlier.as_deref() == Some(NEWEST);
        match live.host.provider {
            Provider::Codex if is_past_missed => self.give_past(snapshot).await,
            Provider::Codex | Provider::Claude => {}
        }
    }

    /// A conversation with Codex that ended before its past came, as while it was linked again,
    /// has the newest of it in its snapshot: a viewer whose conversation is over asks for no more
    /// of it, and what it showed until then would be gone. Without it the snapshot stays as it is.
    pub(super) async fn give_past(&self, snapshot: &mut ChatSnapshot) {
        let room = SNAPSHOT_ITEMS.saturating_sub(snapshot.items.len()).max(1);
        let limit = u32::try_from(room).ok();
        let past = self.codex_last_page(&snapshot.chat, limit);
        let Ok(Ok(past)) = timeout(LAST_LOOK, past).await else {
            return;
        };
        let known: HashSet<String> = past.items.iter().map(|item| item.id.clone()).collect();
        let own = std::mem::replace(&mut snapshot.items, past.items);
        let own = own.into_iter().filter(|item| !known.contains(&item.id));
        snapshot.items.extend(own);
        // Nothing follows its end: no number of memory's own is met again.
        for (item, order) in snapshot.items.iter_mut().zip(0..) {
            item.order = order;
        }
        snapshot.earlier = past.earlier;
        snapshot.kept = past.kept;
    }

    /// The record's items before its item `id`, newest first back from it.
    async fn before(
        &self,
        chat: &ChatRef,
        id: String,
        limit: u32,
    ) -> Result<ChatItemsPage, ApiError> {
        if self.whose(chat, &self.find(chat)).await == Provider::Codex {
            return self.codex_page(chat, Some(id), Some(limit)).await;
        }
        self.with_history(chat, move |history| {
            match history.page_before(&id, Some(limit)) {
                Err(HistoryError::NoItem) => Ok(empty()),
                page => page.map_err(|error| from_history(&error)),
            }
        })
        .await
    }
}

async fn memory_page(
    memory: &Memory<'_>,
    query: ChatItemsQuery,
) -> Result<ChatItemsPage, ApiError> {
    let mut page = memory.items(query).await?;
    if page.earlier.is_none() {
        page.earlier = memory.record_cursor().await;
    }
    Ok(page)
}

/// The record's item for the person's message whose `uuid` is `reference`.
fn person(reference: &str) -> String {
    format!("u-{reference}")
}

/// The `uuid` of the oldest message of the person's that memory holds.
async fn oldest_reference(chat: &ChatRef, memory: &Memory<'_>) -> Option<String> {
    let mut cursor = format!("o{}", u64::MAX);
    let mut oldest = None;
    for _ in 0..MAX_MEMORY_PAGES {
        let query = ChatItemsQuery {
            chat: chat.clone(),
            cursor: cursor.clone(),
            limit: None,
        };
        let page = memory.items(query).await.ok()?;
        if let Some(item) = page.items.iter().find(|item| is_person(item)) {
            oldest = Some(item.id.clone());
        }
        match page.earlier {
            Some(earlier) if earlier.starts_with('o') => cursor = earlier,
            _ => break,
        }
    }
    memory.reference_of(&oldest?).await
}
