//! The chat service as the remote methods see it: the in-process interface of stage2.md §2
//! (`ChatService`), cut down to what a phone uses; [`super::chat_service`] is the daemon's.
//! Errors are the local protocol's, as the service gives them; [`super::errors`] turns them
//! into what a phone may read.

pub(crate) use crate::chat::{
    BranchWay, Branched, BranchedDraft, ModeFor, PhoneBranch, PhoneTakeUp, TakenUp, TerminalHost,
    WorktreeLaunch,
};
use async_trait::async_trait;
pub(crate) use cm_chat::conversation::Checked;
pub(crate) use cm_chat::wire::BridgeMessage;
use cm_chat_proto::desktop::{ChatDesktop, DesktopAction, DesktopRefresh};
use cm_chat_proto::{
    AddChatImage, Capability, Card, CardState, ChatCommand, ChatCommandResult, ChatControls,
    ChatEventBatch, ChatImage, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItem,
    ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage, ChatListQuery, ChatOpened, ChatRef,
    ChatStarted, ChatStatus, InstanceId, ItemTextPage, ItemTextQuery, OpenChat, StartChat,
    ViewerRef,
};
use cm_model::Provider;
use cm_proto::ApiError;
pub(crate) use cm_proto::chat_desktop::ChatQuestion;
use tokio::sync::broadcast;

use crate::remote::secrets::PhoneId;

/// A phone as one of a conversation's viewers (`Viewer::Phone{phone}`): its answers to cards
/// carry its id and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhoneViewer {
    pub(crate) phone: PhoneId,
    pub(crate) name: String,
    /// What the chat contract lets it ask; full access only with the phone's switch.
    pub(crate) capabilities: Vec<Capability>,
}

impl PhoneViewer {
    pub(crate) fn id(&self) -> String {
        format!("phone-{}", self.phone)
    }

    pub(crate) fn reference(&self) -> ViewerRef {
        let name = cm_chat_proto::limits::cut_chars(
            &self.name,
            cm_chat_proto::limits::MAX_VIEWER_NAME_CHARS,
        );
        ViewerRef {
            id: self.id(),
            name: (!name.is_empty()).then(|| name.to_owned()),
        }
    }
}

/// What the chat contract gives a phone: version 1 without slash commands, and full access
/// only when the person at the computer turned it on for this phone.
pub(crate) fn viewer_capabilities(full_access: bool) -> Vec<Capability> {
    Capability::V1
        .iter()
        .copied()
        .filter(|capability| full_access || *capability != Capability::FullAccess)
        .collect()
}

/// What changed, as the service broadcasts it.
pub(crate) use crate::chat::ChatChange;

/// A conversation as it stands now, for the checks only the computer can make: its mode and
/// models, the cards that wait and the queue.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChatState {
    pub(crate) title: String,
    pub(crate) provider: Provider,
    /// The folder it works in, as this computer names it.
    pub(crate) folder: String,
    pub(crate) status: ChatStatus,
    pub(crate) controls: ChatControls,
    /// Every card still waiting, by its item's id.
    pub(crate) cards: Vec<WaitingCard>,
    /// The cards it holds that no longer wait (answered, handed to the terminal, given up), by
    /// their items' ids: an answer to one only hears how it stands, and who answered first.
    pub(crate) settled: Vec<String>,
    /// The queued messages, whole: a viewer's queue shows only their first characters.
    pub(crate) queued: Vec<QueuedWhole>,
    /// One line of what the last turn came to, or why it failed; `None` when unknown.
    pub(crate) last_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WaitingCard {
    pub(crate) id: String,
    pub(crate) card: Card,
    /// When it began to wait, as its item says.
    pub(crate) since: Option<cm_chat_proto::Timestamp>,
}

/// A queued message as the service holds it, for what taking it back would answer.
#[derive(Clone, PartialEq)]
pub(crate) struct QueuedWhole {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) images: Vec<ChatImage>,
}

impl std::fmt::Debug for QueuedWhole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedWhole")
            .field("id", &self.id)
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl ChatState {
    /// The card `id`, while it still waits.
    pub(crate) fn waiting(&self, id: &str) -> Option<&WaitingCard> {
        self.cards
            .iter()
            .find(|waiting| waiting.id == id && matches!(waiting.card.state, CardState::Pending))
    }

    /// Whether the card `id` was there and no longer waits.
    pub(crate) fn is_settled(&self, id: &str) -> bool {
        self.settled.iter().any(|settled| settled == id)
    }

    /// The newest card the conversation waits for; what is asked in passing holds nothing up.
    pub(crate) fn first_card(&self) -> Option<&WaitingCard> {
        self.cards
            .iter()
            .rev()
            .find(|waiting| waiting.card.is_waited_for())
    }
}

