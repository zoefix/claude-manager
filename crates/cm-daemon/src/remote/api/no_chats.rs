//! For tests of the connection alone: a [`Chats`] where no conversation runs.

use async_trait::async_trait;
use cm_chat_proto::{
    AddChatImage, ChatCommand, ChatCommandResult, ChatImageAdded, ChatImageChunk, ChatImageQuery,
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatListPage, ChatListQuery, ChatOpened, ChatRef,
    ChatStarted, ItemTextPage, ItemTextQuery, OpenChat, StartChat,
};
use cm_model::Provider;
use cm_proto::ApiError;
use tokio::sync::broadcast;

use super::chats::{ChatChange, ChatFeed, ChatState, Chats, Checked, PhoneViewer};

/// For tests of the connection alone: no conversation runs, and every request says so.
pub(crate) struct NoChats(broadcast::Sender<ChatChange>);

impl NoChats {
    pub(crate) fn new() -> Self {
        Self(broadcast::channel(1).0)
    }
}

fn not_running() -> ApiError {
    ApiError::invalid_request("the daemon does not run this conversation")
        .with_param("reason", "unsupported")
}

#[async_trait]
impl Chats for NoChats {
    async fn open(
        &self,
        _viewer: &PhoneViewer,
        _request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        Err(not_running())
    }

    async fn list(&self, _query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        Ok(ChatListPage {
            live: Vec::new(),
            recent: Vec::new(),
            cursor: None,
        })
    }

    async fn items(
        &self,
        _viewer: &PhoneViewer,
        _query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        Err(not_running())
    }

    async fn item_text(
        &self,
        _viewer: &PhoneViewer,
        _query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        Err(not_running())
    }

    async fn item(&self, _chat: &ChatRef, _item: &str) -> Option<ChatItem> {
        None
    }

    async fn provider_of(&self, _chat: &ChatRef) -> Provider {
        Provider::Claude
    }

    async fn image(&self, _query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        Err(not_running())
    }

    fn add_image(
        &self,
        _viewer: &PhoneViewer,
        _image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        Err(not_running())
    }

    async fn start(
        &self,
        _viewer: &PhoneViewer,
        _start: StartChat,
    ) -> Result<ChatStarted, ApiError> {
        Err(not_running())
    }

    async fn command(
        &self,
        _viewer: &PhoneViewer,
        _command: ChatCommand,
        _checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        Err(not_running())
    }

    async fn seen(&self, _chat: &ChatRef) -> Result<(), ApiError> {
        Err(not_running())
    }

    async fn current(&self, _chat: &ChatRef) -> Option<ChatState> {
        None
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.0.subscribe()
    }
}
