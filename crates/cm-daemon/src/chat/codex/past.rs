//! The past of a conversation with Codex, as whoever looks at it reads it: all of one that
//! nobody has open, and of one that is open what its memory no longer has. The account's own
//! line asks the official server, which leaves the conversation as it is; while the account's
//! Linux does not run, or Codex does not answer in time, what the daemon kept of it is read, and
//! says so ([`reader`]). No Linux is started for it.

mod reader;
#[cfg(test)]
pub(super) mod testing;
#[cfg(test)]
mod tests;

use std::time::Duration;

use cm_chat::codex::past::{Ask, Past, PastPage};
use cm_model::InstanceId;
use cm_proto::chat::desktop::DesktopTask;
use cm_proto::chat::{
    CannotSend, Capability, ChatControls, ChatItem, ChatItemsPage, ChatRef, ChatSnapshot,
    ChatStatus, ConversationState, ItemTextPage, ItemTextQuery, Provider, sees_desktop_fields,
};
use cm_proto::{ApiError, ErrorCode};
use tokio::runtime::Handle;
use tokio::time::Instant;

pub(in crate::chat) use self::reader::Held;
use self::reader::{Answer, Reader};
use super::old_images::OldImage;
use crate::chat::archive::model_id;
use crate::chat::history::{RECORD_EPOCH, Read, no_text, of_account, off_the_threads};
use crate::chat::paging::{BEFORE, empty};
use crate::chat::service::{ChatService, Found, unknown_chat};
use crate::chat::take_up::Block;
use crate::codex::kept;

/// How long the official history may take in all where a copy of it can be read instead.
const PATIENCE: Duration = Duration::from_secs(8);
/// The same for one that is over, whose viewer waited for it already: less than that wait
/// (`paging.rs`), or the copy would never have its turn.
const LAST_PATIENCE: Duration = Duration::from_secs(5);
/// The same for what no copy has: less than whoever asks waits (`chat.ask`).
const ASKED_PATIENCE: Duration = Duration::from_secs(25);
/// How long one is waited for that Codex has yet to name.
const NAMED_WITHIN: Duration = Duration::from_secs(5);

/// One conversation, as Codex has it.
struct Thread {
    account: InstanceId,
    id: String,
    /// Somebody has it open here, or had until it ended.
    is_open: bool,
}

/// An item's text, for whoever asks for it.
enum Text {
    Page(ItemTextPage),
    /// Not for them.
    Barred,
    /// No such item, or one without a text.
    Nowhere,
}

