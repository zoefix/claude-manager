//! What serves a paired phone once its session is established: the remote methods. The
//! subsystem decodes requests with `cm_remote`'s [`Dispatcher`](cm_remote::api::Dispatcher),
//! which checks the phone's switches and rates and then calls the [`PhoneSession`]; it sends
//! the answers and whatever events the session has, and tells it when the session ends.
//!
//! A method that has to wait (on the chat service, the daemon's accounts) leaves its work for
//! later ([`PhoneSession::defer`]); its answer comes back through [`PhoneSession::take_finished`]
//! after a [`Wake`]. The remote methods are in `remote/api/`; [`Unsupported`] only describes the
//! computer, for tests of the connection alone.

use std::sync::Arc;

#[cfg(test)]
use cm_chat_proto::{CHAT_PROTOCOL, ChatHelloReply, MIN_CHAT_PROTOCOL};
use cm_chat_proto::{
    ChatCommandResult, ChatHello, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage,
    ChatItemsQuery, ChatListPage, ChatListQuery, ChatOpened, ChatRef, ChatStarted, CloseChat,
    ItemTextPage, ItemTextQuery, MarkChatSeen, OpenChat,
};
#[cfg(test)]
use cm_remote::api::ComputerPlatform;
use cm_remote::api::{
    Account, AccountOptions, AccountOptionsQuery, ApiError, ApiResponse, BeginImage, Computer,
    ComputerInfo, FolderList, ListFolders, NotificationPrefs, PhoneCapabilities, PhoneCommand,
    StartAccount, StartConversation, Streams, UploadedImage, Visible,
};
use cm_remote::{DeviceId, Message, Request, RequestId};
use tokio::sync::Notify;

use super::api::ChatFeed;
use super::secrets::PhoneId;
use super::store::Keep;

/// Who a session is for. The phone's switches are not here: they change while the session
/// lasts, and [`PhoneSession::allow`] gives the ones that hold before every request.
#[derive(Clone)]
pub(crate) struct SessionContext {
    pub(crate) phone: PhoneId,
    #[allow(dead_code, reason = "kept for the logs of a later stage")]
    pub(crate) device: DeviceId,
    /// As the person at the computer named it.
    pub(crate) name: String,
    /// The agreed protocol version.
    #[allow(dead_code, reason = "one version so far")]
    pub(crate) version: u16,
    /// Where the session's actions are recorded.
    pub(crate) keep: Keep,
}

/// Wakes the subsystem to collect [`PhoneSession::take_events`]; cheap to call often.
#[derive(Clone)]
pub(crate) struct Wake(pub(crate) Arc<Notify>);

impl Wake {
    pub(crate) fn wake(&self) {
        self.0.notify_one();
    }
}

/// Makes the handler of each established session.
pub(crate) trait PhoneServices: Send {
    fn open(&mut self, context: &SessionContext, wake: Wake) -> Box<dyn PhoneSession>;
}

/// A deferred method's answer, before the subsystem sends it.
pub(crate) enum Answer {
    Ready(Box<ApiResponse>),
    /// `chat.open`: the subsystem numbers the stream, then hands the feed back with
    /// [`PhoneSession::attach`].
    Opened {
        chat: ChatRef,
        epoch: String,
        opened: ChatOpened,
        feed: Box<dyn ChatFeed>,
    },
    /// `computer.get`: the subsystem adds the methods and the switches.
    Described(ComputerInfo),
    /// `chatTerminal.open`: the subsystem numbers the stream, then hands the opening back with
    /// [`PhoneSession::attach_terminal`].
    TerminalOpened {
        chat: ChatRef,
        opening: cm_remote::api::TerminalOpening,
        ready: Box<super::api::terminal::Ready>,
    },
}

impl Answer {
    pub(crate) fn ready(response: ApiResponse) -> Self {
        Self::Ready(Box::new(response))
    }
}

pub(crate) struct Finished {
    pub(crate) id: RequestId,
    pub(crate) result: Result<Answer, ApiError>,
}

/// One established session's handler: the remote methods, and the events they produce.
pub(crate) trait PhoneSession: Computer + Send {
    /// The phone's switches as they stand now, before each request and whenever they change.
    fn allow(&mut self, _capabilities: &PhoneCapabilities) {}

