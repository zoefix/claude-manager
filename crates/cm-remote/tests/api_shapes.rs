//! Every body this contract defines, pinned as JSON, and every request, response and event
//! through the codec and back. The chat contract's own bodies are pinned in `cm-chat-proto`.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::{AT, INSTANCE, account, chat, chat_json, from_json, pins, snapshot};
use cm_chat_proto::{ChatCommandResult, ChatEventBatch, ChatOpened, ChatStarted, ImageType};
use cm_remote::api::{
    Account, AccountAvatar, AccountAvatarQuery, AccountOptions, AccountOptionsQuery, AccountState,
    ApiEvent, ApiRequest, ApiResponse, BeginImage, CancelImage, ChatStartBlock, ChatWatch,
    ComputerEvent, ComputerInfo, ComputerPlatform, Done, FinishImage, Folder, FolderList, Forget,
    GetComputer, ImagePart, ImageUpload, ListFolders, Method, ModeChoice, NotificationPrefs,
    PartReceived, PartingReason, PhoneCapabilities, PhoneCapability, SessionEvent, StartAccount,
    Visible, WatchComputer, limits, running_hash,
};
use serde_json::json;

#[test]
fn pins_the_computers_description() {
    let info = ComputerInfo {
        name: "Studio".to_owned(),
        platform: ComputerPlatform::Mac,
        app_version: "0.1.41".to_owned(),
        chat: from_json(json!({ "protocol": 1, "minProtocol": 1, "capabilities": ["images"] })),
        methods: vec!["computer.get".to_owned(), "chat.list".to_owned()],
        capabilities: PhoneCapabilities::default(),
        accounts: vec![account()],
        features: Vec::new(),
    };
    pins(
        &info,
        json!({
            "name": "Studio",
            "platform": "mac",
            "appVersion": "0.1.41",
            "chat": { "protocol": 1, "minProtocol": 1, "capabilities": ["images"] },
            "methods": ["computer.get", "chat.list"],
            "capabilities": ["view", "send", "answer"],
            "accounts": [{
                "id": INSTANCE, "name": "Work", "colorIndex": 3,
                "state": { "kind": "running" }, "isStartable": true,
            }],
        }),
    );
    pins(&ComputerPlatform::Windows, json!("windows"));
    pins(
        &PhoneCapabilities::all(),
        json!([
            "view",
            "send",
            "answer",
            "fullAccess",
            "startStop",
            "chatTerminal"
        ]),
    );
}

#[test]
fn pins_each_state_of_an_account() {
    for (state, shape) in [
        (AccountState::Stopped, json!({ "kind": "stopped" })),
        (
            AccountState::Starting { percent: Some(40) },
            json!({ "kind": "starting", "percent": 40 }),
        ),
        (
            AccountState::Starting { percent: None },
            json!({ "kind": "starting" }),
        ),
        (AccountState::Running, json!({ "kind": "running" })),
        (AccountState::Stopping, json!({ "kind": "stopping" })),
        (
            AccountState::Failed {
                code: "proxyUnreachable".to_owned(),
            },
            json!({ "kind": "failed", "code": "proxyUnreachable" }),
        ),
    ] {
        pins(&state, shape);
    }
}

#[test]
fn pins_the_requests_this_contract_defines() {
    pins(
        &GetComputer {
            chat: from_json(json!({ "protocol": 1, "capabilities": ["images"] })),
            features: Vec::new(),
        },
        json!({ "chat": { "protocol": 1, "capabilities": ["images"] } }),
    );
    pins(&WatchComputer {}, json!({}));
    pins(&Forget {}, json!({}));
    pins(
        &StartAccount {
            account: chat().instance,
        },
        json!({ "account": INSTANCE }),
    );
    pins(
        &ListFolders {
            account: chat().instance,
        },
        json!({ "account": INSTANCE }),
    );
    let mut start = api_support::start(Some("bypass"), true);
    start.images = vec!["img-1".to_owned()];
    start.model = Some("opus".to_owned());
    pins(
        &start,
        json!({
            "account": INSTANCE, "folder": "f1", "key": "k-start", "text": "寫 README 的安裝步驟",
            "images": ["img-1"], "mode": "bypass", "confirmDangerous": true, "model": "opus",
        }),
    );
    pins(
        &api_support::start(None, false),
        json!({ "account": INSTANCE, "folder": "f1", "key": "k-start", "text": "寫 README 的安裝步驟" }),
    );
    pins(
        &BeginImage {
            account: chat().instance,
            media_type: ImageType::Jpeg,
            bytes: 100,
        },
        json!({ "account": INSTANCE, "mediaType": "image/jpeg", "bytes": 100 }),
    );
    let hash = running_hash(b"abc");
    pins(
        &ImagePart {
            upload: "u1".to_owned(),
            offset: 0,
            data: "YWJj".to_owned(),
            sha256: hash.clone(),
        },
        json!({ "upload": "u1", "offset": 0, "data": "YWJj", "sha256": hash }),
    );
    pins(
        &FinishImage {
            upload: "u1".to_owned(),
        },
        json!({ "upload": "u1" }),
    );
    pins(
        &CancelImage {
            upload: "u1".to_owned(),
        },
        json!({ "upload": "u1" }),
    );
    pins(
        &Visible {
            chat: Some(chat()),
            ..Visible::default()
        },
        json!({ "chat": chat_json() }),
    );
    pins(&Visible::default(), json!({}));
    pins(
        &NotificationPrefs::new("zh-Hant-TW"),
        json!({ "language": "zh-Hant-TW", "isDetailed": true, "kinds": ["needsYou", "finished", "failed"] }),
    );
}

