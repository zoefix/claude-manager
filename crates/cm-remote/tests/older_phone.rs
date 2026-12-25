//! What a phone already out there reads of a newer computer: its types as they were in the
//! version it was built with (500334af8, the first Android beta), read from what this version
//! writes. They are copied here as they were and stay so.
#![allow(clippy::unwrap_used, dead_code)]

use cm_chat_proto::{
    ChatStatus as NewStatus, ItemBody, Provider, QueuedMessage as NewQueued, ToolCall as NewCall,
};
use cm_remote::api::{
    ApiError as NewError, CrewRefusal, Method, Missing as NewMissing, NotificationPrefs, OpenPlace,
    PhoneCapabilities, SessionEvent as NewSession,
};
use cm_remote::{
    ComputerId, ErrorCode, PushCrewNeed, PushKey, PushKind, PushMessage, PushTarget, PushTrigger,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
const AT: &str = "2026-11-21T08:00:00Z";

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "code",
    content = "params",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldError {
    NotAllowed { capability: OldCapability },
    Busy { reason: Value },
    AccountStopped { account: String },
    AccountStarting { account: String },
    NotFound { what: OldMissing },
    TooLarge { field: String, limit: u64 },
    RateLimited { retry_after_seconds: u32 },
    Unsupported { what: String },
    UnknownMethod { method: String },
    Invalid { field: String },
    UploadOffset { expected: u32 },
    UploadHash,
    Internal,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldCapability {
    View,
    Send,
    Answer,
    FullAccess,
    StartStop,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldMissing {
    Account,
    Conversation,
    Item,
    Card,
    Image,
    Folder,
    Upload,
    Text,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldStatus {
    state: OldState,
    #[serde(default)]
    need: Option<OldNeed>,
    #[serde(default)]
    is_live: bool,
    #[serde(default)]
    turn_tokens: u32,
    #[serde(default)]
    cannot_send: Option<OldCannotSend>,
    #[serde(default)]
    is_unseen: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldState {
    NeedsApproval,
    NeedsAnswer,
    NeedsPlanReview,
    Replying,
    Idle,
    Finished,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldNeed {
    Approval {
        tool: String,
        subject: String,
    },
    Questions {
        count: u8,
    },
    PlanReview,
    Terminal {
        reason: OldReason,
        #[serde(default)]
        is_expired: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldReason {
    Question,
    Plan,
    Permission,
    Elicitation,
    Dialog,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldCannotSend {
    InTerminal,
    QueueFull,
    InUse,
    NotRunning,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldQueued {
    id: String,
    key: String,
    text: String,
    #[serde(default)]
    images: Vec<Value>,
    #[serde(default)]
    is_failed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldCall {
    call: String,
    name: String,
    category: Value,
    group: String,
    #[serde(default)]
    target: Option<String>,
    state: Value,
    #[serde(default)]
    is_blocked: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldDetail {
    account: Value,
    #[serde(default)]
    resources: Option<Value>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldSession {
    Parting {
        reason: OldParting,
    },
    CapabilitiesChanged {
        capabilities: Vec<OldCapability>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldParting {
    Asleep,
    RemoteOff,
    SigningOut,
    Removed,
    #[serde(other)]
    Unknown,
}

/// What this version writes, as the older one reads it.
#[track_caller]
fn old<T: DeserializeOwned>(written: &impl serde::Serialize) -> T {
    serde_json::from_slice(&serde_json::to_vec(written).unwrap()).unwrap()
}

fn new<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// As `ApiError::from_remote` reads a refusal: one it cannot read keeps its category.
fn refusal(error: &NewError) -> Result<OldError, ErrorCode> {
    let remote = error.to_remote();
    assert!(!remote.message.is_empty());
    serde_json::from_str(&remote.message).map_err(|_| remote.code)
}

#[test]
fn a_refusal_it_does_not_know_keeps_its_category() {
    let block = new(json!({
        "account": INSTANCE, "engine": "desktop", "state": "needsAuthorization",
        "reason": "key", "identity": "z•••@example.com",
    }));
    assert_eq!(
        refusal(&NewError::EngineBlocked { block }),
        Err(ErrorCode::Unavailable)
    );
    let crew = NewError::Crew {
        reason: CrewRefusal::Paused,
        field: None,
        line: None,
    };
    assert_eq!(refusal(&crew), Err(ErrorCode::BadRequest));
    let open = NewError::ChatOpen {
        place: OpenPlace::Linux,
        account: None,
    };
    assert_eq!(refusal(&open), Err(ErrorCode::Busy));
    for what in [
        NewMissing::Project,
        NewMissing::Member,
        NewMissing::Worker,
        NewMissing::Goal,
        NewMissing::Task,
        NewMissing::Lineup,
    ] {
        assert_eq!(
            refusal(&NewError::NotFound { what }),
            Ok(OldError::NotFound {
                what: OldMissing::Unknown
            })
        );
    }
}

#[test]
fn a_conversations_new_fields_are_left_aside() {
    let status: NewStatus = new(json!({
        "state": "failed", "isLive": false,
        "need": {
            "kind": "terminal", "reason": "menu",
            "prompt": { "title": "Select model", "options": [{ "number": 1, "text": "Default", "isSelected": true }] },
        },
        "cannotSend": "notRunning",
        "engineBlock": { "account": INSTANCE, "engine": "cli", "state": "ended" },
        "cannotStart": "diskMoving",
    }));
    assert!(status.engine_block.is_some());
    assert_eq!(
        status.cannot_start,
        Some(cm_chat_proto::CannotStart::DiskMoving)
    );
    assert!(matches!(
        &status.need,
        Some(cm_chat_proto::ChatNeed::Terminal {
            prompt: Some(_),
            ..
        })
    ));
    let read: OldStatus = old(&status);
    assert_eq!(read.state, OldState::Failed);
    assert_eq!(
        read.need,
        Some(OldNeed::Terminal {
            reason: OldReason::Unknown,
            is_expired: false
        })
    );
    assert_eq!(read.cannot_send, Some(OldCannotSend::NotRunning));
    let queued: NewQueued =
        new(json!({ "id": "q", "key": "k", "text": "x", "stage": "backgrounding" }));
    let read: OldQueued = old(&queued);
    assert_eq!(read.text, "x");
    let call: NewCall = new(json!({
        "call": "c", "name": "mcp__crew__start", "category": "other", "group": "c",
        "state": "done", "crew": { "tool": "start", "tasks": [{ "title": "x" }] },
    }));
    assert!(call.crew.is_some());
    let read: OldCall = old(&call);
    assert_eq!(read.name, "mcp__crew__start");
    let user: ItemBody = new(json!({ "kind": "user", "text": "x", "isAutomatic": true }));
    let read: Value = old(&user);
    assert_eq!(read["text"], "x");
}

#[test]
fn an_accounts_sign_ins_are_left_aside() {
    let detail: cm_remote::api::AccountDetail = new(json!({
        "account": {
            "id": INSTANCE, "name": "Work", "run": { "state": { "kind": "running" }, "since": AT },
        },
        "signIns": [{
            "engine": "desktop", "state": "signedOut", "identity": { "masked": "z•••@e.com" },
            "isInUse": true,
        }],
    }));
    assert_eq!(detail.sign_ins.len(), 1);
    let read: OldDetail = old(&detail);
    assert_eq!(read.account["name"], "Work");
}

/// The switches as a session that was not given the terminal is told them, when every switch is
/// on: as the computer tells it when they change, and in `computer.get`.
fn told_switches(hello: Value) -> (Value, Value) {
    let mut dispatcher = cm_remote::api::Dispatcher::new(PhoneCapabilities::all());
    let mut computer = Describing;
    let request = cm_remote::Request {
        id: cm_remote::RequestId(1),
        method: "computer.get".to_owned(),
        body: zeroize::Zeroizing::new(hello.to_string().into_bytes()),
    };
    let mut limits = cm_remote::api::RateLimits::new();
    let answer = dispatcher
        .handle(
            &mut computer,
            &mut limits,
            &request,
            std::time::Instant::now(),
        )
        .unwrap();
    let info: Value = serde_json::from_slice(&answer).unwrap();
    let applied = dispatcher
        .set_capabilities(PhoneCapabilities::all())
        .unwrap();
    let cm_remote::Message::Event(event) = applied.event else {
        panic!("not an event");
    };
    let changed: Value = serde_json::from_slice(&event.body).unwrap();
    (changed, info)
}

/// A computer that only says what it is, serving every feature there is.
struct Describing;

impl cm_remote::api::Computer for Describing {
    fn describe(
        &mut self,
        _: &cm_chat_proto::ChatHello,
    ) -> Result<cm_remote::api::ComputerInfo, NewError> {
        Ok(cm_remote::api::ComputerInfo {
            name: "Studio".to_owned(),
            platform: cm_remote::api::ComputerPlatform::Mac,
            app_version: "0.1.60".to_owned(),
            chat: cm_chat_proto::ChatHelloReply {
                protocol: 1,
                min_protocol: 1,
                capabilities: Vec::new(),
                viewer: None,
            },
            methods: Vec::new(),
            capabilities: PhoneCapabilities::none(),
            accounts: Vec::new(),
            features: cm_remote::api::PhoneFeature::ALL.to_vec(),
        })
    }
    fn watch_computer(&mut self) -> Result<(), NewError> {
        unreachable!()
    }
    fn start_account(
        &mut self,
        _: cm_remote::api::StartAccount,
    ) -> Result<cm_remote::api::Account, NewError> {
        unreachable!()
    }
    fn list_folders(
        &mut self,
        _: cm_remote::api::ListFolders,
    ) -> Result<cm_remote::api::FolderList, NewError> {
        unreachable!()
    }
    fn list_chats(
        &mut self,
        _: cm_chat_proto::ChatListQuery,
    ) -> Result<cm_chat_proto::ChatListPage, NewError> {
        unreachable!()
    }
    fn open_chat(
        &mut self,
        _: cm_chat_proto::OpenChat,
    ) -> Result<cm_chat_proto::ChatOpened, NewError> {
        unreachable!()
    }
    fn close_chat(&mut self, _: cm_chat_proto::CloseChat) -> Result<(), NewError> {
        unreachable!()
    }
    fn chat_items(
        &mut self,
        _: cm_chat_proto::ChatItemsQuery,
    ) -> Result<cm_chat_proto::ChatItemsPage, NewError> {
        unreachable!()
    }
    fn item_text(
        &mut self,
        _: cm_chat_proto::ItemTextQuery,
    ) -> Result<cm_chat_proto::ItemTextPage, NewError> {
        unreachable!()
    }
    fn chat_image(
        &mut self,
        _: cm_chat_proto::ChatImageQuery,
    ) -> Result<cm_chat_proto::ChatImageChunk, NewError> {
        unreachable!()
    }
    fn command(
        &mut self,
        _: cm_remote::api::PhoneCommand,
    ) -> Result<cm_chat_proto::ChatCommandResult, NewError> {
        unreachable!()
    }
    fn mark_seen(&mut self, _: cm_chat_proto::MarkChatSeen) -> Result<(), NewError> {
        unreachable!()
    }
    fn start_chat(
        &mut self,
        _: cm_remote::api::StartConversation,
    ) -> Result<cm_chat_proto::ChatStarted, NewError> {
        unreachable!()
    }
    fn begin_image(&mut self, _: &cm_remote::api::BeginImage) -> Result<(), NewError> {
        unreachable!()
    }
    fn add_image(
        &mut self,
        _: cm_remote::api::UploadedImage,
    ) -> Result<cm_chat_proto::ChatImageAdded, NewError> {
        unreachable!()
    }
    fn set_visible(&mut self, _: cm_remote::api::Visible) -> Result<(), NewError> {
        unreachable!()
    }
    fn set_notifications(&mut self, _: NotificationPrefs) -> Result<(), NewError> {
        unreachable!()
    }
    fn forget(&mut self) -> Result<(), NewError> {
        unreachable!()
    }
}

/// A phone that did not ask for the terminal is never told of its switch: not when the switches
/// change, not in `computer.get`; every switch it is told is one it knows.
#[test]
fn a_phone_without_the_terminal_is_told_the_switches_it_knows() {
    let (changed, info) = told_switches(json!({ "chat": { "protocol": 1, "capabilities": [] } }));
    let read: OldSession = serde_json::from_value(changed).unwrap();
    let OldSession::CapabilitiesChanged { capabilities } = read else {
        panic!("{read:?}");
    };
    assert!(!capabilities.contains(&OldCapability::Unknown));
    assert_eq!(
        info["capabilities"],
        json!(["view", "send", "answer", "fullAccess", "startStop"])
    );
    assert!(info.get("features").is_none());
    // A phone of the second version, given `crew2`, is told just as much.
    let (_, info) = told_switches(json!({
        "chat": { "protocol": 1, "capabilities": [] }, "features": ["crew2"],
    }));
    assert_eq!(
        info["capabilities"],
        json!(["view", "send", "answer", "fullAccess", "startStop"])
    );
    assert_eq!(info["features"], json!(["crew2"]));
    // A phone of this version is told of the terminal's switch.
    let (changed, info) = told_switches(json!({
        "chat": { "protocol": 1, "capabilities": [] },
        "features": ["crew2", "crew3", "chatTerminal"],
    }));
    assert_eq!(
        info["capabilities"],
        json!([
            "view",
            "send",
            "answer",
            "fullAccess",
            "startStop",
            "chatTerminal"
        ])
    );
    assert_eq!(info["features"], json!(["crew2", "crew3", "chatTerminal"]));
    assert_eq!(
        changed["capabilities"],
        json!([
            "view",
            "send",
            "answer",
            "fullAccess",
            "startStop",
            "chatTerminal"
        ])
    );
}

#[test]
fn a_sessions_events_are_all_ones_it_knows() {
    let changed = NewSession::CapabilitiesChanged {
        capabilities: PhoneCapabilities::all()
            .without(cm_remote::api::PhoneCapability::ChatTerminal),
    };
    let read: OldSession = old(&changed);
    let OldSession::CapabilitiesChanged { capabilities } = read else {
        panic!("{read:?}");
    };
    assert!(!capabilities.contains(&OldCapability::Unknown));
    use cm_remote::api::PartingReason as New;
    for reason in [New::Asleep, New::RemoteOff, New::SigningOut, New::Removed] {
        let read: OldSession = old(&NewSession::Parting { reason });
        assert!(
            matches!(&read, OldSession::Parting { reason } if *reason != OldParting::Unknown),
            "{read:?}"
        );
    }
}

/// It calls only the methods it knows, and none of those went or changed its name.
#[test]
fn every_method_it_calls_is_there() {
    for name in [
        "computer.get",
        "computer.watch",
        "account.start",
        "folder.list",
        "chat.list",
        "chat.open",
        "chat.close",
        "chat.items",
        "chat.itemText",
        "chat.image",
        "chat.command",
        "chat.start",
        "image.begin",
        "image.part",
        "image.finish",
        "image.cancel",
        "viewer.visible",
        "push.setPrefs",
        "phone.forget",
        "account.options",
        "chat.seen",
        "accounts.overview",
        "accounts.watch",
        "accounts.unwatch",
        "account.detail",
        "account.stop",
        "account.avatar",
        "chat.resume",
    ] {
        assert!(Method::from_name(name).is_some(), "{name}");
    }
}

/// The phone released beside 0.1.57 (de6ced84e) calls 協作's methods too: each is still there,
/// needing what it needed then. It never calls `list.*`, so the list's methods and stream reach
/// it only as names in `computer.get`, which it leaves aside.
#[test]
fn every_method_the_released_phone_calls_is_there_as_it_was() {
    use cm_remote::api::PhoneCapability::{Answer, FullAccess, Send, View};
    let full: &[_] = &[View, Send, Answer, FullAccess];
    for (name, needs) in [
        ("crew.overview", &[View][..]),
        ("crew.watch", &[View]),
        ("crew.unwatch", &[]),
        ("crew.goals", &[View]),
        ("crew.goal", &[View]),
        ("crew.tasks", &[View]),
        ("crew.taskDetail", &[View]),
        ("crew.taskText", &[View]),
        ("crew.transcript", &[View]),
        ("crew.followTask", &[View]),
        ("crew.unfollowTask", &[]),
        ("crew.handbook", &[View]),
        ("crew.memberImage", &[View]),
        ("crew.hostUsage", &[View]),
        ("crew.lineups", &[View]),
        ("crew.folders", &[View, Send]),
        ("crew.memberChoices", &[View, Send]),
        ("crew.stopTask", &[View, Send]),
        ("crew.stopGoal", &[View, Send]),
        ("crew.pauseAll", &[View, Send]),
        ("crew.holdMember", &[View, Send]),
        ("crew.resumeAll", full),
        ("crew.startGoal", full),
        ("crew.openGoal", full),
        ("crew.sendGoal", full),
        ("crew.updateGoal", full),
        ("crew.landGoal", full),
        ("crew.send", full),
        ("crew.answer", full),
        ("crew.moveTask", full),
        ("crew.mergeTasks", full),
        ("crew.closeTask", full),
        ("crew.createProject", full),
        ("crew.updateProject", full),
        ("crew.deleteProject", full),
        ("crew.addMember", full),
        ("crew.updateMember", full),
        ("crew.removeMember", full),
        ("crew.moveMember", full),
        ("crew.setMemberImage", full),
        ("crew.setHandbook", full),
        ("crew.giveFolder", full),
        ("crew.endRest", full),
        ("crew.applyLineup", full),
        ("crew.dismissLineup", full),
        ("crew.beginImage", full),
        ("crew.finishImage", full),
    ] {
        let method = Method::from_name(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(method.capabilities(), needs, "{name}");
    }
    let info: Value = serde_json::to_value(cm_remote::api::ComputerInfo {
        name: "Studio".to_owned(),
        platform: cm_remote::api::ComputerPlatform::Mac,
        app_version: "0.1.58".to_owned(),
        chat: cm_chat_proto::ChatHelloReply {
            protocol: 1,
            min_protocol: 1,
            capabilities: Vec::new(),
            viewer: None,
        },
        methods: Method::ALL
            .iter()
            .map(|method| method.name().to_owned())
            .collect(),
        capabilities: PhoneCapabilities::default(),
        accounts: Vec::new(),
        features: Vec::new(),
    })
    .unwrap();
    let methods: Vec<String> = serde_json::from_value(info["methods"].clone()).unwrap();
    assert!(methods.iter().any(|name| name == "list.get"));
    assert!(
        methods
            .iter()
            .all(|name| name.len() <= cm_remote::MAX_METHOD_LEN)
    );
}

/// The eight fields it needs are as they were; the kinds of 協作 read as another kind, with the
/// title and the line to show.
#[test]
fn notifications_of_the_crew_show_their_title_and_line() {
    let key = PushKey::generate().unwrap();
    let capabilities = PhoneCapabilities::default();
    let triggers = [
        PushTrigger::CrewTask {
            project: "g1a2b3",
            goal: "o1a2b3",
            task: "t4k2az",
            member: "前端",
            need: PushCrewNeed::Question,
            question: Some("A 還是 B？"),
        },
        PushTrigger::CrewGoal {
            project: "g1a2b3",
            goal: "o1a2b3",
            need: PushCrewNeed::AskFirst,
        },
        PushTrigger::CrewWorker {
            need: PushCrewNeed::SignedOut,
        },
        PushTrigger::CrewReply {
            project: "g1a2b3",
            goal: "o1a2b3",
            summary: Some("做完了"),
        },
    ];
    for (trigger, code) in triggers.into_iter().zip(7..) {
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [0; 16],
            conversation: None,
            provider: Provider::Claude,
            title: "登入頁",
            collapse_tag: "abc",
            created_at_millis: 5,
            capabilities: &capabilities,
        };
        let prefs = NotificationPrefs::new("zh-Hant-TW");
        let message = PushMessage::build(trigger, &target, &prefs, |_, _| "一行".to_owned())
            .unwrap()
            .unwrap();
        let mut ring = cm_remote::PushKeyRing::new(PushKey::from_bytes(key.as_bytes()).unwrap());
        let read = ring.open(&message.seal(&key).unwrap()).unwrap();
        assert_eq!(read.kind, PushKind::Other(code));
        assert_eq!(
            (read.title.as_str(), read.body.as_str()),
            ("登入頁", "一行")
        );
        assert_eq!(read.collapse_id, message.collapse_id);
    }
}
