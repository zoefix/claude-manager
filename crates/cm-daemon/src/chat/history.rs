//! A conversation's record as viewers read it (stage2.md, 列表與歷史): one that is not live opens
//! as a snapshot of its record's newest page (`isLive: false`, and `cannotSend` says whether it
//! runs elsewhere or nowhere), and its long texts and images
//! are read from the record too, as are a live one's once memory no longer has them: a
//! person's message and a tool's output by their ids, a reply and thinking by what memory knew
//! of them (`cm_chat::conversation::LetGo`). Reading a record blocks, so it runs off the async
//! threads; the last few indexed records are kept a while, within a bound on what they take. A
//! record only in the account's Linux is read there (`linux_record.rs`): it cannot be while the
//! account is stopped (`instance_not_running`) or its Linux does not answer
//! (`guest_unreachable`). A fork has no record until something is said in it, and is read from
//! the one it was made from till then. The past of a conversation with Codex is on its own
//! server (`codex/past.rs`), and is kept a while beside the records.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::conversation::{ItemText, LetGo, text_page};
use cm_conversations::history::History;
use cm_model::Provider;
use cm_proto::chat::limits::IMAGE_CHUNK_BYTES;
use cm_proto::chat::{
    CannotSend, Capability, ChatImageChunk, ChatImageQuery, ChatItem, ChatOpened, ChatRef,
    ChatSnapshot, ChatStatus, ConversationState, ItemBody, ItemTextPage, ItemTextQuery, OpenChat,
    ViewerRequest,
};
use cm_proto::{ApiError, ErrorCode};
use tokio::sync::OwnedMutexGuard;
use tokio::time::Instant;

use super::archive::{Location, from_history, model_id};
use super::codex;
use super::handlers::check;
use super::queue;
use super::service::{ChatService, Found, Watch, unknown_chat};
use super::viewers::{Viewer, Watching};

const KEPT_HISTORIES: usize = 4;
/// What the kept indexes may take together; one larger than this is not kept.
const MAX_KEPT_HISTORY_BYTES: usize = 32 * 1024 * 1024;
const HISTORY_KEPT_FOR: Duration = Duration::from_secs(5 * 60);
/// How long a read lets another of the same record go first, to go on with the index it made.
const TURN_WAIT: Duration = Duration::from_secs(5);
/// Conversations the log was told of whose record could not be read.
const MAX_UNREAD: usize = 256;
/// The epoch of a snapshot read from a record: there is no log to follow.
pub(super) const RECORD_EPOCH: &str = "record";

/// A past that was read, by whom its conversation is with.
pub(super) enum Read {
    Claude(Box<History>),
    Codex(Box<codex::Held>),
}

impl Read {
    fn provider(&self) -> Provider {
        match self {
            Self::Claude(_) => Provider::Claude,
            Self::Codex(_) => Provider::Codex,
        }
    }

    fn approx_bytes(&self) -> usize {
        match self {
            Self::Claude(history) => history.approx_bytes(),
            Self::Codex(held) => held.approx_bytes(),
        }
    }

    /// Whether what it holds is to go in time, read again or not: a record in the account's Linux
    /// is held on this computer's disk, and Codex's in memory.
    fn is_borrowed(&self) -> bool {
        match self {
            Self::Claude(history) => history.is_in_linux(),
            Self::Codex(_) => true,
        }
    }
}

struct Kept {
    chat: ChatRef,
    read: Read,
    bytes: usize,
    at: Instant,
}

/// The last few records read, indexed.
#[derive(Default)]
pub(crate) struct Histories {
    kept: Arc<Mutex<Vec<Kept>>>,
    /// Records read now, each by one at a time: the pictures of a page are all asked for at once.
    turns: Mutex<HashMap<ChatRef, Weak<tokio::sync::Mutex<()>>>>,
    /// Why records could not be read, as the log was told.
    unread: Mutex<HashMap<ChatRef, ErrorCode>>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Those kept, but for the ones not read for a while.
fn current(kept: &Mutex<Vec<Kept>>) -> MutexGuard<'_, Vec<Kept>> {
    let mut kept = lock(kept);
    kept.retain(|kept| kept.at.elapsed() < HISTORY_KEPT_FOR);
    kept
}

impl Histories {
    pub(super) fn take(&self, chat: &ChatRef) -> Option<Read> {
        let mut kept = current(&self.kept);
        let at = kept.iter().position(|kept| &kept.chat == chat)?;
        Some(kept.remove(at).read)
    }