#[test]
fn pins_the_answers_this_contract_defines() {
    pins(&Done {}, json!({}));
    pins(
        &cm_remote::api::Watching {
            subscription: 1,
            sequence: 1,
        },
        json!({ "subscription": 1, "sequence": 1 }),
    );
    let watch = ChatWatch {
        subscription: 2,
        sequence: 1,
        opened: ChatOpened::Events {
            events: Vec::new(),
            next: 5,
            has_later: false,
        },
    };
    pins(
        &watch,
        json!({
            "subscription": 2, "sequence": 1,
            "opened": { "kind": "events", "events": [], "next": 5, "hasLater": false },
        }),
    );
    pins(
        &FolderList {
            folders: vec![Folder {
                id: "f1".to_owned(),
                name: "app".to_owned(),
                location: "~/Developer".to_owned(),
                is_read_only: true,
            }],
        },
        json!({ "folders": [{ "id": "f1", "name": "app", "location": "~/Developer", "isReadOnly": true }] }),
    );
    pins(
        &ImageUpload {
            upload: "u1".to_owned(),
            part_bytes: 131_072,
        },
        json!({ "upload": "u1", "partBytes": 131_072 }),
    );
    pins(
        &PartReceived { received: 131_072 },
        json!({ "received": 131_072 }),
    );
}

/// What a newer computer adds to an account: its picture's version and what stands in the way
/// of a phone's conversations. Both are left out when there is nothing to say.
#[test]
fn pins_an_accounts_picture_and_why_it_cannot_start_conversations() {
    let blocked = Account {
        avatar: Some("0123456789abcdef".to_owned()),
        chat_start_blocked: Some(ChatStartBlock::EngineOff),
        ..account()
    };
    pins(
        &blocked,
        json!({
            "id": INSTANCE, "name": "Work", "colorIndex": 3, "state": { "kind": "running" },
            "isStartable": true, "avatar": "0123456789abcdef", "chatStartBlocked": "engineOff",
        }),
    );
    pins(&ChatStartBlock::EnginePaused, json!("enginePaused"));
    let newer: Account = from_json(json!({
        "id": INSTANCE, "name": "Work", "colorIndex": 3, "chatStartBlocked": "somethingNewer",
    }));
    assert_eq!(newer.chat_start_blocked, Some(ChatStartBlock::Unknown));
    let odd: Account = from_json(json!({
        "id": INSTANCE, "name": "Work", "colorIndex": 3, "chatStartBlocked": 7,
    }));
    assert_eq!(
        odd.chat_start_blocked, None,
        "an odd value leaves the account readable"
    );
    for (code, block) in [
        ("engineOff", ChatStartBlock::EngineOff),
        ("enginePaused", ChatStartBlock::EnginePaused),
    ] {
        assert_eq!(block.code(), code);
        let refused = cm_remote::api::ApiError::Unsupported {
            what: code.to_owned(),
        };
        assert_eq!(ChatStartBlock::of_error(&refused), Some(block));
    }
    let other = cm_remote::api::ApiError::Unsupported {
        what: "slashCommand".to_owned(),
    };
    assert_eq!(ChatStartBlock::of_error(&other), None);
}

