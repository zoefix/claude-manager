//! A chat service and a computer in memory, scripted by the tests: conversations as they stand,
//! what each call answers, and a record of every call that reached them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cm_chat_proto::desktop::{ChatDesktop, DesktopAction, DesktopRefresh};
use cm_chat_proto::limits::{ITEM_TEXT_PAGE_BYTES, cut_bytes};
use cm_chat_proto::{
    AddChatImage, ChatAction, ChatCommand, ChatCommandResult, ChatControls, ChatEvent,
    ChatEventBody, ChatImage, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItem,
    ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage, ChatListQuery, ChatOpened, ChatRef,
    ChatSnapshot, ChatStarted, ChatStatus, ConversationState, ImageType, InstanceId, ItemTextPage,
    ItemTextQuery, ModelChoice, OpenChat, PermissionModeId, StartChat, Timestamp,
};
use cm_model::Provider;
use cm_proto::ApiError;
use tokio::sync::{broadcast, mpsc};

pub(crate) use super::machine::FakeMachine;
use crate::remote::api::{
    Branched, BridgeMessage, CARD_CHANGED, ChatChange, ChatFeed, ChatPush, ChatQuestion, ChatState,
    Chats, Checked, DesktopFeed, MODE_CHANGED, ModeFor, PhoneBranch, PhoneViewer, WorktreeLaunch,
};

pub(crate) fn account() -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([0xa1; 16]))
}
pub(crate) const SESSION: &str = "33333333-2222-4333-8444-555555555555";
/// Where a conversation of [`live`]'s works.
pub(crate) const FOLDER: &str = "/Users/me/app";

pub(crate) fn chat() -> ChatRef {
    ChatRef {
        instance: account(),
        session: SESSION.to_owned(),
    }
}

/// A live conversation in `mode`, offering every mode and two models.
pub(crate) fn live(mode: PermissionModeId) -> ChatState {
    ChatState {
        title: "Fix login".to_owned(),
        provider: Provider::Claude,
        folder: FOLDER.to_owned(),
        status: ChatStatus {
            state: ConversationState::Idle,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        },
        controls: ChatControls {
            mode: Some(mode),
            modes: vec![
                PermissionModeId::Default,
                PermissionModeId::AcceptEdits,
                PermissionModeId::Plan,
                PermissionModeId::Auto,
                PermissionModeId::Bypass,
            ],
            model: Some("sonnet".to_owned()),
            models: ["sonnet", "opus"]
                .into_iter()
                .map(|id| ModelChoice {
                    id: id.to_owned(),
                    label: id.to_owned(),
                    ..ModelChoice::default()
                })
                .collect(),
            ..ChatControls::default()
        },
        cards: Vec::new(),
        settled: Vec::new(),
        queued: Vec::new(),
        last_line: None,
    }
}

pub(crate) fn entry(state: ConversationState, is_unseen: bool) -> ChatListEntry {
    ChatListEntry {
        chat: chat(),
        provider: cm_chat_proto::Provider::Claude,
        title: "Fix login".to_owned(),
        project: "app".to_owned(),
        worktree: None,
        updated_at: Timestamp::UNIX_EPOCH,
        state,
        need: None,
        is_unseen,
        is_linux_only: false,
        parent: None,
        is_headless: false,
        previous: Vec::new(),
    }
}

#[derive(Default)]
struct State {
    /// What `chat.list` gives; one conversation of the first account's until a test says others.
    listed: Option<Vec<ChatListEntry>>,
    current: HashMap<ChatRef, ChatState>,
    /// What `current` gives before the state set, oldest first: what a check reads while the
    /// conversation moves on under it.
    stale: VecDeque<ChatState>,
    calls: Vec<&'static str>,
    commands: Vec<(PhoneViewer, ChatCommand)>,
    checked: Vec<Checked>,
    starts: Vec<StartChat>,
    feeds: Vec<mpsc::UnboundedSender<ChatPush>>,
    /// What the conversation holds, as a service that redacts nothing would give it.
    items: Vec<ChatItem>,
    /// Items' whole texts; an item without one has a long run of `t`.
    texts: HashMap<String, String>,
    /// What the next commands answer, oldest first; `done` once none are left.
    results: VecDeque<ChatCommandResult>,
    /// Conversations of 協作's.
    crews: HashSet<ChatRef>,
    are_crews_unknown: bool,
    /// What the computer's app shows beside the conversation; none while nothing runs it.
    desktop: Option<ChatDesktop>,
    refreshed: Vec<DesktopRefresh>,
    /// What background commands wrote lately, by their CLI ids.
    tails: HashMap<String, String>,
}