    /// Whom `chat` is with, where its past was read a while ago.
    pub(super) fn provider_of(&self, chat: &ChatRef) -> Option<Provider> {
        let kept = current(&self.kept);
        let kept = kept.iter().find(|kept| &kept.chat == chat);
        kept.map(|kept| kept.read.provider())
    }

    /// Waits for those who read the past of `chat` already. One that takes long, as while the
    /// account's Linux does not answer, is not waited out.
    pub(super) async fn my_turn(&self, chat: &ChatRef) -> Option<OwnedMutexGuard<()>> {
        let turn = self.turn(chat).lock_owned();
        tokio::time::timeout(TURN_WAIT, turn).await.ok()
    }

    /// What a read of the record of `chat` holds while it reads.
    fn turn(&self, chat: &ChatRef) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = lock(&self.turns);
        turns.retain(|_, turn| turn.strong_count() > 0);
        if let Some(turn) = turns.get(chat).and_then(Weak::upgrade) {
            return turn;
        }
        let turn = Arc::default();
        turns.insert(chat.clone(), Arc::downgrade(&turn));
        turn
    }

    /// Tells the log why the record of `chat` could not be read: once, until the reason is
    /// another or it is read, as whoever shows the conversation asks again by itself.
    pub(super) fn heard(&self, chat: &ChatRef, error: Option<&ApiError>) {
        let mut unread = lock(&self.unread);
        let Some(error) = error else {
            unread.remove(chat);
            return;
        };
        let is_of_record = match error.code {
            ErrorCode::NotFound => error.param("what") == Some("conversation"),
            ErrorCode::InvalidRequest => false,
            _ => true,
        };
        if !is_of_record || unread.get(chat) == Some(&error.code) {
            return;
        }
        if unread.len() >= MAX_UNREAD {
            unread.clear();
        }
        unread.insert(chat.clone(), error.code);
        tracing::warn!(instance = %chat.instance, code = %error.code, reason = %error.message, "a conversation's record could not be read");
    }

    pub(super) fn put(&self, chat: ChatRef, read: Read) {
        let bytes = read.approx_bytes();
        if bytes > MAX_KEPT_HISTORY_BYTES {
            return;
        }
        if read.is_borrowed() {
            let held = Arc::downgrade(&self.kept);
            tokio::spawn(async move {
                tokio::time::sleep(HISTORY_KEPT_FOR).await;
                if let Some(held) = held.upgrade() {
                    drop(current(&held));
                }
            });
        }
        let mut kept = lock(&self.kept);
        kept.retain(|kept| kept.chat != chat);
        while kept.len() >= KEPT_HISTORIES
            || kept.iter().map(|kept| kept.bytes).sum::<usize>() + bytes > MAX_KEPT_HISTORY_BYTES
        {
            kept.remove(0);
        }
        kept.push(Kept {
            chat,
            read,
            bytes,
            at: Instant::now(),
        });
    }
}

/// `chat.open` of a conversation that is not live: its record's newest page.
pub(super) async fn open(
    service: &Arc<ChatService>,
    viewer: Viewer,
    request: &OpenChat,
) -> Result<Watch, ApiError> {
    let chat = request.chat.clone();
    let snapshot = match service.whose(&chat, &Found::Closed).await {
        Provider::Claude => recorded(service, &viewer, &chat).await?,
        Provider::Codex => service.codex_snapshot(&chat).await?,
    };
    let (outbox, pushes) = queue::outbox();
    let watching = Watching::new(&service.watchers, chat, None, viewer.kind());
    let hold = outbox.clone();
    tokio::spawn(async move {
        let _watching = watching;
        outbox.closed().await;
    });
    Ok(Watch::new(
        &viewer,
        ChatOpened::Snapshot(Box::new(snapshot)),
        pushes,
        Some(hold),
    ))
}