    /// Whether the request just served left work for later, which now runs under `id`.
    fn defer(&mut self, _id: RequestId) -> bool {
        false
    }

    /// Deferred requests that are done.
    fn take_finished(&mut self) -> Vec<Finished> {
        Vec::new()
    }

    /// A conversation the phone opened is followed from now on.
    fn attach(&mut self, _chat: ChatRef, _epoch: String, _feed: Box<dyn ChatFeed>) {}

    /// The dispatcher refused `request` before the session saw it.
    fn refused(&mut self, _request: &Request) {}

    /// Events ready to go out, numbered through `streams`; `queued_bytes` wait in the channel
    /// already. Called after [`Wake::wake`] and after every request.
    fn take_events(&mut self, _streams: &mut Streams, _queued_bytes: usize) -> Vec<Message> {
        Vec::new()
    }

    /// `chats` are no longer viewed through this session: drop their viewer registrations.
    fn release(&mut self, _chats: Vec<ChatRef>) {}

    /// A terminal the phone opened is followed from now on.
    fn attach_terminal(&mut self, _ready: super::api::terminal::Ready) {}

    /// `terminals` are no longer followed through this session: their streams ended.
    fn close_terminals(&mut self, _terminals: Vec<String>) {}

    /// Whether `forget` succeeded, so the subsystem removes the phone.
    fn is_forgotten(&self) -> bool {
        false
    }
}

/// For tests of the connection alone: the computer's own description, and "not supported" for
/// everything else.
#[cfg(test)]
pub(crate) struct Unsupported {
    name: String,
}

#[cfg(test)]
impl Unsupported {
    pub(crate) fn new(name: String) -> Self {
        Self { name }
    }
}

#[cfg(test)]
impl PhoneServices for Unsupported {
    fn open(&mut self, _context: &SessionContext, _wake: Wake) -> Box<dyn PhoneSession> {
        Box::new(Self {
            name: self.name.clone(),
        })
    }
}

#[cfg(test)]
impl PhoneSession for Unsupported {}

#[cfg(test)]
fn unsupported<T>(what: &str) -> Result<T, ApiError> {
    Err(ApiError::Unsupported {
        what: what.to_owned(),
    })
}

#[cfg(test)]
impl Computer for Unsupported {
    fn describe(&mut self, _hello: &ChatHello) -> Result<ComputerInfo, ApiError> {
        Ok(ComputerInfo {
            name: self.name.clone(),
            platform: if cfg!(windows) {
                ComputerPlatform::Windows
            } else {
                ComputerPlatform::Mac
            },
            app_version: cm_proto::VERSION.to_owned(),
            chat: ChatHelloReply {
                protocol: CHAT_PROTOCOL,
                min_protocol: MIN_CHAT_PROTOCOL,
                capabilities: Vec::new(),
                viewer: None,
            },
            methods: Vec::new(),
            capabilities: PhoneCapabilities::none(),
            accounts: Vec::new(),
            features: Vec::new(),
        })
    }

    fn watch_computer(&mut self) -> Result<(), ApiError> {
        unsupported("computer.watch")
    }

    fn start_account(&mut self, _request: StartAccount) -> Result<Account, ApiError> {
        unsupported("account.start")
    }

    fn list_folders(&mut self, _request: ListFolders) -> Result<FolderList, ApiError> {
        unsupported("folder.list")
    }

    fn list_chats(&mut self, _query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        unsupported("chat.list")
    }

    fn open_chat(&mut self, _request: OpenChat) -> Result<ChatOpened, ApiError> {
        unsupported("chat.open")
    }

    fn close_chat(&mut self, _request: CloseChat) -> Result<(), ApiError> {
        unsupported("chat.close")
    }

    fn chat_items(&mut self, _query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        unsupported("chat.items")
    }

    fn item_text(&mut self, _query: ItemTextQuery) -> Result<ItemTextPage, ApiError> {
        unsupported("chat.itemText")
    }

    fn chat_image(&mut self, _query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        unsupported("chat.image")
    }