#[test]
fn pins_an_accounts_picture_as_a_phone_fetches_it() {
    pins(
        &AccountAvatarQuery {
            account: chat().instance,
            version: Some("0123456789abcdef".to_owned()),
        },
        json!({ "account": INSTANCE, "version": "0123456789abcdef" }),
    );
    pins(
        &AccountAvatarQuery {
            account: chat().instance,
            version: None,
        },
        json!({ "account": INSTANCE }),
    );
    let picture: AccountAvatar = from_json(json!({
        "version": "0123456789abcdef",
        "picture": { "mediaType": "image/jpeg", "size": 192, "data": "/9j/" },
    }));
    pins(
        &picture,
        json!({
            "version": "0123456789abcdef",
            "picture": { "mediaType": "image/jpeg", "size": 192, "data": "/9j/" },
        }),
    );
    pins(
        &AccountAvatar::unchanged("0123456789abcdef"),
        json!({ "version": "0123456789abcdef" }),
    );
    pins(&AccountAvatar::none(), json!({}));
}

#[test]
fn pins_the_options_of_a_new_conversation() {
    pins(
        &AccountOptionsQuery {
            account: chat().instance,
            provider: None,
        },
        json!({ "account": INSTANCE }),
    );
    let options = AccountOptions {
        models: from_json(json!([{ "id": "opus", "label": "Opus" }])),
        model: Some("opus".to_owned()),
        modes: vec![
            ModeChoice {
                is_allowed: true,
                ..ModeChoice::new(cm_chat_proto::PermissionModeId::Plan, "Plan mode")
            },
            ModeChoice::new(
                cm_chat_proto::PermissionModeId::Bypass,
                "Bypass permissions",
            ),
        ],
        mode: Some(cm_chat_proto::PermissionModeId::Plan),
    };
    pins(
        &options,
        json!({
            "models": [{ "id": "opus", "label": "Opus" }],
            "model": "opus",
            "modes": [
                { "id": "plan", "label": "Plan mode", "isDangerous": false, "isAllowed": true },
                { "id": "bypass", "label": "Bypass permissions", "isDangerous": true, "isAllowed": false },
            ],
            "mode": "plan",
        }),
    );
    pins(
        &AccountOptions::default(),
        json!({ "models": [], "modes": [] }),
    );
}

#[test]
fn pins_every_event_of_the_session_and_the_computer() {
    for (reason, name) in [
        (PartingReason::Asleep, "asleep"),
        (PartingReason::RemoteOff, "remoteOff"),
        (PartingReason::SigningOut, "signingOut"),
        (PartingReason::Removed, "removed"),
    ] {
        pins(
            &SessionEvent::Parting { reason },
            json!({ "kind": "parting", "reason": name }),
        );
    }
    pins(
        &SessionEvent::CapabilitiesChanged {
            capabilities: PhoneCapabilities::of(&[PhoneCapability::View]),
        },
        json!({ "kind": "capabilitiesChanged", "capabilities": ["view"] }),
    );
    pins(
        &ComputerEvent::Renamed {
            name: "書房 iMac".to_owned(),
        },
        json!({ "kind": "renamed", "name": "書房 iMac" }),
    );
    let starting = Account {
        state: AccountState::Starting { percent: Some(5) },
        ..account()
    };
    pins(
        &ComputerEvent::AccountChanged { account: starting },
        json!({
            "kind": "accountChanged",
            "account": {
                "id": INSTANCE, "name": "Work", "colorIndex": 3,
                "state": { "kind": "starting", "percent": 5 }, "isStartable": true,
            },
        }),
    );
    pins(
        &ComputerEvent::AccountRemoved {
            account: chat().instance,
        },
        json!({ "kind": "accountRemoved", "account": INSTANCE }),
    );
    let entry = json!({
        "chat": chat_json(), "title": "修正登入頁的錯誤處理", "project": "app", "updatedAt": AT,
        "state": "needsApproval", "need": { "kind": "approval", "tool": "Bash", "subject": "pnpm test" },
        "isUnseen": false, "isLinuxOnly": false, "isHeadless": false,
    });
    pins(
        &ComputerEvent::ChatListChanged(from_json(json!({ "entry": entry.clone() }))),
        json!({ "kind": "chatListChanged", "entry": entry }),
    );
    pins(
        &ComputerEvent::RecentChanged,
        json!({ "kind": "recentChanged" }),
    );
}