/// The newest page of Claude Code's record of `chat`, and whether it is in use elsewhere.
async fn recorded(
    service: &ChatService,
    viewer: &Viewer,
    chat: &ChatRef,
) -> Result<ChatSnapshot, ApiError> {
    let mut snapshot = service
        .with_history(chat, {
            let chat = chat.clone();
            move |history| {
                let page = history
                    .page(None, None)
                    .map_err(|error| from_history(&error))?;
                Ok(ChatSnapshot {
                    chat,
                    provider: cm_proto::chat::Provider::Claude,
                    epoch: RECORD_EPOCH.to_owned(),
                    next: 1,
                    title: history.title().unwrap_or_default(),
                    cwd: history.cwd().unwrap_or_default().to_owned(),
                    status: ChatStatus {
                        state: ConversationState::Finished,
                        need: None,
                        is_live: false,
                        turn_started_at: None,
                        turn_tokens: 0,
                        cannot_send: None,
                        cannot_resume: None,
                        is_unseen: false,
                        engine_block: None,
                        cannot_start: None,
                        codex_block: None,
                    },
                    controls: cm_proto::chat::ChatControls::default(),
                    queue: Vec::new(),
                    items: page.items,
                    earlier: page.earlier,
                    kept: None,
                })
            }
        })
        .await?;
    // Nothing goes in from here: it runs elsewhere (only there can anyone send to it), or
    // nowhere until it is taken up again. A phone is told the account it runs under.
    match service.held_elsewhere(chat).await {
        Some(held) => {
            snapshot.status.cannot_send = Some(CannotSend::InUse);
            if let Some(account) = held.account.filter(|_| !viewer.is_desktop()) {
                snapshot.chat.instance = account;
            }
        }
        None => snapshot.status.cannot_send = Some(CannotSend::NotRunning),
    }
    Ok(snapshot)
}

/// Says in `error` which account it is whose Linux has to run, or to answer.
pub(super) fn of_account(account: impl std::fmt::Display, error: ApiError) -> ApiError {
    match error.code {
        ErrorCode::InstanceNotRunning | ErrorCode::GuestUnreachable => {
            error.with_param("account", account)
        }
        _ => error,
    }
}

/// Runs `read` on a thread that may block.
pub(super) async fn off_the_threads<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|error| crate::errors::internal("reading a conversation stopped", &error))?
}

