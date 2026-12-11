//! What the computer implements for the dispatcher: one method per thing a phone may ask, each
//! answering at once.

use cm_chat_proto::{
    ChatCommandResult, ChatHello, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage,
    ChatItemsQuery, ChatListPage, ChatListQuery, ChatOpened, ChatStarted, CloseChat, ItemTextPage,
    ItemTextQuery, MarkChatSeen, OpenChat,
};

use crate::api::accounts::{
    AccountDetail, AccountStop, AccountsOverview, GetAccountDetail, StopAccount,
};
use crate::api::avatar::{AccountAvatar, AccountAvatarQuery};
use crate::api::chat::WatchChatPanel;
use crate::api::command::PhoneCommand;
use crate::api::computer::{Account, ComputerInfo, StartAccount};
use crate::api::conversation::{
    ChatResumed, FolderList, ListFolders, ResumeConversation, StartConversation, Visible,
};
use crate::api::crew::{
    BeginCrewImage, CrewImageAdded, CrewProject, FollowCrewTask, SetCrewMemberImage,
};
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::list::WatchList;
use crate::api::method::{ApiRequest, ApiResponse, Method};
use crate::api::notification::NotificationPrefs;
use crate::api::options::{AccountOptions, AccountOptionsQuery};
use crate::api::terminal::{
    OpenChatTerminal, PressTerminalKeys, SendToTerminal, SizeChatTerminal, TerminalOpening,
};
use crate::api::upload::{BeginImage, UploadedCrewImage, UploadedImage};