#[test]
fn every_sound_request_goes_through_the_codec_and_back() {
    let granted = api_support::chat::granted();
    for request in api_support::sound_requests() {
        let body = request.encode().unwrap();
        assert!(body.len() <= limits::MAX_BODY_BYTES);
        assert_eq!(
            ApiRequest::decode_granted(request.method(), &body, &granted).unwrap(),
            request
        );
    }
}

#[test]
fn every_answer_goes_through_the_codec_and_back() {
    let added = from_json(
        json!({ "id": "img-1", "image": { "id": "img-1", "mediaType": "image/png", "bytes": 10 } }),
    );
    let responses = [
        ApiResponse::WatchComputer(cm_remote::api::Watching {
            subscription: 1,
            sequence: 1,
        }),
        ApiResponse::StartAccount(account()),
        ApiResponse::ListChats(from_json(json!({ "live": [], "recent": [] }))),
        ApiResponse::OpenChat(ChatWatch {
            subscription: 3,
            sequence: 9,
            opened: snapshot(),
        }),
        ApiResponse::CloseChat(Done {}),
        ApiResponse::ChatItems(from_json(json!({ "items": [] }))),
        ApiResponse::ItemText(limits::item_text_page("全文", 0).unwrap()),
        ApiResponse::ChatImage(limits::image_chunk(ImageType::Png, b"\x89PNG", 0).unwrap()),
        ApiResponse::Command(ChatCommandResult::Queued { position: 2 }),
        ApiResponse::StartChat(ChatStarted {
            chat: chat(),
            host: None,
        }),
        ApiResponse::BeginImage(ImageUpload {
            upload: "u1".to_owned(),
            part_bytes: 1,
        }),
        ApiResponse::ImagePart(PartReceived { received: 1 }),
        ApiResponse::FinishImage(added),
        ApiResponse::SetVisible(Done {}),
        ApiResponse::AccountOptions(api_support::account_options()),
        ApiResponse::MarkSeen(Done {}),
        ApiResponse::AccountsOverview(cm_remote::api::AccountsOverview {
            computer: api_support::computer_summary(),
            accounts: vec![api_support::summary()],
        }),
        ApiResponse::WatchAccounts(cm_remote::api::Watching {
            subscription: 2,
            sequence: 1,
        }),
        ApiResponse::UnwatchAccounts(Done {}),
        ApiResponse::AccountDetail(cm_remote::api::AccountDetail {
            account: Box::new(api_support::summary()),
            resources: None,
            sign_ins: Vec::new(),
        }),
        ApiResponse::StopAccount(cm_remote::api::AccountStop::Changed {
            work: api_support::work(),
        }),
        ApiResponse::AccountAvatar(AccountAvatar::unchanged("0123456789abcdef")),
        ApiResponse::ResumeChat(cm_remote::api::ChatResumed {
            chat: chat(),
            mode: cm_chat_proto::PermissionModeId::Default,
            previous_mode: Some(cm_chat_proto::PermissionModeId::Auto),
            is_joined: false,
            sent: None,
            unsent: Some(cm_remote::api::ApiError::Busy {
                reason: cm_remote::api::BusyReason::QueueFull,
            }),
        }),
    ];
    let conversations = Method::ALL
        .iter()
        .filter(|method| api_support::chat::body(**method).is_some())
        .filter(|method| !matches!(method, Method::WatchPanel | Method::UnwatchPanel))
        .map(|method| api_support::chat::answer(*method));
    let crew2 = Method::ALL
        .iter()
        .filter(|method| api_support::crew::crew2_body(method.name()).is_some())
        .map(|method| api_support::crew::answer(*method));
    let crew3 = Method::ALL
        .iter()
        .filter(|method| api_support::crew3::body(**method).is_some())
        .map(|method| api_support::crew::answer(*method));
    let crew4 = Method::ALL
        .iter()
        .filter(|method| api_support::crew4::body(**method).is_some())
        .map(|method| api_support::crew::answer(*method));
    let terminal = [
        ApiResponse::OpenChatTerminal(cm_remote::api::TerminalOpened::of(
            api_support::terminal::opening(),
            cm_remote::SubscriptionId(6),
            1,
        )),
        ApiResponse::CloseChatTerminal(Done {}),
        ApiResponse::PressTerminalKeys(Done {}),
        ApiResponse::SendToTerminal(Done {}),
        ApiResponse::ResyncChatTerminal(cm_remote::api::Watching {
            subscription: 6,
            sequence: 9,
        }),
        ApiResponse::SizeChatTerminal(Done {}),
        ApiResponse::ReleaseChatTerminal(Done {}),
    ];
    for response in responses
        .into_iter()
        .chain(conversations)
        .chain(crew2)
        .chain(crew3)
        .chain(crew4)
        .chain(terminal)
    {
        let body = response.encode().unwrap();
        assert_eq!(
            ApiResponse::decode(response.method(), &body).unwrap(),
            response
        );
    }
    assert_eq!(Method::ALL.len(), 139);
}