impl ChatService {
    /// Runs `read` on the indexed record of `chat`, off the async threads.
    pub(super) async fn with_history<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        read: impl FnOnce(&mut History) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let answer = self.read_record(chat, read).await;
        self.history.heard(chat, answer.as_ref().err());
        answer.map_err(|error| of_account(chat.instance, error))
    }

    async fn read_record<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        read: impl FnOnce(&mut History) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let _turn = self.history.my_turn(chat).await;
        let (chat, mut history) = self.record(chat).await?;
        let (history, answer) = off_the_threads(move || {
            let answer = read(&mut history);
            Ok((history, answer))
        })
        .await?;
        self.history.put(chat, Read::Claude(history));
        answer
    }

    /// The indexed record that holds the past of `chat`, and whose it is: a fork's own, or the
    /// one it was made from while it has none.
    async fn record(&self, chat: &ChatRef) -> Result<(ChatRef, Box<History>), ApiError> {
        let error = match self.record_of(chat).await {
            Ok(history) => return Ok((chat.clone(), history)),
            Err(error) => error,
        };
        let origin = self
            .origin_of(chat)
            .filter(|_| error.code == ErrorCode::NotFound);
        let Some(origin) = origin else {
            return Err(error);
        };
        let history = self.record_of(&origin).await?;
        Ok((origin, history))
    }

    async fn record_of(&self, chat: &ChatRef) -> Result<Box<History>, ApiError> {
        let archive = &self.surroundings.archive;
        let in_linux = archive.is_in_linux(model_id(chat.instance));
        if let Some(Read::Claude(history)) = self.history.take(chat)
            && in_linux.is_none_or(|in_linux| in_linux == history.is_in_linux())
        {
            return Ok(history);
        }
        let location = archive.locate(chat).await?;
        let session = chat.session.clone();
        off_the_threads(move || {
            let opened = match location {
                Location::Here(storage) => History::open(storage),
                Location::Linux(ask) => History::open_in_linux(&session, ask),
                Location::Nowhere => return Err(unknown_chat()),
            };
            opened.map(Box::new).map_err(|error| from_history(&error))
        })
        .await
    }

    /// The conversation the live fork `chat` was made from.
    pub(super) fn origin_of(&self, chat: &ChatRef) -> Option<ChatRef> {
        let Found::Live(live) = self.find(chat) else {
            return None;
        };
        let session = live.runner.status().borrow().origin.clone()?;
        Some(ChatRef {
            instance: chat.instance,
            session,
        })
    }

    /// `chat.itemText`: memory first, then the record. A viewer without `terminal` gets only
    /// the texts it may (`ItemBody::is_text_for`): the person's and Claude's words and what a
    /// card asks, and with `fullItems` thinking and a tool's output. Once memory let an item's
    /// whole text go, the record has it: a reply's or
    /// thinking's where memory's print of it knows it again, word for word, any other's under
    /// an id of its own (`record_id`). A text the record does not hold so is `not_found` with
    /// `what: text`, `reason: notInRecord`; an item there never was, `what: item`. Codex's own
    /// server has every item under the id it has in memory.
    pub(crate) async fn item_text(
        &self,
        viewer: &Viewer,
        mut query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        check(query.validate())?;
        query.chat = self.resolve(&query.chat);
        let granted = &viewer.capabilities;
        let found = self.find(&query.chat);
        let held = held_in(&found, &query.item).await;
        if let Some(plugin) = viewer.as_plugin() {
            let Found::Live(live) = &found else {
                return Err(super::plugin_chats::not_its_own());
            };
            super::plugin_chats::check_owner(plugin, live)?;
            if !held
                .as_ref()
                .is_some_and(|item| super::plugin_chats::is_text_for_plugin(&item.body))
            {
                return Err(no_text());
            }
        }
        let provider = self.whose(&query.chat, &found).await;
        let Some(item) = held else {
            return match provider {
                Provider::Codex => self.codex_text(query, None, granted).await,
                Provider::Claude if is_record_text_for(&query.item, granted) => {
                    self.recorded_text(query).await
                }
                Provider::Claude => Err(no_text()),
            };
        };
        if !item.body.is_text_for(granted) {
            return Err(no_text());
        }
        let from_memory = match &found {
            Found::Live(live) => live.runner.item_text(query.clone()).await.ok().flatten(),
            Found::Ended { ended, .. } => ended.item_text(&query),
            Found::Closed => None,
        };
        let let_go = match from_memory {
            Some(ItemText::Page(page)) => return Ok(page),
            Some(ItemText::InRecord(let_go)) => Some(let_go),
            None => None,
        };
        match (provider, let_go) {
            (Provider::Codex, let_go) => {
                let near = let_go.and_then(|let_go| let_go.after);
                self.codex_text(query, near, granted).await
            }
            (Provider::Claude, Some(let_go)) => {
                // The record of the conversation that holds it, whichever of its names was asked.
                let own = match &found {
                    Found::Live(live) => live.chat(),
                    Found::Ended { ended, .. } => ended.chat().clone(),
                    Found::Closed => query.chat.clone(),
                };
                self.let_go_text(own, query, let_go).await
            }
            (Provider::Claude, None) => {
                query.item = record_id(&item).ok_or_else(no_text)?;
                self.recorded_text(query).await
            }
        }
    }

    /// A page of a text from the record, whose own id of its item is asked by.
    async fn recorded_text(&self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError> {
        let ItemTextQuery { chat, item, offset } = query;
        self.with_history(&chat, move |history| {
            history
                .item_text(&item, offset)
                .map_err(|error| from_history(&error))
        })
        .await
    }

    /// A page of a reply's or thinking's whole text that memory let go, from the record's block
    /// its print knows again, paged as memory paged it. Where it was found is kept with the
    /// record's index, so the pages after the first read that one record.
    async fn let_go_text(
        &self,
        chat: ChatRef,
        query: ItemTextQuery,
        let_go: LetGo,
    ) -> Result<ItemTextPage, ApiError> {
        let ItemTextQuery { item, offset, .. } = query;
        let text = self
            .with_history(&chat, move |history| {
                history
                    .let_go_text(&item, &let_go.print, let_go.after.as_deref())
                    .map_err(|error| from_history(&error))
            })
            .await?;
        Ok(text_page(&text, offset))
    }

    /// Item `item` of `chat` as memory holds it, else as Codex's record does, unredacted; `None`
    /// when only Claude Code's record has it, where the id says what it is. For the daemon's own
    /// checks of what a viewer may read: never for a viewer as it is.
    pub(crate) async fn held_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        let chat = self.resolve(chat);
        let found = self.find(&chat);
        let held = held_in(&found, item).await;
        if held.is_some() {
            return held;
        }
        match self.whose(&chat, &found).await {
            Provider::Claude => None,
            Provider::Codex => self.codex_item(&chat, item).await,
        }
    }

    /// Item `item` of `chat` whole, as memory holds it or else the record: what a phone given
    /// `fullItems` reads of a tool call. In process only, as [`Self::held_item`].
    pub(crate) async fn whole_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        let chat = self.resolve(chat);
        let found = self.find(&chat);
        if let Some(held) = held_in(&found, item).await {
            return Some(held);
        }
        match self.whose(&chat, &found).await {
            Provider::Codex => self.codex_item(&chat, item).await,
            Provider::Claude => {
                let id = item.to_owned();
                self.with_history(&chat, move |history| {
                    history.item(&id).map_err(|error| from_history(&error))
                })
                .await
                .ok()
            }
        }
    }

    /// `chat.image`: an image a message took here, else one in the record. Codex keeps one of its
    /// own, which only a relay reads.
    pub(crate) async fn image(
        &self,
        mut query: ChatImageQuery,
    ) -> Result<ChatImageChunk, ApiError> {
        check(query.validate())?;
        let asked = query.chat.instance;
        query.chat = self.resolve(&query.chat);
        // Kept under the account the message's sender named, which may be either.
        let delivered = [asked, query.chat.instance]
            .into_iter()
            .find_map(|instance| self.images.delivered_bytes(instance, &query.image));
        let held = match delivered {
            Some(image) => Some(image),
            None => match self.whose(&query.chat, &self.find(&query.chat)).await {
                Provider::Codex => Some(self.codex_image(&query.chat, &query.image).await?),
                Provider::Claude => None,
            },
        };
        if let Some((media_type, bytes)) = held {
            let start = (query.offset as usize).min(bytes.len());
            let end = (start + IMAGE_CHUNK_BYTES).min(bytes.len());
            return Ok(ChatImageChunk {
                media_type,
                data: STANDARD.encode(&bytes[start..end]),
                next: (end < bytes.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            });
        }
        let ChatImageQuery {
            chat,
            image,
            offset,
        } = query;
        self.with_history(&chat, move |history| {
            history
                .image(&image, offset)
                .map_err(|error| from_history(&error))
        })
        .await
    }
}