pub(crate) struct FakeChats {
    state: Mutex<State>,
    /// What it does for a phone of the second contract version.
    pub(crate) doing: super::doing::Doing,
    changes: broadcast::Sender<ChatChange>,
    desktop_changed: broadcast::Sender<()>,
}

impl Default for FakeChats {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            doing: super::doing::Doing::default(),
            changes: broadcast::channel(64).0,
            desktop_changed: broadcast::channel(64).0,
        }
    }
}

impl FakeChats {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set(&self, chat: ChatRef, state: ChatState) {
        self.state().current.insert(chat, state);
    }

    pub(crate) fn list_these(&self, entries: Vec<ChatListEntry>) {
        self.state().listed = Some(entries);
    }

    /// `current` gives `state` once before what was set: the conversation has moved on since.
    pub(crate) fn stale_first(&self, state: ChatState) {
        self.state().stale.push_back(state);
    }

    /// The items the conversation holds, whole: in its snapshot, its pages, its events after a
    /// gap and its memory.
    pub(crate) fn hold(&self, items: Vec<ChatItem>) {
        self.state().items = items;
    }

    /// `chat.itemText` of `item` gives `text`, in pages as the service cuts them.
    pub(crate) fn hold_text(&self, item: &str, text: String) {
        self.state().texts.insert(item.to_owned(), text);
    }

    pub(crate) fn answer_next(&self, result: ChatCommandResult) {
        self.state().results.push_back(result);
    }

    /// What each command was checked against, in order.
    pub(crate) fn checked(&self) -> Vec<Checked> {
        self.state().checked.clone()
    }

    pub(crate) fn tell(&self, change: ChatChange) {
        let _ = self.changes.send(change);
    }

    /// The conversation is one of 協作's.
    pub(crate) fn give_to_crew(&self, chat: ChatRef) {
        self.state().crews.insert(chat);
    }

    /// The daemon starts: which are 協作's cannot be told, or can again.
    pub(crate) fn crews_unknown(&self, are_unknown: bool) {
        self.state().are_crews_unknown = are_unknown;
    }

    /// Every method that reached the service, in order.
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    pub(crate) fn commands(&self) -> Vec<(PhoneViewer, ChatCommand)> {
        self.state().commands.clone()
    }

    pub(crate) fn starts(&self) -> Vec<StartChat> {
        self.state().starts.clone()
    }

    /// Pushes to every open feed.
    pub(crate) fn push(&self, push: &ChatPush) {
        self.state()
            .feeds
            .retain(|feed| feed.send(push.clone()).is_ok());
    }

    /// What the computer's app shows beside the conversation from now on, told to whoever
    /// follows it; none: nothing runs it any more.
    pub(crate) fn show_desktop(&self, desktop: Option<ChatDesktop>) {
        self.state().desktop = desktop;
        let _ = self.desktop_changed.send(());
    }

    pub(crate) fn refreshed(&self) -> Vec<DesktopRefresh> {
        self.state().refreshed.clone()
    }

    /// What background command `task` (its CLI id) wrote lately.
    pub(crate) fn tail(&self, task: &str, text: &str) {
        self.state().tails.insert(task.to_owned(), text.to_owned());
    }

    pub(crate) fn open_feeds(&self) -> usize {
        let mut state = self.state();
        state.feeds.retain(|feed| !feed.is_closed());
        state.feeds.len()
    }

    fn called(&self, method: &'static str) {
        self.state().calls.push(method);
    }
}

struct Feed(mpsc::UnboundedReceiver<ChatPush>);

struct DesktopChanged(broadcast::Receiver<()>);