#[test]
fn every_event_goes_through_the_codec_and_back() {
    let batch: ChatEventBatch = from_json(json!({
        "chat": chat_json(), "epoch": "e1", "next": 3,
        "events": [{ "seq": 2, "at": AT, "body": { "kind": "textAppended", "id": "a", "text": "嗨" } }],
    }));
    for event in [
        ApiEvent::Session(SessionEvent::Parting {
            reason: PartingReason::RemoteOff,
        }),
        ApiEvent::Computer(ComputerEvent::RecentChanged),
        ApiEvent::Chat(batch),
        ApiEvent::CrewTask(from_json(
            json!({ "task": "t4k2az", "events": [], "from": 3, "to": 3 }),
        )),
    ] {
        let body = event.encode().unwrap();
        assert_eq!(ApiEvent::decode(event.kind(), &body).unwrap(), event);
    }
}

/// `chat.resume`: what a phone asks, read strictly, and the answer, read leniently.
#[test]
fn pins_taking_a_conversation_up_again() {
    use cm_chat_proto::PermissionModeId;
    use cm_remote::api::{ApiError, BusyReason, ChatResumed, ResumeConversation};
    let request = api_support::resume(true);
    pins(
        &request,
        json!({
            "chat": chat_json(), "key": "k-resume", "text": "接著把測試補完",
            "confirmDangerous": true,
        }),
    );
    let sound = serde_json::to_vec(&api_support::resume(false)).unwrap();
    assert!(ApiRequest::decode(Method::ResumeChat, &sound).is_ok());
    let refused = |body: serde_json::Value| {
        ApiRequest::decode(Method::ResumeChat, &serde_json::to_vec(&body).unwrap())
            .map_err(|error| error.to_api_error())
            .unwrap_err()
    };
    assert!(matches!(
        refused(json!({"chat": chat_json(), "key": "k", "text": "go", "mode": "bypass"})),
        ApiError::Invalid { .. }
    ));
    assert!(matches!(
        refused(json!({"chat": chat_json(), "key": "k", "text": "/compact"})),
        ApiError::Unsupported { .. } | ApiError::Invalid { .. }
    ));
    assert!(matches!(
        refused(
            json!({"chat": {"instance": INSTANCE, "session": "not-a-session"},
            "key": "k", "text": "go"})
        ),
        ApiError::Invalid { .. }
    ));
    assert!(matches!(
        refused(json!({"chat": chat_json(), "key": "k", "text": "  "})),
        ApiError::Invalid { .. }
    ));
    let started = ChatResumed {
        chat: chat(),
        mode: PermissionModeId::Default,
        previous_mode: Some(PermissionModeId::Auto),
        is_joined: false,
        sent: Some(ChatCommandResult::Queued { position: 1 }),
        unsent: None,
    };
    pins(
        &started,
        json!({
            "chat": chat_json(), "mode": "default", "previousMode": "auto",
            "sent": { "outcome": "queued", "position": 1 },
        }),
    );
    let joined = ChatResumed {
        chat: chat(),
        mode: PermissionModeId::Plan,
        previous_mode: None,
        is_joined: true,
        sent: None,
        unsent: Some(ApiError::Busy {
            reason: BusyReason::QueueFull,
        }),
    };
    pins(
        &joined,
        json!({
            "chat": chat_json(), "mode": "plan", "isJoined": true,
            "unsent": { "code": "busy", "params": { "reason": "queueFull" } },
        }),
    );
    let newer: ChatResumed = from_json(json!({
        "chat": chat_json(), "mode": "somethingNewer",
        "unsent": { "code": "somethingNewer", "params": {} }, "more": 1,
    }));
    assert_eq!(newer.mode, PermissionModeId::Unknown);
    assert_eq!(
        newer.unsent,
        Some(ApiError::Internal),
        "still read as a refusal"
    );
    let request: ResumeConversation = from_json(json!({
        "chat": chat_json(), "key": "k", "text": "go",
    }));
    assert!(!request.confirm_dangerous && request.images.is_empty());
}