pub(super) fn no_text() -> ApiError {
    ApiError::not_found("item", "?")
}

async fn held_in(found: &Found, item: &str) -> Option<ChatItem> {
    match found {
        Found::Live(live) => live.runner.item(item.to_owned()).await.ok().flatten(),
        Found::Ended { ended, .. } => ended.item(item),
        Found::Closed => None,
    }
}

/// The id Claude Code's record (`cm_conversations::history`) gives what memory holds as `item`:
/// the person's message by its `ref`, a tool call by its call's id. Claude's words and thinking
/// have no id the bridge and the record share: memory's print of them finds them instead.
fn record_id(item: &ChatItem) -> Option<String> {
    match &item.body {
        ItemBody::User {
            reference: Some(reference),
            ..
        } => Some(format!("u-{reference}")),
        ItemBody::Tool(call) => Some(format!("c-{}", call.call)),
        _ => None,
    }
}

/// What an item only the record holds is, by its id's kind: the person's (`u`) and Claude's
/// (`a`) words for a viewer without `terminal`; with `fullItems`, thinking (`t`) and a tool's
/// output (`c`) too.
fn is_record_text_for(item: &str, granted: &[Capability]) -> bool {
    let full: &[&str] = if granted.contains(&Capability::FullItems) {
        &["t-", "t@", "c-", "c@"]
    } else {
        &[]
    };
    cm_proto::chat::sees_desktop_fields(granted)
        || ["u-", "u@", "a-", "a@"]
            .iter()
            .chain(full)
            .any(|kind| item.starts_with(kind))
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::InstanceId;

    use super::*;

    fn chat(session: &str) -> ChatRef {
        ChatRef {
            instance: InstanceId::from(uuid::Uuid::nil()),
            session: session.to_owned(),
        }
    }

    #[tokio::test]
    async fn reads_of_one_record_take_turns_and_leave_nothing_behind() {
        let histories = Histories::default();
        let first = histories.turn(&chat("a"));
        let reading = first.lock().await;
        assert!(histories.turn(&chat("a")).try_lock().is_err());
        assert!(histories.turn(&chat("b")).try_lock().is_ok());
        drop(reading);
        assert!(histories.turn(&chat("a")).try_lock().is_ok());
        drop(first);
        drop(histories.turn(&chat("c")));
        assert_eq!(
            lock(&histories.turns).len(),
            1,
            "those not read any more go"
        );
    }
}