/// What a viewer is pushed after it opened a conversation (the phone's share of the service's
/// `ChatPush`: the desktop's own pushes never reach a phone).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChatPush {
    Opened(ChatOpened),
    Events(ChatEventBatch),
    /// `/clear`: the conversation went on as `chat`; its log ended with `cleared`.
    Followed {
        chat: ChatRef,
    },
    /// The viewer fell behind and is let go: open again after `next - 1`.
    Lagged {
        next: u64,
    },
}

/// A viewer's hold on one conversation. Dropping it is the viewer leaving.
#[async_trait]
pub(crate) trait ChatFeed: Send {
    /// The next push; `None` once the conversation ended for this viewer.
    async fn next(&mut self) -> Option<ChatPush>;
}

/// Wakes each time what the computer's app shows beside one conversation may have changed.
#[async_trait]
pub(crate) trait DesktopFeed: Send {
    /// True after a change; false once the conversation no longer runs as it did (ended,
    /// rebuilt, gone on under another name): ask [`Chats::desktop_changes`] again.
    async fn changed(&mut self) -> bool;
}

/// The chat service's in-process interface, as far as phones use it. What it gives a viewer is
/// redacted for it; [`super::shown`] decides again what reaches the phone.
#[async_trait]
pub(crate) trait Chats: Send + Sync {
    /// `chat.open`: registers `viewer` and gives what it lacks.
    async fn open(
        &self,
        viewer: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError>;
    async fn list(&self, query: ChatListQuery) -> Result<ChatListPage, ApiError>;
    /// Without what `viewer` is not given.
    async fn items(
        &self,
        viewer: &PhoneViewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError>;
    /// Only the texts `viewer` may read whole.
    async fn item_text(
        &self,
        viewer: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError>;
    /// Item `item` as it is now, for what may be read of it; `None` when only Claude Code's
    /// record has it, where its id says what it is. In process only: nothing of it goes to a
    /// phone.
    async fn item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem>;
    async fn image(&self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError>;
    fn add_image(
        &self,
        viewer: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError>;
    async fn start(&self, viewer: &PhoneViewer, start: StartChat) -> Result<ChatStarted, ApiError>;
    /// Carried out only while the conversation still stands as `checked` says, in the same
    /// step; otherwise refused with `reason: modeChanged` or `cardChanged`.
    async fn command(
        &self,
        viewer: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError>;
    /// `chat.seen`.
    async fn seen(&self, chat: &ChatRef) -> Result<(), ApiError>;
    /// Whether it is 協作's: 駕駛員's, or a member's.
    fn is_crews(&self, chat: &ChatRef) -> bool {
        let _ = chat;
        false
    }
    /// Whether [`Self::is_crews`] can be told yet: not while the daemon starts.
    fn are_crews_known(&self) -> bool {
        true
    }
    /// The live conversation as it stands; `None` when it is not live.
    async fn current(&self, chat: &ChatRef) -> Option<ChatState>;
    /// Whom `chat` is with, live or not.
    async fn provider_of(&self, chat: &ChatRef) -> Provider;
    /// Why a command to `chat`, which [`Self::current`] found not live, is not carried out: it
    /// runs where only that place sends to it (`busy`, `inUse`), it ended, or it is not known.
    async fn not_live(&self, chat: &ChatRef) -> ApiError {
        let _ = chat;
        ApiError::not_found("conversation", "?")
    }
    /// `chat.resume`: takes up again the conversation `take_up` names, which runs nowhere, in
    /// the mode `mode_for` gives for the one it last ran in. One the service runs already comes
    /// back as it is, for the caller to send the message to.
    async fn resume(
        &self,
        viewer: &PhoneViewer,
        take_up: PhoneTakeUp,
        mode_for: ModeFor,
    ) -> Result<TakenUp, ApiError> {
        let _ = (viewer, take_up, mode_for);
        Err(
            ApiError::invalid_request("conversations are not taken up here")
                .with_param("reason", "unsupported"),
        )
    }
    /// Every change from now on.
    fn subscribe(&self) -> broadcast::Receiver<ChatChange>;
    /// The account's live conversations, as `chat.list` gives them.
    fn live(&self, _account: InstanceId) -> Vec<ChatListEntry> {
        Vec::new()
    }
    /// Every conversation of 協作's the person sees from now on, which no list shows.
    fn subscribe_crews_seen(&self) -> Option<broadcast::Receiver<ChatRef>> {
        None
    }

    // What a phone of the second contract version reads beside a conversation (P1).

    /// Item `item` whole, as memory or else the record holds it: what `chat.toolDetail` reads.
    /// In process only, as [`Self::item`].
    async fn whole_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.item(chat, item).await
    }
    /// What the computer's app shows beside `chat` now; `None` when nothing runs it. In process
    /// only: [`super::panel`] makes a phone's panel of it field by field.
    async fn desktop(&self, chat: &ChatRef) -> Option<ChatDesktop> {
        let _ = chat;
        None
    }
    /// A wake for each change of [`Self::desktop`]; `None` when nothing runs `chat`.
    async fn desktop_changes(&self, chat: &ChatRef) -> Option<Box<dyn DesktopFeed>> {
        let _ = chat;
        None
    }
    /// Has `chat` say one part of its panel again, as the computer's app does.
    async fn refresh(
        &self,
        viewer: &PhoneViewer,
        chat: &ChatRef,
        what: DesktopRefresh,
    ) -> Result<(), ApiError> {
        let _ = (viewer, chat, what);
        Err(ApiError::invalid_request("no panel here").with_param("reason", "unsupported"))
    }
    /// What background command `task` (its CLI id) has written lately, read again; `None` when
    /// it cannot be told now.
    async fn task_tail(&self, chat: &ChatRef, task: &str) -> Option<String> {
        let _ = (chat, task);
        None
    }

    // What a phone of the second contract version does beside a conversation (P2).

    /// One of the computer's own controls beside the model, or stopping a background task, as
    /// the computer's app commands it, once per `key`; what the CLI makes of it comes as an
    /// outcome of the same key in [`Self::desktop`].
    async fn control(
        &self,
        viewer: &PhoneViewer,
        chat: &ChatRef,
        key: String,
        action: DesktopAction,
    ) -> Result<(), ApiError> {
        let _ = (viewer, chat, key, action);
        Err(not_here())
    }
    /// The files of the conversation's folder whose path matches `query`, relative to it, best
    /// first, as its bridge lists them.
    async fn files(&self, chat: &ChatRef, query: &str) -> Result<Vec<String>, ApiError> {
        let _ = (chat, query);
        Err(not_here())
    }
    /// Ends a conversation the computer runs for phones; refused with `conversationInUse` and its
    /// `place` where it is open elsewhere.
    async fn end(&self, chat: &ChatRef) -> Result<(), ApiError> {
        let _ = chat;
        Err(not_here())
    }
    /// `chat.branch`, checked: the new conversation runs in `mode_for` of the copied one's mode.
    async fn branch(&self, branch: PhoneBranch, mode_for: ModeFor) -> Result<Branched, ApiError> {
        let _ = (branch, mode_for);
        Err(not_here())
    }
    /// [`Self::start`] in `worktree` of the folder's project.
    async fn start_in_worktree(
        &self,
        viewer: &PhoneViewer,
        start: StartChat,
        worktree: WorktreeLaunch,
    ) -> Result<ChatStarted, ApiError> {
        let _ = (viewer, start, worktree);
        Err(not_here())
    }
    // What a phone of the third contract version follows (`chatTerminal`).

    /// The host whose terminal runs `chat`'s `claude`, for a phone to follow as the daemon reads
    /// it. In process only: what reaches the phone is the remote methods' to decide.
    async fn terminal_host(&self, chat: &ChatRef) -> TerminalHost {
        let _ = chat;
        TerminalHost::NotLive
    }

    /// The folders the account's live conversations work in, each once.
    fn live_folders(&self, account: InstanceId) -> Vec<String> {
        let _ = account;
        Vec::new()
    }
    /// What the bridge of a conversation of `account` that works in `folder`, or under it, ends
    /// its answer to `question` with; `None` when nothing runs there. A question about the
    /// folder's repository and its worktrees.
    async fn ask_in_folder(
        &self,
        account: InstanceId,
        folder: &str,
        question: ChatQuestion,
    ) -> Option<Result<BridgeMessage, ApiError>> {
        let _ = (account, folder, question);
        None
    }
}

/// What a [`Chats`] that does not do something of the second contract version answers.
fn not_here() -> ApiError {
    ApiError::invalid_request("not here").with_param("reason", "unsupported")
}

/// The reasons the service gives when a command no longer stands as it was checked.
pub(crate) const MODE_CHANGED: &str = "modeChanged";
pub(crate) const CARD_CHANGED: &str = "cardChanged";