#[async_trait]
impl DesktopFeed for DesktopChanged {
    async fn changed(&mut self) -> bool {
        !matches!(
            self.0.recv().await,
            Err(broadcast::error::RecvError::Closed)
        )
    }
}

#[async_trait]
impl ChatFeed for Feed {
    async fn next(&mut self) -> Option<ChatPush> {
        self.0.recv().await
    }
}

#[async_trait]
impl Chats for FakeChats {
    fn is_crews(&self, chat: &ChatRef) -> bool {
        self.state().crews.contains(chat)
    }

    fn are_crews_known(&self) -> bool {
        !self.state().are_crews_unknown
    }

    async fn open(
        &self,
        _viewer: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        self.called("open");
        let (sender, receiver) = mpsc::unbounded_channel();
        self.state().feeds.push(sender);
        let items = self.state().items.clone();
        if request.after.is_some() {
            let events = items
                .into_iter()
                .zip(1..)
                .map(|(item, seq)| ChatEvent {
                    seq,
                    at: Timestamp::UNIX_EPOCH,
                    body: ChatEventBody::ItemAdded { item },
                })
                .collect::<Vec<_>>();
            let next = events.len() as u64 + 1;
            let opened = ChatOpened::Events {
                events,
                next,
                has_later: false,
            };
            return Ok((opened, Box::new(Feed(receiver))));
        }
        let snapshot = ChatSnapshot {
            chat: request.chat,
            provider: cm_chat_proto::Provider::Claude,
            epoch: "e1".to_owned(),
            next: 1,
            title: "Fix login".to_owned(),
            cwd: "/Users/me/app".to_owned(),
            status: live(PermissionModeId::Default).status,
            controls: ChatControls::default(),
            queue: Vec::new(),
            items,
            earlier: None,
            kept: None,
        };
        Ok((
            ChatOpened::Snapshot(Box::new(snapshot)),
            Box::new(Feed(receiver)),
        ))
    }

    async fn list(&self, _query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        self.called("list");
        let listed = self.state().listed.clone();
        Ok(ChatListPage {
            live: listed.unwrap_or_else(|| vec![entry(ConversationState::Idle, false)]),
            recent: Vec::new(),
            cursor: None,
        })
    }

    async fn items(
        &self,
        _viewer: &PhoneViewer,
        _query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        self.called("items");
        Ok(ChatItemsPage {
            items: self.state().items.clone(),
            earlier: None,
            kept: None,
        })
    }

