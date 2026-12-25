//! A computer reduced to answers a test can predict, and one sound request for every method.
#![allow(dead_code)]

pub mod chat;
pub mod crew;
pub mod crew3;
pub mod crew4;
pub mod list;
pub mod terminal;

use std::fmt::Debug;

use cm_chat_proto::{
    Capability, ChatCommand, ChatCommandResult, ChatHello, ChatHelloReply, ChatImageAdded,
    ChatImageChunk, ChatImageQuery, ChatItemsPage, ChatItemsQuery, ChatListPage, ChatListQuery,
    ChatOpened, ChatRef, ChatStarted, CloseChat, ImageType, InstanceId, ItemTextPage,
    ItemTextQuery, MarkChatSeen, OpenChat,
};
use cm_remote::api::{
    Account, AccountAvatar, AccountAvatarQuery, AccountDetail, AccountOptions, AccountOptionsQuery,
    AccountQuota, AccountRun, AccountState, AccountStop, AccountSummary, AccountWork,
    AccountsOverview, ApiError, ApiRequest, ApiResponse, BeginCrewImage, BeginImage, CancelImage,
    ChatResumed, Computer, ComputerInfo, ComputerPlatform, ComputerSummary, CrewImageAdded,
    CrewProject, FinishImage, Folder, FolderList, FollowCrewTask, Forget, GetAccountDetail,
    GetComputer, GetOverview, ImagePart, ListFolders, Missing, ModeChoice, NotificationPrefs,
    PhoneCommand, PhoneFeature, ResumeConversation, SeenDigest, SetCrewMemberImage, StartAccount,
    StartConversation, StopAccount, StopSeen, UnwatchAccounts, UploadedCrewImage, UploadedImage,
    Visible, WatchAccounts, WatchChatPanel, WatchComputer, WatchList, limits, running_hash,
};
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
pub const SESSION: &str = "33333333-2222-4333-8444-555555555555";
pub const AT: &str = "2026-11-21T08:00:00Z";
pub const ITEM_TEXT: &str = "Claude 的完整回覆";
/// This phone as the conversations' other viewers see it.
pub const PHONE_NAME: &str = "Zoe 的 Pixel";
/// A queued message as the computer gives it back.
pub const QUEUED: &str = "等這輪結束再跑一次測試";

pub fn instance() -> InstanceId {
    INSTANCE.parse().expect("a valid id")
}

pub fn chat() -> ChatRef {
    ChatRef {
        instance: instance(),
        session: SESSION.to_owned(),
    }
}

pub fn chat_json() -> Value {
    json!({ "instance": INSTANCE, "session": SESSION })
}

/// `value` is written as `json` and read back from it unchanged.
#[track_caller]
pub fn pins<T>(value: &T, json: Value)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    assert_eq!(serde_json::to_value(value).expect("serializes"), json);
    let read: T = serde_json::from_value(json).expect("deserializes");
    assert_eq!(&read, value);
}

pub fn from_json<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("a sound value")
}

/// A PNG's signature followed by bytes that differ from one place to the next.
pub fn png(len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend((0..len.saturating_sub(8)).map(|index| (index as u8).wrapping_mul(31)));
    bytes
}

pub fn account() -> Account {
    Account {
        id: instance(),
        name: "Work".to_owned(),
        color_index: 3,
        state: AccountState::Running,
        is_startable: true,
        avatar: None,
        chat_start_blocked: None,
        has_claude: true,
        codex: None,
    }
}

/// The version of the fake computer's account picture.
pub const AVATAR_VERSION: &str = "0123456789abcdef";

pub fn snapshot() -> ChatOpened {
    from_json(json!({
        "kind": "snapshot",
        "chat": chat_json(),
        "epoch": "e1",
        "next": 4,
        "title": "修正登入頁的錯誤處理",
        "cwd": "~/Developer/app",
        "status": { "state": "idle", "isLive": true },
    }))
}

pub fn send(text: &str, images: &[&str]) -> ChatCommand {
    from_json(json!({
        "chat": chat_json(),
        "key": "k-send",
        "action": { "kind": "send", "text": text, "images": images },
    }))
}

pub fn command(action: Value) -> ChatCommand {
    from_json(json!({ "chat": chat_json(), "key": "k-1", "action": action }))
}

