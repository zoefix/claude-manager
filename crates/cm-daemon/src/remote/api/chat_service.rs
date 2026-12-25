//! The daemon's own chat service (`chat::ChatService`, stage2.md §2) as the remote methods'
//! [`Chats`]. A phone is one of a conversation's viewers (`Viewer::Phone`), named and given what
//! its [`PhoneViewer`] says, so that the service redacts for it and its answers to cards carry
//! it; what the service answers is cut to what one answer to a phone holds.
//!
//! A phone's list leaves out conversations nobody had open (`isHeadless`: scripts, delegated
//! tasks, Claude Manager's own reviews), as the app's list hides them; and a conversation that
//! is not live says why nothing can be sent to it, and whether it can go on (`not_running.rs`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_chat_proto::desktop::{ChatDesktop, DesktopAction, DesktopRefresh};
use cm_chat_proto::limits::encoded_len;
use cm_chat_proto::{
    AddChatImage, Card, CardState, ChatCommand, ChatCommandResult, ChatImageAdded, ChatImageChunk,
    ChatImageQuery, ChatItem, ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage,
    ChatListQuery, ChatOpened, ChatRef, ChatStarted, InstanceId, ItemTextPage, ItemTextQuery,
    OpenChat, StartChat,
};
use cm_model::Provider;
use cm_proto::ApiError;
use cm_remote::api::limits::{ITEMS_PAGE, LIST_PAGE, MAX_BODY_BYTES, page_limit};
use tokio::sync::{broadcast, watch};

use super::chats::{
    Branched, BridgeMessage, ChatChange, ChatFeed, ChatQuestion, ChatState, Chats, Checked,
    DesktopFeed, ModeFor, PhoneBranch, PhoneTakeUp, PhoneViewer, QueuedWhole, TakenUp, WaitingCard,
    WorktreeLaunch,
};
use super::machine::daemon::DaemonMachine;
use super::not_running;
use super::resumable::Standing;
use super::shown::{Sight, tool_lines, without_tool_detail};
use super::watch_feed::WatchFeed;
use crate::chat::current::ChatNow;
use crate::chat::phone_fit::fit_snapshot;
use crate::chat::{ChatService, DesktopChanges, Viewer};

/// Room in one answer for what goes around a page or a snapshot.
const AROUND: usize = 1024;
/// How long a list waits for the daemon to have started.
const STARTING_WAIT: Duration = Duration::from_secs(10);

pub(crate) struct ServiceChats {
    service: Arc<ChatService>,
    /// Finds the daemon, whose lists name the conversations.
    machine: Arc<DaemonMachine>,
    /// Counts what may change whether a conversation nothing runs can go on.
    conditions: watch::Receiver<u64>,
}

impl ServiceChats {
    pub(crate) fn new(
        service: Arc<ChatService>,
        machine: Arc<DaemonMachine>,
        conditions: watch::Receiver<u64>,
    ) -> Self {
        Self {
            service,
            machine,
            conditions,
        }
    }
}

fn viewer(phone: &PhoneViewer) -> Viewer {
    Viewer::phone(
        &phone.phone.to_string(),
        phone.reference().name,
        phone.capabilities.clone(),
    )
}

fn fits<T: serde::Serialize>(value: &T) -> bool {
    encoded_len(value).is_ok_and(|len| len + AROUND <= MAX_BODY_BYTES)
}

/// For a phone shown items whole, each tool call as its line, as it will be sent: what it was
/// given or gave back would otherwise count against one answer.
fn as_sent(phone: &PhoneViewer, opened: &mut ChatOpened) {
    if Sight::of(phone) == Sight::Full {
        tool_lines(opened);
    }
}

/// Where the conversation stands, as the computer's checks and notifications read it.
fn state_of(now: ChatNow) -> ChatState {
    ChatState {
        title: now.title,
        provider: now.provider,
        folder: cm_chat::codex::folder_as_here(&now.folder),
        status: now.status,
        controls: now.controls,
        cards: now
            .cards
            .into_iter()
            .map(|waiting| WaitingCard {
                id: waiting.card,
                card: Card {
                    ask: waiting.ask,
                    state: CardState::Pending,
                    words: waiting.words,
                },
                since: Some(waiting.since),
            })
            .collect(),
        settled: now.settled,
        queued: now
            .queued
            .into_iter()
            .map(|queued| QueuedWhole {
                id: queued.id,
                text: queued.text,
                images: queued.images,
            })
            .collect(),
        last_line: now.last_line,
    }
}