    async fn item_text(
        &self,
        _viewer: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        self.called("itemText");
        if let Some(text) = self.state().texts.get(&query.item) {
            let start = usize::try_from(query.offset).unwrap_or(0).min(text.len());
            let piece = cut_bytes(&text[start..], ITEM_TEXT_PAGE_BYTES);
            let end = start + piece.len();
            return Ok(ItemTextPage {
                text: piece.to_owned(),
                next: (end < text.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            });
        }
        let text = "t".repeat(200 * 1024);
        Ok(ItemTextPage {
            text: text[usize::try_from(query.offset).unwrap_or(0).min(text.len())..].to_owned(),
            next: None,
        })
    }

    async fn item(&self, _chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.state()
            .items
            .iter()
            .find(|held| held.id == item)
            .cloned()
    }

    async fn image(&self, _query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.called("image");
        Err(ApiError::not_found("image", "?"))
    }

    fn add_image(
        &self,
        _viewer: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        self.called("addImage");
        Ok(ChatImageAdded {
            id: "img-1".to_owned(),
            image: ChatImage {
                id: "img-1".to_owned(),
                media_type: ImageType::Png,
                bytes: u32::try_from(image.data.len()).unwrap_or(0),
                thumbnail: None,
            },
            next: None,
        })
    }

    async fn start(
        &self,
        _viewer: &PhoneViewer,
        start: StartChat,
    ) -> Result<ChatStarted, ApiError> {
        self.called("start");
        self.state().starts.push(start);
        Ok(ChatStarted {
            chat: chat(),
            host: None,
        })
    }

    /// As the engine does, carried out only while the conversation, as it was set, stands as
    /// the check saw it.
    async fn command(
        &self,
        viewer: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        self.called("command");
        let mut state = self.state();
        state.checked.push(checked.clone());
        let now = state.current.get(&command.chat);
        let controls = now.map(|now| &now.controls);
        let mode = controls.and_then(|controls| controls.mode);
        let switching_to = controls
            .and_then(|controls| controls.switching.as_ref())
            .and_then(|switching| switching.mode);
        if (mode, switching_to) != (checked.mode, checked.switching_to) {
            return Err(ApiError::invalid_request("moved").with_param("reason", MODE_CHANGED));
        }
        if let (ChatAction::Answer { card, .. }, Some(expected)) = (&command.action, &checked.card)
            && now
                .and_then(|now| now.waiting(card))
                .is_some_and(|waiting| waiting.card.ask != *expected)
        {
            return Err(ApiError::invalid_request("moved").with_param("reason", CARD_CHANGED));
        }
        state.commands.push((viewer.clone(), command));
        Ok(state.results.pop_front().unwrap_or(ChatCommandResult::Done))
    }

    async fn seen(&self, _chat: &ChatRef) -> Result<(), ApiError> {
        self.called("seen");
        Ok(())
    }

    async fn current(&self, chat: &ChatRef) -> Option<ChatState> {
        let mut state = self.state();
        if let Some(stale) = state.stale.pop_front() {
            return Some(stale);
        }
        state.current.get(chat).cloned()
    }

    async fn provider_of(&self, chat: &ChatRef) -> Provider {
        let state = self.state();
        let current = state.current.get(chat);
        current.map_or(Provider::Claude, |current| current.provider)
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.changes.subscribe()
    }

    async fn desktop(&self, _chat: &ChatRef) -> Option<ChatDesktop> {
        self.called("desktop");
        self.state().desktop.clone()
    }

    async fn desktop_changes(&self, _chat: &ChatRef) -> Option<Box<dyn DesktopFeed>> {
        let changed = self.desktop_changed.subscribe();
        self.state()
            .desktop
            .is_some()
            .then(|| Box::new(DesktopChanged(changed)) as Box<dyn DesktopFeed>)
    }

    async fn refresh(
        &self,
        _viewer: &PhoneViewer,
        _chat: &ChatRef,
        what: DesktopRefresh,
    ) -> Result<(), ApiError> {
        self.state().refreshed.push(what);
        Ok(())
    }

    async fn task_tail(&self, _chat: &ChatRef, task: &str) -> Option<String> {
        self.state().tails.get(task).cloned()
    }

    async fn control(
        &self,
        _viewer: &PhoneViewer,
        _chat: &ChatRef,
        key: String,
        action: DesktopAction,
    ) -> Result<(), ApiError> {
        self.called("control");
        self.doing.control(key, action).await
    }

    async fn files(&self, _chat: &ChatRef, _query: &str) -> Result<Vec<String>, ApiError> {
        self.called("files");
        self.doing.files().await
    }

    async fn end(&self, chat: &ChatRef) -> Result<(), ApiError> {
        self.called("end");
        self.doing.end(chat).await
    }

    async fn branch(&self, branch: PhoneBranch, mode_for: ModeFor) -> Result<Branched, ApiError> {
        self.called("branch");
        self.doing.branch(branch, mode_for).await
    }

    async fn start_in_worktree(
        &self,
        _viewer: &PhoneViewer,
        start: StartChat,
        worktree: WorktreeLaunch,
    ) -> Result<ChatStarted, ApiError> {
        self.called("startInWorktree");
        self.doing.start_in_worktree(start, worktree);
        Ok(ChatStarted {
            chat: chat(),
            host: None,
        })
    }

    fn live_folders(&self, _account: InstanceId) -> Vec<String> {
        self.doing.live_folders()
    }

    async fn ask_in_folder(
        &self,
        _account: InstanceId,
        folder: &str,
        question: ChatQuestion,
    ) -> Option<Result<BridgeMessage, ApiError>> {
        self.called("ask");
        self.doing.ask_in_folder(folder, question).await
    }
}