/// Taking up again the conversation the test knows, with a message.
pub fn resume(confirm_dangerous: bool) -> ResumeConversation {
    let mut value = json!({
        "chat": chat_json(), "key": "k-resume", "text": "接著把測試補完",
    });
    if confirm_dangerous {
        value["confirmDangerous"] = json!(true);
    }
    from_json(value)
}

pub fn start(mode: Option<&str>, confirm_dangerous: bool) -> StartConversation {
    let mut value = json!({
        "account": INSTANCE, "folder": "f1", "key": "k-start", "text": "寫 README 的安裝步驟",
    });
    if let Some(mode) = mode {
        value["mode"] = json!(mode);
    }
    if confirm_dangerous {
        value["confirmDangerous"] = json!(true);
    }
    from_json(value)
}

/// One sound request of every method, in the order of [`cm_remote::api::Method::ALL`].
pub fn sound_requests() -> Vec<ApiRequest> {
    let hello = ChatHello {
        protocol: 1,
        capabilities: Capability::V1.to_vec(),
    };
    let mut requests = vec![
        ApiRequest::GetComputer(GetComputer {
            chat: hello,
            features: Vec::new(),
        }),
        ApiRequest::WatchComputer(WatchComputer {}),
        ApiRequest::StartAccount(StartAccount {
            account: instance(),
        }),
        ApiRequest::ListFolders(ListFolders {
            account: instance(),
        }),
        ApiRequest::ListChats(ChatListQuery {
            instance: None,
            cursor: None,
            limit: Some(20),
        }),
        ApiRequest::OpenChat(OpenChat {
            chat: chat(),
            epoch: None,
            after: None,
        }),
        ApiRequest::CloseChat(CloseChat { chat: chat() }),
        ApiRequest::ChatItems(from_json(json!({ "chat": chat_json(), "cursor": "c-1" }))),
        ApiRequest::ItemText(from_json(json!({ "chat": chat_json(), "item": "i-1" }))),
        ApiRequest::ChatImage(from_json(json!({ "chat": chat_json(), "image": "img-1" }))),
        ApiRequest::Command(send("run the tests", &[]).into()),
        ApiRequest::StartChat(start(None, false)),
        ApiRequest::BeginImage(BeginImage {
            account: instance(),
            media_type: ImageType::Png,
            bytes: 100,
        }),
        ApiRequest::ImagePart(ImagePart {
            upload: "u1".to_owned(),
            offset: 0,
            data: "iVBORw0KGgo=".to_owned(),
            sha256: running_hash(b"\x89PNG\r\n\x1a\n"),
        }),
        ApiRequest::FinishImage(FinishImage {
            upload: "u1".to_owned(),
        }),
        ApiRequest::CancelImage(CancelImage {
            upload: "u1".to_owned(),
        }),
        ApiRequest::SetVisible(Visible {
            chat: Some(chat()),
            ..Visible::default()
        }),
        ApiRequest::SetNotifications(NotificationPrefs::new("zh-Hant-TW")),
        ApiRequest::Forget(Forget {}),
        ApiRequest::AccountOptions(AccountOptionsQuery {
            account: instance(),
            provider: None,
        }),
        ApiRequest::MarkSeen(MarkChatSeen { chat: chat() }),
        ApiRequest::AccountsOverview(GetOverview {}),
        ApiRequest::WatchAccounts(WatchAccounts {}),
        ApiRequest::UnwatchAccounts(UnwatchAccounts {}),
        ApiRequest::AccountDetail(GetAccountDetail {
            account: instance(),
        }),
        ApiRequest::StopAccount(StopAccount {
            account: instance(),
            seen: StopSeen {
                conversations: 1,
                sessions: 2,
            },
            key: None,
        }),
        ApiRequest::AccountAvatar(AccountAvatarQuery {
            account: instance(),
            version: Some("00000000aaaaaaaa".to_owned()),
        }),
        ApiRequest::ResumeChat(resume(false)),
    ];
    requests.extend(crew::sound_requests());
    requests.extend(list::sound_requests());
    requests.extend(chat::sound_requests());
    requests.extend(terminal::sound_requests());
    requests.extend(crew3::sound_requests());
    requests.extend(crew4::sound_requests());
    requests.sort_by_key(|request| {
        cm_remote::api::Method::ALL
            .iter()
            .position(|method| *method == request.method())
    });
    requests
}