#[async_trait]
impl Chats for ServiceChats {
    async fn open(
        &self,
        phone: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        let chat = request.chat.clone();
        let asked_epoch = request.epoch.clone();
        let mut watch = self.service.open(viewer(phone), request).await?;
        as_sent(phone, &mut watch.opened);
        if matches!(watch.opened, ChatOpened::Events { .. }) && !fits(&watch.opened) {
            // More events than one answer holds: it starts over from a snapshot instead.
            drop(watch);
            let again = OpenChat {
                chat: chat.clone(),
                epoch: None,
                after: None,
            };
            watch = self.service.open(viewer(phone), again).await?;
            as_sent(phone, &mut watch.opened);
        }
        if matches!(watch.opened, ChatOpened::Events { .. }) && !self.service.runs(&chat) {
            // Nothing runs it: a snapshot says where it stands now, whether it can go on too.
            drop(watch);
            let again = OpenChat {
                chat: chat.clone(),
                epoch: None,
                after: None,
            };
            watch = self.service.open(viewer(phone), again).await?;
            as_sent(phone, &mut watch.opened);
        }
        if let ChatOpened::Snapshot(snapshot) = &mut watch.opened {
            fit_snapshot(snapshot, MAX_BODY_BYTES - AROUND);
        }
        let mut opened = watch.opened.clone();
        not_running::say_on(&self.service, &chat, &phone.capabilities, &mut opened).await;
        let mut standing = Standing::default();
        standing.opened(&chat, asked_epoch.as_deref(), &opened);
        let feed = WatchFeed::new(
            watch,
            Arc::clone(&self.service),
            chat,
            phone.capabilities.clone(),
            standing,
            self.conditions.clone(),
        );
        Ok((opened, Box::new(feed)))
    }

    async fn list(&self, mut query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        // Which are 協作's, and no list's, is not known while the daemon starts.
        if !self.service.hidden.until_told(STARTING_WAIT).await {
            return Err(ApiError::new(
                cm_proto::ErrorCode::Busy,
                "Claude Manager is starting",
            ));
        }
        query.limit = Some(page_limit(query.limit, LIST_PAGE));
        self.service
            .list_kept(query, |entry| !entry.is_headless)
            .await
    }

    /// Fewer items when the page would not fit one answer, its `earlier` then the service's
    /// own for what it left.
    async fn items(
        &self,
        phone: &PhoneViewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        let viewer = viewer(phone);
        let mut limit = page_limit(query.limit, ITEMS_PAGE);
        loop {
            let asked = ChatItemsQuery {
                limit: Some(limit),
                ..query.clone()
            };
            let mut page = self.service.items(&viewer, asked).await?;
            if Sight::of(phone) == Sight::Full {
                page.items.iter_mut().for_each(without_tool_detail);
            }
            if limit <= 1 || fits(&page) {
                return Ok(page);
            }
            limit /= 2;
        }
    }

    async fn item_text(
        &self,
        phone: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        self.service.item_text(&viewer(phone), query).await
    }