/// What the daemon does for one phone. Each method answers at once; whatever takes longer
/// reports through the streams. The [`Dispatcher`] has read the request strictly and checked the
/// phone's switches and rates before it calls; the daemon still checks what only it knows, such
/// as that a model or a mode is one the conversation offers and that an option is the card's.
pub trait Computer {
    /// `methods` and `capabilities` are the dispatcher's to fill in, and it leaves the accounts
    /// out for a phone that may not view. `chat.viewer` is this phone as the conversations'
    /// other viewers see it: its id and the name it paired with. `chat.capabilities` and
    /// `features` hold what the computer serves of [`Capability::PHONE`](cm_chat_proto::Capability::PHONE)
    /// and [`PhoneFeature`](crate::api::PhoneFeature) as well: the dispatcher keeps only what the
    /// phone asked for ([`Dispatcher::complete_description`](super::Dispatcher::complete_description)).
    fn describe(&mut self, hello: &ChatHello) -> Result<ComputerInfo, ApiError>;
    /// Whether the computer serves `method`: `computer.get` lists only those, and the
    /// dispatcher refuses any other with `unsupported{notYet}` before it counts or reads it.
    fn serves(&self, method: Method) -> bool {
        let _ = method;
        true
    }
    /// What `computer.get` gave this session beyond the first version, once the dispatcher
    /// settled it: what to send it, and what to take from it, from now on.
    fn granted(&mut self, granted: &Granted) {
        let _ = granted;
    }
    fn watch_computer(&mut self) -> Result<(), ApiError>;
    fn start_account(&mut self, request: StartAccount) -> Result<Account, ApiError>;
    fn list_folders(&mut self, request: ListFolders) -> Result<FolderList, ApiError>;
    fn list_chats(&mut self, query: ChatListQuery) -> Result<ChatListPage, ApiError>;
    /// Registers this phone as one of the conversation's viewers. It comes again for an open
    /// conversation after a gap, with `after`: answer as for any other.
    fn open_chat(&mut self, request: OpenChat) -> Result<ChatOpened, ApiError>;
    fn close_chat(&mut self, request: CloseChat) -> Result<(), ApiError>;
    fn chat_items(&mut self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError>;
    /// [`limits::item_text_page`](crate::api::limits::item_text_page) cuts the page.
    fn item_text(&mut self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError>;
    /// [`limits::image_chunk`](crate::api::limits::image_chunk) cuts the piece.
    fn chat_image(&mut self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError>;
    /// Must refuse with [`check_in_mode`](crate::api::check_in_mode) where the conversation carries
    /// the command out, against its mode and this phone's switches at that moment, in the same
    /// step as it carries it out: a phone without full access may not keep Claude going where it
    /// runs commands without asking (`auto`, `bypass`), nor one without the switch to answer
    /// where it changes files without asking (`acceptEdits`). An answer with `seen` lands only
    /// on the card the notification of that digest showed, unchanged since. An `unqueue` back
    /// into the box takes the message out only when
    /// [`limits::withdrawal_fits`](crate::api::limits::withdrawal_fits).
    fn command(&mut self, command: PhoneCommand) -> Result<ChatCommandResult, ApiError>;
    /// `chat.seen`: the person saw the conversation on this phone.
    fn mark_seen(&mut self, request: MarkChatSeen) -> Result<(), ApiError>;
    /// The folder id must be one `list_folders` offered. Must refuse with
    /// [`check_start_mode`](crate::api::check_start_mode) for the mode the conversation would start
    /// in: the one asked for, or the account's own default when none is.
    fn start_chat(&mut self, request: StartConversation) -> Result<ChatStarted, ApiError>;
    /// Before an upload begins, such as to check that the account exists.
    fn begin_image(&mut self, request: &BeginImage) -> Result<(), ApiError>;
    /// A finished upload, to keep for a message.
    fn add_image(&mut self, image: UploadedImage) -> Result<ChatImageAdded, ApiError>;
    fn set_visible(&mut self, request: Visible) -> Result<(), ApiError>;
    fn set_notifications(&mut self, prefs: NotificationPrefs) -> Result<(), ApiError>;
    /// Remove this phone's pairing; then [`Dispatcher::part`] with `removed`.
    fn forget(&mut self) -> Result<(), ApiError>;
    /// What a new conversation of the account may start with. The dispatcher marks each mode
    /// for this phone. A computer that does not say answers with none, and the phone offers
    /// only the defaults.
    fn account_options(
        &mut self,
        request: AccountOptionsQuery,
    ) -> Result<AccountOptions, ApiError> {
        let _ = request;
        Ok(AccountOptions::default())
    }
    /// Every account and the computer. A computer that does not serve the overview leaves it
    /// out of its methods, so a phone never calls it there.
    fn accounts_overview(&mut self) -> Result<AccountsOverview, ApiError> {
        Err(ApiError::unsupported("accounts"))
    }
    /// From now on, the overview's changes go out on the stream the dispatcher opened, at most
    /// one an account a second; nothing is gathered for a phone that does not watch.
    fn watch_accounts(&mut self) -> Result<(), ApiError> {
        Err(ApiError::unsupported("accounts"))
    }
    fn unwatch_accounts(&mut self) {}
    /// Measures what the account's Linux uses now, for this request only.
    fn account_detail(&mut self, request: GetAccountDetail) -> Result<AccountDetail, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("accounts"))
    }
    /// Must check `request.seen` against what a stop would end in the same step as it stops,
    /// so that nothing the phone did not show is ended: answer [`AccountStop::Changed`] and
    /// stop nothing when it differs. Must record the stop.
    fn stop_account(&mut self, request: StopAccount) -> Result<AccountStop, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("accounts"))
    }
    /// `account.avatar`: only an account this phone is shown, its picture made small by the
    /// computer itself. A computer that does not say answers that there is none.
    fn account_avatar(&mut self, request: AccountAvatarQuery) -> Result<AccountAvatar, ApiError> {
        let _ = request;
        Ok(AccountAvatar::none())
    }
    /// `chat.resume`: must start the conversation only under the account it belongs to and in a
    /// folder that account may start in now, as `start_chat` checks; in the mode
    /// [`resume_mode`](crate::api::resume_mode) gives for this phone; never a second `claude` for it.
    /// A computer that does not take conversations up leaves it out of its methods.
    fn resume_chat(&mut self, request: ResumeConversation) -> Result<ChatResumed, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("resume"))
    }
    /// Every request about 協作 but the streams' and the uploads', which have methods of their
    /// own below; the answer is the request's own. Must check what only the computer knows, must
    /// name folders by the ids it gave alone, and must record every action. A computer that does
    /// not serve 協作 leaves its methods out.
    fn crew(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    /// From now on 協作's changes go out on the stream the dispatcher opened, as `crew.watch`
    /// says; nothing is gathered for a phone that does not watch.
    fn watch_crew(&mut self) -> Result<(), ApiError> {
        Err(ApiError::unsupported("crew"))
    }
    fn unwatch_crew(&mut self) {}
    /// What the task adds to its transcript from now on goes out on the stream the dispatcher
    /// opened; it comes again after a gap.
    fn follow_task(&mut self, request: &FollowCrewTask) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    fn unfollow_task(&mut self, task: &str) {
        let _ = task;
    }
    /// Before an upload for 協作 begins, such as to check that its owner exists.
    fn begin_crew_image(&mut self, request: &BeginCrewImage) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("crew"))
    }
    /// A finished upload, to keep for a message to its owner.
    fn add_crew_image(&mut self, image: UploadedCrewImage) -> Result<CrewImageAdded, ApiError> {
        let _ = image;
        Err(ApiError::unsupported("crew"))
    }
    /// `crew.setMemberImage`, with the picture its upload held.
    fn set_member_image(
        &mut self,
        request: SetCrewMemberImage,
        picture: Option<UploadedCrewImage>,
    ) -> Result<CrewProject, ApiError> {
        let _ = (request, picture);
        Err(ApiError::unsupported("crew"))
    }
    /// Every request about an account's list but its stream's; the answer is the request's own.
    /// Must read and change the list with the computer's own rules and store, must name
    /// projects by the ids it gave alone, must check `list.start`'s mode as `start_chat` does,
    /// and must record every change. A computer that does not serve the list leaves its methods
    /// out.
    fn list(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let _ = request;
        Err(ApiError::unsupported("list"))
    }
    /// From now on the changes of the list `request` names go out on the stream the dispatcher
    /// opened, in place of any other list's; nothing is gathered for a phone that does not
    /// watch.
    fn watch_list(&mut self, request: &WatchList) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported("list"))
    }
    fn unwatch_list(&mut self) {}
    /// Every request about a conversation the second phone version added but the panel's
    /// stream: tool details, the panel, settings, background tasks, files, branches, ending,
    /// worktrees; the answer is the request's own. What each needs of the conversation as it
    /// stands, the computer checks again as it acts (`remote.md`, 第二期契約).
    fn chat(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// From now on the panel of the conversation `request` names goes out on the stream the
    /// dispatcher opened, in place of any other's; nothing is gathered for a phone that does
    /// not watch.
    fn watch_panel(&mut self, request: &WatchChatPanel) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    fn unwatch_panel(&mut self) {}
    /// `chatTerminal.open`: follows the terminal of the conversation `request` names for this
    /// session, without becoming one of its viewers and without resizing it. Must refuse one this
    /// phone may not see, one whose terminal it does not hold (`unsupported{notHosted}`), and
    /// past the phone's or its own limit (`busy{terminals}`). The dispatcher numbers the stream;
    /// the first event sent on it is a `screen`. Asked again for the same conversation, it
    /// answers with the same terminal. A computer that does not serve the terminal leaves its
    /// methods out.
    fn open_terminal(&mut self, request: OpenChatTerminal) -> Result<TerminalOpening, ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// The session follows `terminal` no more: it closed it, or it ended.
    fn close_terminal(&mut self, terminal: &str) {
        let _ = terminal;
    }
    /// `chatTerminal.resync` of a terminal the session follows: the next event of its stream is
    /// a fresh `screen`.
    fn resync_terminal(&mut self, terminal: &str) -> Result<(), ApiError> {
        let _ = terminal;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// `chatTerminal.keys` of a terminal the session follows. In the same step as it writes to
    /// the terminal, must check again this phone's switches at that moment, that the opening is
    /// still followed, that `generation` is the terminal's (`busy{terminalChanged}`), and that
    /// `n` is past the last taken (then it presses nothing and answers as done); and must wait
    /// while it reads the screen itself, at most
    /// [`TERMINAL_SCREEN_WAIT`](crate::api::limits::TERMINAL_SCREEN_WAIT) (`busy{screenBusy}`).
    /// Must record how many keys.
    fn press_terminal_keys(&mut self, request: PressTerminalKeys) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// `chatTerminal.send`: as `press_terminal_keys`, and once per `key`; the text goes in as
    /// one bracketed paste (`busy{noPaste}` while the program has it off). Must record it
    /// without the text.
    fn send_to_terminal(&mut self, request: SendToTerminal) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// `chatTerminal.size` of a terminal the session follows: the terminal takes the size, at
    /// most a few times a second and the last one last, and it is this phone's until another
    /// phone or the computer's pane takes it. Never refused for the screen being read: the size
    /// waits for that instead.
    fn size_terminal(&mut self, request: SizeChatTerminal) -> Result<(), ApiError> {
        let _ = request;
        Err(ApiError::unsupported(NOT_YET))
    }
    /// `chatTerminal.release` of a terminal the session follows: the phone no longer holds its
    /// size. Closing it, its end and the session's end do the same.
    fn release_terminal(&mut self, terminal: &str) {
        let _ = terminal;
    }
}

/// What a computer answers for a method of this contract it does not serve yet.
pub const NOT_YET: &str = "notYet";