/// What runs in the fake computer's one account.
pub fn work() -> AccountWork {
    AccountWork {
        conversations: 1,
        working: 1,
        waiting: 0,
        sessions: 2,
    }
}

/// The fake computer's one account in the overview.
pub fn summary() -> AccountSummary {
    AccountSummary {
        id: instance(),
        name: "Work".to_owned(),
        color_index: 3,
        run: AccountRun {
            state: AccountState::Running,
            since: AT.parse().unwrap(),
            step: None,
            error: None,
            needs_computer: None,
        },
        quota: AccountQuota::default(),
        work: Some(work()),
        identity: None,
        seat: None,
        proxy: None,
        start_blocked: None,
        avatar: None,
        chat_start_blocked: None,
        has_claude: true,
        codex: None,
    }
}

pub fn computer_summary() -> ComputerSummary {
    ComputerSummary {
        name: "Studio".to_owned(),
        platform: ComputerPlatform::Mac,
        app_version: "0.1.42".to_owned(),
        is_keeping_awake: false,
    }
}

/// What the fake computer offers a new conversation: every mode the chat contract names, one
/// this version cannot, and marks the dispatcher is to overwrite.
pub fn account_options() -> AccountOptions {
    use cm_chat_proto::PermissionModeId::{AcceptEdits, Auto, Bypass, Default, Plan, Unknown};
    let mut lying = ModeChoice::new(Bypass, "Bypass permissions");
    lying.is_dangerous = false;
    lying.is_allowed = true;
    AccountOptions {
        models: from_json(json!([
            { "id": "default", "label": "Default (recommended)" },
            { "id": "opus", "label": "Opus" },
        ])),
        model: Some("default".to_owned()),
        modes: vec![
            ModeChoice::new(Default, "Ask before edits"),
            ModeChoice::new(AcceptEdits, "Edit automatically"),
            ModeChoice::new(Plan, "Plan mode"),
            ModeChoice::new(Auto, "Auto mode"),
            lying,
            ModeChoice::new(Unknown, "Something newer"),
        ],
        mode: Some(AcceptEdits),
    }
}

/// As many images as a message holds, each with the largest preview.
pub fn queued_images() -> Vec<cm_chat_proto::ChatImage> {
    use base64::Engine as _;
    let preview = vec![7u8; cm_chat_proto::limits::MAX_THUMBNAIL_BYTES];
    (0..cm_chat_proto::limits::MAX_IMAGES)
        .map(|index| cm_chat_proto::ChatImage {
            id: format!("img-q{index}"),
            media_type: ImageType::Png,
            bytes: 1000,
            thumbnail: Some(base64::engine::general_purpose::STANDARD.encode(&preview)),
        })
        .collect()
}

/// Answers every request as a computer with one account and one conversation would.
#[derive(Debug, Default)]
pub struct FakeComputer {
    pub calls: Vec<&'static str>,
    pub commands: Vec<ChatCommand>,
    /// What each command said the phone's notification showed, in their order.
    pub seen: Vec<Option<SeenDigest>>,
    pub images: Vec<UploadedImage>,
    /// What was asked of 協作, and the pictures for it.
    pub crew: Vec<ApiRequest>,
    pub crew_images: Vec<UploadedCrewImage>,
    /// What was asked of the list, and which list is watched.
    pub list: Vec<ApiRequest>,
    pub watched_list: Option<WatchList>,
    /// What was asked of a conversation beyond the first version, and which panel is watched.
    pub chat: Vec<ApiRequest>,
    pub watched_panel: Option<WatchChatPanel>,
    /// Methods it does not serve, and whether it answers a conversation's request with another
    /// method's answer, as a broken computer might.
    pub unserved: Vec<cm_remote::api::Method>,
    pub is_answering_wrong: bool,
    pub visible: Option<Visible>,
    pub prefs: Option<NotificationPrefs>,
    pub is_forgotten: bool,
    /// What was asked of a terminal, and the terminals it follows for the session.
    pub terminal: Vec<ApiRequest>,
    pub terminals: Vec<String>,
}