impl ChatService {
    /// A page of the past of `chat`: up to `limit` items before `place`, or its newest.
    pub(in crate::chat) async fn codex_page(
        &self,
        chat: &ChatRef,
        place: Option<String>,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, ApiError> {
        let read = self
            .read_codex(chat, PATIENCE, move |past, ask| {
                past.page(place.as_deref(), limit, ask)
            })
            .await?;
        page_of(read)
    }

    /// The newest page of the past of `chat`, which is over.
    pub(in crate::chat) async fn codex_last_page(
        &self,
        chat: &ChatRef,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, ApiError> {
        let read = self
            .read_codex(chat, LAST_PATIENCE, move |past, ask| {
                past.page(None, limit, ask)
            })
            .await?;
        page_of(read)
    }

    /// `chat.open` of one that nobody has open: the newest page of its past.
    pub(in crate::chat) async fn codex_snapshot(
        &self,
        chat: &ChatRef,
    ) -> Result<ChatSnapshot, ApiError> {
        let newest = self
            .read_codex(chat, PATIENCE, |past, ask| past.page(None, None, ask))
            .await;
        let read = match newest {
            Err(error) if error.code == ErrorCode::CodexConversationMissing => {
                // One that nobody ever spoke in is known to nobody, whomever it is with.
                let kept = self.kept_anywhere(&chat.session).await;
                let is_blank = kept.is_some_and(|kept| kept.saved().is_blank);
                return Err(if is_blank { unknown_chat() } else { error });
            }
            newest => newest?,
        };
        let block = match read.copy.as_ref().map(|(_, why)| why.code) {
            Some(ErrorCode::CodexConversationMissing) => Some(Block::Missing),
            Some(ErrorCode::CodexConversationArchived) => Some(Block::Archived),
            _ => {
                let account = model_id(chat.instance);
                self.codex_block(account, &chat.session).await
            }
        };
        let (title, cwd) = (read.title(), read.cwd());
        let page = page_of(read)?;
        Ok(ChatSnapshot {
            chat: chat.clone(),
            provider: Provider::Codex,
            epoch: RECORD_EPOCH.to_owned(),
            next: 1,
            title,
            cwd,
            status: ChatStatus {
                state: ConversationState::Finished,
                need: None,
                is_live: false,
                turn_started_at: None,
                turn_tokens: 0,
                cannot_send: Some(CannotSend::NotRunning),
                cannot_resume: block.map(Block::reason),
                is_unseen: false,
                engine_block: None,
                cannot_start: None,
                codex_block: None,
            },
            controls: ChatControls::default(),
            queue: Vec::new(),
            items: page.items,
            earlier: page.earlier,
            kept: page.kept,
        })
    }

    /// `chat.itemText` of an item that memory has no more, or never had, for a viewer given
    /// `granted`. `near` is the turn it is in, where memory knows.
    pub(in crate::chat) async fn codex_text(
        &self,
        query: ItemTextQuery,
        near: Option<String>,
        granted: &[Capability],
    ) -> Result<ItemTextPage, ApiError> {
        let ItemTextQuery { chat, item, offset } = query;
        let granted = granted.to_vec();
        let read = self
            .read_codex(&chat, PATIENCE, move |past, ask| {
                let near = near.as_deref();
                if !sees_desktop_fields(&granted)
                    && let Some(found) = past.item(&item, near, ask)?
                    && !found.body.is_text_for(&granted)
                {
                    return Ok(Text::Barred);
                }
                let page = past.text(&item, near, offset, ask)?;
                Ok(page.map_or(Text::Nowhere, Text::Page))
            })
            .await?;
        match (read.found, read.copy) {
            (Text::Page(page), _) => Ok(page),
            // It may be in what was not kept.
            (Text::Nowhere, Some((_, why))) => Err(why),
            (Text::Nowhere, None) | (Text::Barred, _) => Err(no_text()),
        }
    }

    /// Item `item` of the past of `chat`, whole.
    pub(in crate::chat) async fn codex_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        let item = item.to_owned();
        let read = self
            .read_codex(chat, PATIENCE, move |past, ask| past.item(&item, None, ask))
            .await;
        read.ok()?.found
    }

    /// Image `id` of a message in the past of `chat`. No copy has any: it takes a Linux that runs.
    pub(in crate::chat) async fn codex_image(
        &self,
        chat: &ChatRef,
        id: &str,
    ) -> Result<OldImage, ApiError> {
        if let Found::Live(live) = self.find(chat)
            && live.runner.status().borrow().ended.is_none()
        {
            return self.old_images.read(&live, id).await;
        }
        let thread = self.codex_thread(chat).await?;
        let archive = &self.surroundings.archive;
        let source = archive.codex_source(thread.account, &thread.id).await?;
        let known_as = ChatRef {
            instance: chat.instance,
            session: thread.id,
        };
        let codex = source.accounts.as_ref();
        let read = self.old_images.read_closed(codex, known_as, id).await;
        read.map_err(|error| of_account(chat.instance, error))
    }

    /// What the subagent did that item `item` of `chat` started, as the desktop's panel shows a
    /// task; none where it started none.
    pub(in crate::chat) async fn codex_subagent(
        &self,
        chat: &ChatRef,
        item: &str,
    ) -> Result<Option<DesktopTask>, ApiError> {
        let item = item.to_owned();
        let read = self
            .read_codex(chat, ASKED_PATIENCE, move |past, ask| {
                past.subagent(&item, ask)
            })
            .await?;
        match read.copy {
            // What was kept has nothing of the subagents.
            Some((_, why)) => Err(why),
            None => Ok(read.found),
        }
    }

    /// Why nobody can take up again `session`, a conversation with `account`'s Codex, as far as
    /// is known without asking Codex.
    pub(in crate::chat) async fn codex_block(
        &self,
        account: InstanceId,
        session: &str,
    ) -> Option<Block> {
        let archive = &self.surroundings.archive;
        let source = archive.codex_source(account, session).await.ok()?;
        if let Some(listed) = &source.listed {
            return listed.is_archived.then_some(Block::Archived);
        }
        let session = session.to_owned();
        let standing = off_the_threads(move || Ok(kept::standing(&source.folder, &session)));
        let copy = standing.await.ok().flatten()?;
        copy.is_unlisted.then_some(Block::Missing)
    }

    /// Runs `read` on the past of `chat`, off the async threads; again on the copy, where there
    /// is one, once the official history could not be read within `patience`.
    async fn read_codex<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        patience: Duration,
        read: impl Fn(&mut Past, &mut Ask<'_, ApiError>) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<Answer<T>, ApiError> {
        let answer = self.read_thread(chat, patience, read).await;
        let why = match &answer {
            Err(why) => Some(why),
            // While its Linux is off the copy is what there is.
            Ok(read) => read
                .copy
                .as_ref()
                .map(|(_, why)| why)
                .filter(|why| why.code != ErrorCode::InstanceNotRunning),
        };
        self.history.heard(chat, why);
        answer.map_err(|error| of_account(chat.instance, error))
    }

    async fn read_thread<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        patience: Duration,
        read: impl Fn(&mut Past, &mut Ask<'_, ApiError>) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<Answer<T>, ApiError> {
        let patient_until = Instant::now() + patience;
        let thread = self.codex_thread(chat).await?;
        // Whichever of its names it was asked for by.
        let known_as = ChatRef {
            instance: chat.instance,
            session: thread.id.clone(),
        };
        let _turn = self.history.my_turn(&known_as).await;
        let archive = &self.surroundings.archive;
        let reader = Reader {
            source: archive.codex_source(thread.account, &thread.id).await?,
            account: thread.account,
            thread: thread.id,
            is_open: thread.is_open,
            runtime: Handle::current(),
            patient_until,
        };
        let mut held = match self.history.take(&known_as) {
            Some(Read::Codex(held)) => Some(*held),
            Some(Read::Claude(_)) | None => None,
        };
        let (held, answer) = off_the_threads(move || {
            let answer = reader.read(&mut held, read);
            Ok((held, answer))
        })
        .await?;
        if let Some(held) = held {
            self.history.put(known_as, Read::Codex(Box::new(held)));
        }
        answer
    }

    /// What Codex has `chat` as. One that was begun or forked here has no name of Codex's own at
    /// first.
    async fn codex_thread(&self, chat: &ChatRef) -> Result<Thread, ApiError> {
        let account = model_id(chat.instance);
        let Found::Live(live) = self.find(chat) else {
            return Ok(Thread {
                account,
                id: chat.session.clone(),
                is_open: false,
            });
        };
        let now = live.named(Instant::now() + NAMED_WITHIN).await;
        if !live.is_stand_in(&now.chat) {
            return Ok(Thread {
                account,
                id: now.chat.session,
                is_open: true,
            });
        }
        Err(match now.ended {
            Some(_) => unknown_chat(),
            None => ApiError::new(
                ErrorCode::GuestUnreachable,
                "Codex has not named the conversation yet",
            ),
        })
    }
}

/// What was `read`, as a page of `chat.items`.
fn page_of(read: Answer<Option<PastPage>>) -> Result<ChatItemsPage, ApiError> {
    match (read.found, read.copy) {
        (Some(page), copy) => Ok(ChatItemsPage {
            items: page.items,
            earlier: page.earlier.map(|place| format!("{BEFORE}{place}")),
            kept: copy.map(|(copy, _)| copy.kept),
        }),
        // Codex has what comes before it, the copy does not.
        (None, Some((copy, why))) if copy.kept.is_cut => Err(why),
        (None, _) => Ok(empty()),
    }
}