    fn command(&mut self, _command: PhoneCommand) -> Result<ChatCommandResult, ApiError> {
        unsupported("chat.command")
    }

    fn mark_seen(&mut self, _request: MarkChatSeen) -> Result<(), ApiError> {
        unsupported("chat.seen")
    }

    fn start_chat(&mut self, _request: StartConversation) -> Result<ChatStarted, ApiError> {
        unsupported("chat.start")
    }

    fn begin_image(&mut self, _request: &BeginImage) -> Result<(), ApiError> {
        unsupported("image.begin")
    }

    fn add_image(&mut self, _image: UploadedImage) -> Result<ChatImageAdded, ApiError> {
        unsupported("image.finish")
    }

    fn set_visible(&mut self, _request: Visible) -> Result<(), ApiError> {
        unsupported("viewer.visible")
    }

    fn set_notifications(&mut self, _prefs: NotificationPrefs) -> Result<(), ApiError> {
        unsupported("push.setPrefs")
    }

    fn forget(&mut self) -> Result<(), ApiError> {
        unsupported("phone.forget")
    }
}

/// Lets the dispatcher, which is generic over its computer, serve a boxed session.
pub(crate) struct Served<'a>(pub(crate) &'a mut dyn PhoneSession);

impl Computer for Served<'_> {
    fn describe(&mut self, hello: &ChatHello) -> Result<ComputerInfo, ApiError> {
        self.0.describe(hello)
    }

    fn watch_computer(&mut self) -> Result<(), ApiError> {
        self.0.watch_computer()
    }

    fn start_account(&mut self, request: StartAccount) -> Result<Account, ApiError> {
        self.0.start_account(request)
    }

    fn list_folders(&mut self, request: ListFolders) -> Result<FolderList, ApiError> {
        self.0.list_folders(request)
    }

    fn list_chats(&mut self, query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        self.0.list_chats(query)
    }

    fn open_chat(&mut self, request: OpenChat) -> Result<ChatOpened, ApiError> {
        self.0.open_chat(request)
    }

    fn close_chat(&mut self, request: CloseChat) -> Result<(), ApiError> {
        self.0.close_chat(request)
    }

    fn chat_items(&mut self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        self.0.chat_items(query)
    }

    fn item_text(&mut self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError> {
        self.0.item_text(query)
    }

    fn chat_image(&mut self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.0.chat_image(query)
    }

    fn command(&mut self, command: PhoneCommand) -> Result<ChatCommandResult, ApiError> {
        self.0.command(command)
    }

    fn mark_seen(&mut self, request: MarkChatSeen) -> Result<(), ApiError> {
        self.0.mark_seen(request)
    }

    fn start_chat(&mut self, request: StartConversation) -> Result<ChatStarted, ApiError> {
        self.0.start_chat(request)
    }

    fn begin_image(&mut self, request: &BeginImage) -> Result<(), ApiError> {
        self.0.begin_image(request)
    }

    fn add_image(&mut self, image: UploadedImage) -> Result<ChatImageAdded, ApiError> {
        self.0.add_image(image)
    }

    fn set_visible(&mut self, request: Visible) -> Result<(), ApiError> {
        self.0.set_visible(request)
    }

    fn set_notifications(&mut self, prefs: NotificationPrefs) -> Result<(), ApiError> {
        self.0.set_notifications(prefs)
    }

    fn forget(&mut self) -> Result<(), ApiError> {
        self.0.forget()
    }

    // It has a default, so leaving it out would answer every phone with no options at all.
    fn account_options(
        &mut self,
        request: AccountOptionsQuery,
    ) -> Result<AccountOptions, ApiError> {
        self.0.account_options(request)
    }

    // These have defaults too, which would refuse them.
    fn accounts_overview(&mut self) -> Result<cm_remote::api::AccountsOverview, ApiError> {
        self.0.accounts_overview()
    }

    fn watch_accounts(&mut self) -> Result<(), ApiError> {
        self.0.watch_accounts()
    }

    fn unwatch_accounts(&mut self) {
        self.0.unwatch_accounts();
    }

    fn account_detail(
        &mut self,
        request: cm_remote::api::GetAccountDetail,
    ) -> Result<cm_remote::api::AccountDetail, ApiError> {
        self.0.account_detail(request)
    }

    fn stop_account(
        &mut self,
        request: cm_remote::api::StopAccount,
    ) -> Result<cm_remote::api::AccountStop, ApiError> {
        self.0.stop_account(request)
    }

    fn account_avatar(
        &mut self,
        request: cm_remote::api::AccountAvatarQuery,
    ) -> Result<cm_remote::api::AccountAvatar, ApiError> {
        self.0.account_avatar(request)
    }

    fn resume_chat(
        &mut self,
        request: cm_remote::api::ResumeConversation,
    ) -> Result<cm_remote::api::ChatResumed, ApiError> {
        self.0.resume_chat(request)
    }

    fn crew(&mut self, request: cm_remote::api::ApiRequest) -> Result<ApiResponse, ApiError> {
        self.0.crew(request)
    }

    fn watch_crew(&mut self) -> Result<(), ApiError> {
        self.0.watch_crew()
    }

    fn unwatch_crew(&mut self) {
        self.0.unwatch_crew();
    }

    fn follow_task(&mut self, request: &cm_remote::api::FollowCrewTask) -> Result<(), ApiError> {
        self.0.follow_task(request)
    }

    fn unfollow_task(&mut self, task: &str) {
        self.0.unfollow_task(task);
    }

    fn begin_crew_image(
        &mut self,
        request: &cm_remote::api::BeginCrewImage,
    ) -> Result<(), ApiError> {
        self.0.begin_crew_image(request)
    }

    fn add_crew_image(
        &mut self,
        image: cm_remote::api::UploadedCrewImage,
    ) -> Result<cm_remote::api::CrewImageAdded, ApiError> {
        self.0.add_crew_image(image)
    }

    fn set_member_image(
        &mut self,
        request: cm_remote::api::SetCrewMemberImage,
        picture: Option<cm_remote::api::UploadedCrewImage>,
    ) -> Result<cm_remote::api::CrewProject, ApiError> {
        self.0.set_member_image(request, picture)
    }

    fn list(&mut self, request: cm_remote::api::ApiRequest) -> Result<ApiResponse, ApiError> {
        self.0.list(request)
    }

    fn watch_list(&mut self, request: &cm_remote::api::WatchList) -> Result<(), ApiError> {
        self.0.watch_list(request)
    }

    fn unwatch_list(&mut self) {
        self.0.unwatch_list();
    }

    fn serves(&self, method: cm_remote::api::Method) -> bool {
        self.0.serves(method)
    }

    fn granted(&mut self, granted: &cm_remote::api::Granted) {
        self.0.granted(granted);
    }

    fn chat(&mut self, request: cm_remote::api::ApiRequest) -> Result<ApiResponse, ApiError> {
        self.0.chat(request)
    }

    fn watch_panel(&mut self, request: &cm_remote::api::WatchChatPanel) -> Result<(), ApiError> {
        self.0.watch_panel(request)
    }

    fn unwatch_panel(&mut self) {
        self.0.unwatch_panel();
    }

    fn open_terminal(
        &mut self,
        request: cm_remote::api::OpenChatTerminal,
    ) -> Result<cm_remote::api::TerminalOpening, ApiError> {
        self.0.open_terminal(request)
    }

    fn close_terminal(&mut self, terminal: &str) {
        self.0.close_terminal(terminal);
    }

    fn resync_terminal(&mut self, terminal: &str) -> Result<(), ApiError> {
        self.0.resync_terminal(terminal)
    }

    fn press_terminal_keys(
        &mut self,
        request: cm_remote::api::PressTerminalKeys,
    ) -> Result<(), ApiError> {
        self.0.press_terminal_keys(request)
    }

    fn send_to_terminal(
        &mut self,
        request: cm_remote::api::SendToTerminal,
    ) -> Result<(), ApiError> {
        self.0.send_to_terminal(request)
    }

    fn size_terminal(&mut self, request: cm_remote::api::SizeChatTerminal) -> Result<(), ApiError> {
        self.0.size_terminal(request)
    }

    fn release_terminal(&mut self, terminal: &str) {
        self.0.release_terminal(terminal);
    }
}