impl Computer for FakeComputer {
    fn serves(&self, method: cm_remote::api::Method) -> bool {
        !self.unserved.contains(&method)
    }

    fn describe(&mut self, hello: &ChatHello) -> Result<ComputerInfo, ApiError> {
        self.calls.push("describe");
        Ok(ComputerInfo {
            name: "Studio".to_owned(),
            platform: ComputerPlatform::Mac,
            app_version: "0.1.41".to_owned(),
            chat: ChatHelloReply {
                protocol: hello.protocol.min(cm_chat_proto::CHAT_PROTOCOL),
                min_protocol: cm_chat_proto::MIN_CHAT_PROTOCOL,
                // Everything it serves; the dispatcher keeps only what the phone asked for.
                capabilities: [Capability::V1, Capability::PHONE].concat(),
                viewer: Some(cm_chat_proto::ViewerRef {
                    id: "phone-1".to_owned(),
                    name: Some(PHONE_NAME.to_owned()),
                }),
            },
            methods: Vec::new(),
            capabilities: cm_remote::api::PhoneCapabilities::none(),
            accounts: vec![account()],
            features: PhoneFeature::ALL.to_vec(),
        })
    }

    fn watch_computer(&mut self) -> Result<(), ApiError> {
        self.calls.push("watch");
        Ok(())
    }