    async fn item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.service.held_item(chat, item).await
    }

    async fn image(&self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.service.image(query).await
    }

    fn add_image(
        &self,
        phone: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        self.service.add_image(&viewer(phone), image)
    }

    async fn start(&self, phone: &PhoneViewer, start: StartChat) -> Result<ChatStarted, ApiError> {
        self.service
            .start_for_phone(&viewer(phone), start, None)
            .await
    }

    async fn command(
        &self,
        phone: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        self.service
            .command_checked(&viewer(phone), command, Some(checked))
            .await
    }

    async fn seen(&self, chat: &ChatRef) -> Result<(), ApiError> {
        self.service.seen(chat).await
    }

    fn is_crews(&self, chat: &ChatRef) -> bool {
        self.service
            .hidden
            .is_hidden(&chat.session.to_ascii_lowercase())
    }

    fn are_crews_known(&self) -> bool {
        self.service.hidden.is_told()
    }

    async fn current(&self, chat: &ChatRef) -> Option<ChatState> {
        self.service.current(chat).await.ok().map(state_of)
    }

    async fn provider_of(&self, chat: &ChatRef) -> Provider {
        self.service.provider_of_chat(chat).await
    }

    async fn resume(
        &self,
        phone: &PhoneViewer,
        take_up: PhoneTakeUp,
        mode_for: ModeFor,
    ) -> Result<TakenUp, ApiError> {
        self.service
            .take_up_for_phone(&viewer(phone), take_up, mode_for)
            .await
    }

    async fn not_live(&self, chat: &ChatRef) -> ApiError {
        // Live since it was looked at: the phone tries again.
        self.service.not_live(chat).unwrap_or_else(|| {
            ApiError::new(
                cm_proto::ErrorCode::Busy,
                "the conversation started meanwhile",
            )
        })
    }

    fn live(&self, account: InstanceId) -> Vec<ChatListEntry> {
        self.service.live_list(account)
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.service.subscribe()
    }

    fn subscribe_crews_seen(&self) -> Option<broadcast::Receiver<ChatRef>> {
        Some(self.service.subscribe_hidden_seen())
    }

    async fn whole_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.service.whole_item(chat, item).await
    }

    async fn desktop(&self, chat: &ChatRef) -> Option<ChatDesktop> {
        self.service.phone_desktop(chat).await
    }

    async fn desktop_changes(&self, chat: &ChatRef) -> Option<Box<dyn DesktopFeed>> {
        let changes = self.service.phone_desktop_changes(chat).await?;
        Some(Box::new(changes))
    }

    async fn refresh(
        &self,
        phone: &PhoneViewer,
        chat: &ChatRef,
        what: DesktopRefresh,
    ) -> Result<(), ApiError> {
        self.service
            .refresh_for_phone(&viewer(phone), chat, what)
            .await
    }

    async fn task_tail(&self, chat: &ChatRef, task: &str) -> Option<String> {
        self.service.task_tail(chat, task).await
    }

    async fn control(
        &self,
        phone: &PhoneViewer,
        chat: &ChatRef,
        key: String,
        action: DesktopAction,
    ) -> Result<(), ApiError> {
        self.service
            .phone_control(&viewer(phone), chat, key, action)
            .await
    }

    async fn files(&self, chat: &ChatRef, query: &str) -> Result<Vec<String>, ApiError> {
        self.service.phone_files(chat, query).await
    }

    async fn end(&self, chat: &ChatRef) -> Result<(), ApiError> {
        self.service.end_for_phone(chat).await
    }

    /// Going back leaves two of one name in the list: they are told apart before the phone
    /// hears of the new one.
    async fn branch(&self, branch: PhoneBranch, mode_for: ModeFor) -> Result<Branched, ApiError> {
        let branched = self.service.branch_for_phone(branch, mode_for).await?;
        if let Some(left) = &branched.left
            && let Ok(daemon) = self.machine.daemon()
        {
            crate::conversations::settle_rewind(&daemon, left, &branched.chat).await;
        }
        Ok(branched)
    }

    async fn start_in_worktree(
        &self,
        phone: &PhoneViewer,
        start: StartChat,
        worktree: WorktreeLaunch,
    ) -> Result<ChatStarted, ApiError> {
        self.service
            .start_for_phone(&viewer(phone), start, Some(worktree))
            .await
    }

    async fn terminal_host(&self, chat: &ChatRef) -> super::chats::TerminalHost {
        self.service.terminal_host(chat).await
    }

    fn live_folders(&self, account: InstanceId) -> Vec<String> {
        self.service.live_folders(account)
    }

    async fn ask_in_folder(
        &self,
        account: InstanceId,
        folder: &str,
        question: ChatQuestion,
    ) -> Option<Result<BridgeMessage, ApiError>> {
        let live = self.service.live_in_folder(account, folder)?;
        Some(self.service.ask_live(&live, question).await)
    }
}

#[async_trait]
impl DesktopFeed for DesktopChanges {
    async fn changed(&mut self) -> bool {
        DesktopChanges::changed(self).await
    }
}

#[cfg(test)]
#[path = "chat_service_tests.rs"]
mod tests;