    fn start_account(&mut self, request: StartAccount) -> Result<Account, ApiError> {
        self.calls.push("startAccount");
        if request.account != instance() {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        Ok(Account {
            state: AccountState::Starting { percent: Some(0) },
            ..account()
        })
    }

    fn list_folders(&mut self, _: ListFolders) -> Result<FolderList, ApiError> {
        self.calls.push("folders");
        Ok(FolderList {
            folders: vec![Folder {
                id: "f1".to_owned(),
                name: "app".to_owned(),
                location: "~/Developer".to_owned(),
                is_read_only: false,
            }],
        })
    }

    fn list_chats(&mut self, _: ChatListQuery) -> Result<ChatListPage, ApiError> {
        self.calls.push("list");
        Ok(ChatListPage {
            live: Vec::new(),
            recent: Vec::new(),
            cursor: None,
        })
    }

    fn open_chat(&mut self, request: OpenChat) -> Result<ChatOpened, ApiError> {
        self.calls.push("open");
        Ok(match request.after {
            Some(after) => ChatOpened::Events {
                events: Vec::new(),
                next: after + 1,
                has_later: false,
            },
            None => snapshot(),
        })
    }

    fn close_chat(&mut self, _: CloseChat) -> Result<(), ApiError> {
        self.calls.push("close");
        Ok(())
    }

    fn chat_items(&mut self, _: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        self.calls.push("items");
        Ok(ChatItemsPage {
            items: Vec::new(),
            earlier: None,
            kept: None,
        })
    }

    fn item_text(&mut self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError> {
        self.calls.push("itemText");
        limits::item_text_page(ITEM_TEXT, query.offset)
    }

    fn chat_image(&mut self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.calls.push("image");
        limits::image_chunk(ImageType::Png, &png(1000), query.offset)
    }

    fn command(&mut self, command: PhoneCommand) -> Result<ChatCommandResult, ApiError> {
        self.calls.push("command");
        self.seen.push(command.seen);
        let command = command.command;
        let result = match command.action {
            cm_chat_proto::ChatAction::Send { .. } => ChatCommandResult::Queued { position: 1 },
            cm_chat_proto::ChatAction::Unqueue {
                is_back_to_box: true,
                ..
            } => ChatCommandResult::Withdrawn {
                text: QUEUED.to_owned(),
                images: queued_images(),
            },
            _ => ChatCommandResult::Done,
        };
        self.commands.push(command);
        Ok(result)
    }

    fn start_chat(&mut self, request: StartConversation) -> Result<ChatStarted, ApiError> {
        self.calls.push("start");
        if request.folder != "f1" {
            return Err(ApiError::NotFound {
                what: Missing::Folder,
            });
        }
        Ok(ChatStarted {
            chat: chat(),
            host: None,
        })
    }

    fn begin_image(&mut self, _: &BeginImage) -> Result<(), ApiError> {
        self.calls.push("beginImage");
        Ok(())
    }

    fn add_image(&mut self, image: UploadedImage) -> Result<ChatImageAdded, ApiError> {
        self.calls.push("addImage");
        let id = format!("img-{}", self.images.len() + 1);
        let added = from_json(json!({
            "id": id,
            "image": { "id": id, "mediaType": "image/png", "bytes": image.bytes.len() },
        }));
        self.images.push(image);
        Ok(added)
    }

    fn set_visible(&mut self, request: Visible) -> Result<(), ApiError> {
        self.calls.push("visible");
        self.visible = Some(request);
        Ok(())
    }

    fn set_notifications(&mut self, prefs: NotificationPrefs) -> Result<(), ApiError> {
        self.calls.push("prefs");
        self.prefs = Some(prefs);
        Ok(())
    }

    fn forget(&mut self) -> Result<(), ApiError> {
        self.calls.push("forget");
        self.is_forgotten = true;
        Ok(())
    }

    fn account_options(
        &mut self,
        request: AccountOptionsQuery,
    ) -> Result<AccountOptions, ApiError> {
        self.calls.push("accountOptions");
        if request.account != instance() {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        Ok(account_options())
    }

    fn account_avatar(&mut self, request: AccountAvatarQuery) -> Result<AccountAvatar, ApiError> {
        self.calls.push("avatar");
        if request.account != instance() {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        if request.version.as_deref() == Some(AVATAR_VERSION) {
            return Ok(AccountAvatar::unchanged(AVATAR_VERSION));
        }
        Ok(AccountAvatar {
            version: Some(AVATAR_VERSION.to_owned()),
            picture: Some(from_json(json!({
                "mediaType": "image/png", "size": 1, "data": "iVBORw0KGgo=",
            }))),
        })
    }

    fn resume_chat(&mut self, request: ResumeConversation) -> Result<ChatResumed, ApiError> {
        self.calls.push("resume");
        if request.chat.session != SESSION {
            return Err(ApiError::NotFound {
                what: Missing::Conversation,
            });
        }
        Ok(ChatResumed {
            chat: chat(),
            mode: cm_chat_proto::PermissionModeId::Default,
            previous_mode: None,
            is_joined: false,
            sent: Some(ChatCommandResult::Queued { position: 1 }),
            unsent: None,
        })
    }

    fn mark_seen(&mut self, request: MarkChatSeen) -> Result<(), ApiError> {
        self.calls.push("seen");
        if request.chat != chat() {
            return Err(ApiError::NotFound {
                what: Missing::Conversation,
            });
        }
        Ok(())
    }

    fn accounts_overview(&mut self) -> Result<AccountsOverview, ApiError> {
        self.calls.push("overview");
        Ok(AccountsOverview {
            computer: computer_summary(),
            accounts: vec![summary()],
        })
    }

    fn watch_accounts(&mut self) -> Result<(), ApiError> {
        self.calls.push("watchAccounts");
        Ok(())
    }

    fn unwatch_accounts(&mut self) {
        self.calls.push("unwatchAccounts");
    }

    fn account_detail(&mut self, request: GetAccountDetail) -> Result<AccountDetail, ApiError> {
        self.calls.push("detail");
        if request.account != instance() {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        Ok(AccountDetail {
            account: Box::new(summary()),
            resources: None,
            sign_ins: Vec::new(),
        })
    }

    fn stop_account(&mut self, request: StopAccount) -> Result<AccountStop, ApiError> {
        self.calls.push("stopAccount");
        if request.account != instance() {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        let now = work();
        if (request.seen.conversations, request.seen.sessions) != (now.conversations, now.sessions)
        {
            return Ok(AccountStop::Changed { work: now });
        }
        Ok(AccountStop::Stopping {
            account: Box::new(summary()),
        })
    }

    fn crew(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        self.calls.push("crew");
        self.crew.push(request.clone());
        Ok(crew::answer(request.method()))
    }

    fn watch_crew(&mut self) -> Result<(), ApiError> {
        self.calls.push("watchCrew");
        Ok(())
    }

    fn unwatch_crew(&mut self) {
        self.calls.push("unwatchCrew");
    }

    fn follow_task(&mut self, request: &FollowCrewTask) -> Result<(), ApiError> {
        self.calls.push("followTask");
        if request.task == crew::TASK || request.task.starts_with("t0000") {
            Ok(())
        } else {
            Err(ApiError::NotFound {
                what: Missing::Task,
            })
        }
    }

    fn unfollow_task(&mut self, _task: &str) {
        self.calls.push("unfollowTask");
    }

    fn begin_crew_image(&mut self, _request: &BeginCrewImage) -> Result<(), ApiError> {
        self.calls.push("beginCrewImage");
        Ok(())
    }

    fn add_crew_image(&mut self, image: UploadedCrewImage) -> Result<CrewImageAdded, ApiError> {
        self.calls.push("addCrewImage");
        self.crew_images.push(image);
        Ok(CrewImageAdded {
            id: "i_1".to_owned(),
        })
    }

    fn set_member_image(
        &mut self,
        _request: SetCrewMemberImage,
        picture: Option<UploadedCrewImage>,
    ) -> Result<CrewProject, ApiError> {
        self.calls.push("setMemberImage");
        self.crew_images.extend(picture);
        Ok(crew::project())
    }

    fn list(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        self.calls.push("list");
        self.list.push(request.clone());
        Ok(list::answer(request.method()))
    }

    fn watch_list(&mut self, request: &WatchList) -> Result<(), ApiError> {
        self.calls.push("watchList");
        self.watched_list = Some(request.clone());
        Ok(())
    }

    fn unwatch_list(&mut self) {
        self.calls.push("unwatchList");
        self.watched_list = None;
    }

    fn chat(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        self.calls.push("chat");
        self.chat.push(request.clone());
        if self.is_answering_wrong {
            return Ok(ApiResponse::EndChat(from_json(json!({}))));
        }
        Ok(chat::answer(request.method()))
    }

    fn watch_panel(&mut self, request: &WatchChatPanel) -> Result<(), ApiError> {
        self.calls.push("watchPanel");
        self.watched_panel = Some(request.clone());
        Ok(())
    }

    fn unwatch_panel(&mut self) {
        self.calls.push("unwatchPanel");
        self.watched_panel = None;
    }

    fn open_terminal(
        &mut self,
        request: cm_remote::api::OpenChatTerminal,
    ) -> Result<cm_remote::api::TerminalOpening, ApiError> {
        self.calls.push("openTerminal");
        if request.chat != chat() {
            return Err(ApiError::NotFound {
                what: Missing::Conversation,
            });
        }
        self.terminal.push(ApiRequest::OpenChatTerminal(request));
        if !self.terminals.iter().any(|one| one == terminal::TERMINAL) {
            self.terminals.push(terminal::TERMINAL.to_owned());
        }
        Ok(terminal::opening())
    }

    fn close_terminal(&mut self, terminal: &str) {
        self.calls.push("closeTerminal");
        self.terminals.retain(|one| one != terminal);
    }

    fn resync_terminal(&mut self, _terminal: &str) -> Result<(), ApiError> {
        self.calls.push("resyncTerminal");
        Ok(())
    }

    fn press_terminal_keys(
        &mut self,
        request: cm_remote::api::PressTerminalKeys,
    ) -> Result<(), ApiError> {
        self.calls.push("keys");
        self.terminal.push(ApiRequest::PressTerminalKeys(request));
        Ok(())
    }

    fn send_to_terminal(
        &mut self,
        request: cm_remote::api::SendToTerminal,
    ) -> Result<(), ApiError> {
        self.calls.push("paste");
        self.terminal.push(ApiRequest::SendToTerminal(request));
        Ok(())
    }

    fn size_terminal(&mut self, request: cm_remote::api::SizeChatTerminal) -> Result<(), ApiError> {
        self.calls.push("sizeTerminal");
        self.terminal.push(ApiRequest::SizeChatTerminal(request));
        Ok(())
    }

    fn release_terminal(&mut self, terminal: &str) {
        self.calls.push("releaseTerminal");
        self.terminal.push(ApiRequest::ReleaseChatTerminal(
            cm_remote::api::ReleaseChatTerminal {
                terminal: terminal.to_owned(),
            },
        ));
    }
}
