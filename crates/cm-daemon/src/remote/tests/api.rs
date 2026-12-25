//! The remote methods over a real session, against a scripted chat service and computer: each
//! method's ordinary way, what a phone's switches refuse before the service is reached, every
//! way into full access, and the switches changing in the middle of a session.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{
    Card, CardAsk, CardState, ChatAction, ChatEvent, ChatEventBatch, ChatEventBody,
    PermissionModeId, Timestamp,
};
use cm_proto::{RemoteAction, RemoteActivity, RemoteOutcome, UpdatePairedPhone};
use cm_remote::api::{ApiError, BusyReason, PhoneCapability};
use cm_remote::{Message, Received};
use serde_json::{Value, json};

use crate::remote::api::{ChatPush, Notes, PhoneApi, QueuedWhole, Shared, WaitingCard};
use crate::remote::secrets::PhoneId;
use crate::remote::testing::chats::{FakeChats, FakeMachine, account, chat, live};
use crate::remote::testing::phone::{FakePhone, NAME};
use crate::remote::testing::relay::RelayConn;
use crate::remote::testing::{Harness, Options};

pub(in crate::remote) struct Api {
    pub(in crate::remote) harness: Harness,
    pub(in crate::remote) conn: RelayConn,
    pub(in crate::remote) phone: FakePhone,
    pub(in crate::remote) id: PhoneId,
    pub(in crate::remote) chats: Arc<FakeChats>,
    pub(in crate::remote) machine: Arc<FakeMachine>,
    pub(in crate::remote) notes: Arc<Notes>,
    pub(in crate::remote) lists: Arc<crate::remote::testing::lists::FakeLists>,
}

/// A phone paired and connected to a computer whose remote methods run on fakes.
pub(in crate::remote) async fn connected() -> Api {
    connected_with(Arc::new(crate::remote::accounts::NoAccounts::default())).await
}

/// As [`connected`], with the accounts' overview from `accounts`.
pub(in crate::remote) async fn connected_with(
    accounts: Arc<dyn crate::remote::accounts::Accounts>,
) -> Api {
    let crews = Arc::new(crate::remote::crew::NoCrews::default());
    connected_to(accounts, crews).await
}

/// As [`connected_with`], with 協作 from `crews`.
pub(in crate::remote) async fn connected_to(
    accounts: Arc<dyn crate::remote::accounts::Accounts>,
    crews: Arc<dyn crate::remote::crew::Crews>,
) -> Api {
    connected_at(accounts, crews, Arc::new(crate::remote::push::Away)).await
}

/// As [`connected_to`], with the person at the computer as `desk` says.
pub(in crate::remote) async fn connected_at(
    accounts: Arc<dyn crate::remote::accounts::Accounts>,
    crews: Arc<dyn crate::remote::crew::Crews>,
    desk: Arc<dyn crate::remote::push::Desk>,
) -> Api {
    let chats = Arc::new(FakeChats::default());
    let machine = Arc::new(FakeMachine::default());
    let notes = Arc::new(Notes::default());
    let lists = Arc::new(crate::remote::testing::lists::FakeLists::default());
    let feeds = lists.feeds();
    feeds.start(tokio_util::sync::CancellationToken::new());
    let shared = Arc::new(Shared {
        chats: Arc::clone(&chats) as Arc<dyn crate::remote::api::Chats>,
        machine: Arc::clone(&machine) as Arc<dyn crate::remote::api::Machine>,
        notes: Arc::clone(&notes),
        accounts,
        crews,
        lists: feeds,
        answers: crate::remote::api::Answers::default(),
        terminals: std::sync::Arc::default(),
    });
    let mut harness = Harness::with(Options {
        services: Box::new(PhoneApi::new(Arc::clone(&shared))),
        shared,
        desk,
        ..Options::default()
    })
    .await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    let id = harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    Api {
        harness,
        conn,
        phone,
        id,
        chats,
        machine,
        notes,
        lists,
    }
}

impl Api {
    pub(in crate::remote) async fn call(
        &mut self,
        method: &str,
        body: Value,
    ) -> Result<Value, ApiError> {
        self.answer_pings().await;
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(600),
            self.harness
                .call(&mut self.conn, &mut self.phone, method, &body.to_string()),
        )
        .await
        .unwrap_or_else(|_| panic!("{method} was never answered"));
        match response.result {
            Ok(body) => Ok(serde_json::from_slice(&body).expect("JSON")),
            Err(error) => Err(ApiError::from_remote(&error)),
        }
    }

    /// Sends a request without waiting for its answer, which [`Self::answer`] reads.
    pub(in crate::remote) async fn send(&mut self, method: &str, body: Value) {
        self.answer_pings().await;
        let frame = self.phone.request(method, &body.to_string());
        self.conn.deliver(self.phone.device, &frame).await;
    }

    /// The next answer the phone gets; events before it are left.
    pub(in crate::remote) async fn answer(&mut self) -> Result<Value, ApiError> {
        let response = async {
            loop {
                let (to, payload) = self.conn.next_data().await;
                if to != self.phone.device {
                    continue;
                }
                if let Some(Received::Message(Message::Response(response))) =
                    self.phone.receive(&payload)
                {
                    return response;
                }
            }
        };
        let response = tokio::time::timeout(std::time::Duration::from_secs(600), response)
            .await
            .expect("an answer came");
        match response.result {
            Ok(body) => Ok(serde_json::from_slice(&body).expect("JSON")),
            Err(error) => Err(ApiError::from_remote(&error)),
        }
    }

    /// Sends what the phone's channel has queued, such as pongs, ahead of its next request.
    pub(in crate::remote) async fn answer_pings(&mut self) {
        for frame in self.phone.outgoing() {
            self.conn.deliver(self.phone.device, &frame).await;
        }
    }

    /// Lets `wait` pass with the phone answering the computer's pings, as a phone in the
    /// foreground does.
    pub(in crate::remote) async fn idle(&mut self, wait: std::time::Duration) {
        let until = tokio::time::Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return;
            }
            match tokio::time::timeout(left, self.conn.next_data()).await {
                Ok((_, payload)) => {
                    self.phone.receive(&payload);
                    self.answer_pings().await;
                }
                Err(_) => return,
            }
        }
    }

    /// The next event the phone gets, as its subscription and body.
    pub(in crate::remote) async fn next_event(&mut self) -> (u64, Value) {
        let event = async {
            loop {
                let (_, payload) = self.conn.next_data().await;
                if let Some(Received::Message(Message::Event(event))) = self.phone.receive(&payload)
                {
                    let body = serde_json::from_slice(&event.body).expect("JSON");
                    return (event.subscription.0, body);
                }
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(600), event)
            .await
            .expect("an event came")
    }

    pub(in crate::remote) async fn switches(
        &mut self,
        can_answer: bool,
        can_use_full_access: bool,
    ) {
        self.harness
            .remote
            .set_phone(UpdatePairedPhone {
                phone: self.id.to_string(),
                name: None,
                can_send: None,
                can_answer: Some(can_answer),
                can_use_full_access: Some(can_use_full_access),
                can_start_stop: None,
                can_use_terminal: None,
            })
            .await
            .expect("set");
        // The new switches come first in the session's own stream.
        let (subscription, body) = self.next_event().await;
        assert_eq!(subscription, 0);
        assert_eq!(body["kind"], "capabilitiesChanged");
    }

    /// Turns the switch to start and stop accounts on or off.
    pub(in crate::remote) async fn start_stop(&mut self, is_on: bool) {
        self.harness
            .remote
            .set_phone(UpdatePairedPhone {
                phone: self.id.to_string(),
                name: None,
                can_send: None,
                can_answer: None,
                can_use_full_access: None,
                can_start_stop: Some(is_on),
                can_use_terminal: None,
            })
            .await
            .expect("set");
        let (subscription, body) = self.next_event().await;
        assert_eq!(subscription, 0);
        assert_eq!(body["kind"], "capabilitiesChanged");
    }

    pub(in crate::remote) async fn activity(&self) -> Vec<RemoteActivity> {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        self.harness
            .remote
            .activity(self.id.to_string(), 50)
            .await
            .expect("activity")
    }
}

pub(in crate::remote) fn chat_json() -> Value {
    serde_json::to_value(chat()).unwrap()
}

pub(in crate::remote) fn command(key: &str, action: Value) -> Value {
    json!({"chat": chat_json(), "key": key, "action": action})
}

pub(in crate::remote) fn permission(id: &str, detail: &str) -> WaitingCard {
    WaitingCard {
        id: id.to_owned(),
        card: Card {
            ask: CardAsk::Permission {
                tool: "Bash".to_owned(),
                subject: detail.lines().next().unwrap_or_default().to_owned(),
                description: None,
                options: Vec::new(),
                detail: Some(detail.to_owned()),
                detail_total: None,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: Some(Timestamp::UNIX_EPOCH),
    }
}

pub(in crate::remote) fn forbidden(capability: PhoneCapability) -> Result<Value, ApiError> {
    Err(ApiError::NotAllowed { capability })
}

#[tokio::test(start_paused = true)]
async fn describes_the_computer_and_names_the_phone_as_a_viewer() {
    let mut api = connected().await;
    let info = api
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    assert_eq!(info["name"], "Studio");
    assert_eq!(info["accounts"][0]["name"], "Work");
    assert_eq!(info["chat"]["viewer"]["id"], format!("phone-{}", api.id));
    assert_eq!(info["chat"]["viewer"]["name"], NAME);
    assert_eq!(
        info["capabilities"],
        json!(["view", "send", "answer"]),
        "the switches as they stand"
    );
    let granted: Vec<&str> = info["chat"]["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!granted.contains(&"fullAccess") && !granted.contains(&"slashCommands"));
    assert!(info["methods"].as_array().unwrap().len() > 10);
}

/// What the second phone version added and this computer does not serve yet is left out of the
/// description and answers `notYet`, whatever it holds; a phone that asks for every capability
/// and feature is given none that is not served.
#[tokio::test(start_paused = true)]
async fn leaves_out_what_it_does_not_serve_yet_and_answers_not_yet() {
    let mut api = connected().await;
    let mut asked = cm_chat_proto::Capability::V1.to_vec();
    asked.extend(cm_chat_proto::Capability::PHONE);
    let info = api
        .call(
            "computer.get",
            json!({ "chat": { "protocol": 1, "capabilities": asked }, "features": ["crew2"] }),
        )
        .await
        .unwrap();
    let methods: Vec<&str> = info["methods"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let given: Vec<&str> = info["chat"]["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for capability in cm_chat_proto::Capability::PHONE {
        let name = serde_json::to_value(capability).unwrap();
        let is_served = crate::remote::api::served::CAPABILITIES.contains(capability);
        assert_eq!(
            given.contains(&name.as_str().unwrap()),
            is_served,
            "{capability:?}"
        );
    }
    assert_eq!(
        info.get("features").is_some(),
        !crate::remote::api::served::FEATURES.is_empty()
    );
    for method in cm_remote::api::Method::ALL {
        let is_served = crate::remote::api::served::serves(*method);
        // A method of a feature only to a phone given it: this one asked for `crew2` alone.
        let is_listed = is_served && method.feature().is_none();
        assert_eq!(methods.contains(&method.name()), is_listed, "{method:?}");
        if !is_served {
            assert_eq!(
                api.call(method.name(), json!({ "anything": true })).await,
                Err(ApiError::Unsupported {
                    what: cm_remote::api::NOT_YET.to_owned()
                }),
                "{method:?}"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn serves_each_method_its_ordinary_way() {
    let mut api = connected().await;
    let folders = api
        .call("folder.list", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(folders["folders"][0]["id"], "f-app");
    assert!(
        !folders.to_string().contains("/Users/me"),
        "a phone never sees a path"
    );
    let list = api.call("chat.list", json!({})).await.unwrap();
    assert_eq!(list["live"][0]["title"], "Fix login");
    assert_eq!(
        api.call("account.start", json!({"account": account()}))
            .await,
        Err(ApiError::NotAllowed {
            capability: cm_remote::api::PhoneCapability::StartStop
        }),
        "starting an account has a switch of its own"
    );
    assert_eq!(api.machine.starts(), 0);
    api.start_stop(true).await;
    let started = api
        .call("account.start", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(started["state"]["kind"], "starting");
    assert_eq!(api.machine.starts(), 1);

    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let subscription = opened["subscription"].as_u64().unwrap();
    assert_eq!(opened["opened"]["kind"], "snapshot");
    api.chats.push(&ChatPush::Events(ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: vec![ChatEvent {
            seq: 1,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::Cleared { next: chat() },
        }],
        next: 2,
    }));
    let (to, batch) = api.next_event().await;
    assert_eq!(to, subscription);
    assert_eq!(batch["next"], 2);
    assert!(
        api.call("chat.items", json!({"chat": chat_json(), "cursor": "o5"}))
            .await
            .is_ok()
    );
    // Claude's words as only Claude Code's record holds them.
    let page = api
        .call("chat.itemText", json!({"chat": chat_json(), "item": "a-1"}))
        .await
        .unwrap();
    assert_eq!(
        page["text"].as_str().unwrap().len(),
        cm_remote::api::limits::ITEM_TEXT_PAGE_BYTES
    );
    assert_eq!(
        page["next"],
        u64::try_from(cm_remote::api::limits::ITEM_TEXT_PAGE_BYTES).unwrap()
    );

    api.chats.set(chat(), live(PermissionModeId::Default));
    let sent = api
        .call(
            "chat.command",
            command(
                "k1",
                json!({"kind": "send", "text": "look at @/etc/passwd and @src/a.rs"}),
            ),
        )
        .await
        .unwrap();
    assert_eq!(sent["outcome"], "done");
    let (viewer, sent) = api.chats.commands().pop().unwrap();
    assert_eq!(viewer.phone, api.id);
    assert_eq!(viewer.name, NAME);
    let ChatAction::Send { text, .. } = sent.action else {
        panic!("a send");
    };
    assert_eq!(text, "look at @ /etc/passwd and @src/a.rs");

    let started = api
        .call(
            "chat.start",
            json!({"account": account(), "folder": "f-app", "key": "s1", "text": "hi"}),
        )
        .await
        .unwrap();
    assert_eq!(started["chat"]["session"], chat().session);
    let start = api.chats.starts().pop().unwrap();
    assert_eq!(start.folder, "/Users/me/Developer/app");
    assert_eq!(
        start.mode,
        Some(PermissionModeId::Default),
        "without full access and with the account's default unknown"
    );
    assert_eq!(
        api.call(
            "chat.start",
            json!({"account": account(), "folder": "f-nowhere", "key": "s2", "text": "hi"}),
        )
        .await,
        Err(ApiError::NotFound {
            what: cm_remote::api::Missing::Folder
        })
    );

    let png = b"\x89PNG\r\n\x1a\n0000".to_vec();
    let upload = api
        .call(
            "image.begin",
            json!({"account": account(), "mediaType": "image/png", "bytes": png.len()}),
        )
        .await
        .unwrap();
    let id = upload["upload"].as_str().unwrap().to_owned();
    api.call(
        "image.part",
        json!({"upload": id, "offset": 0, "data": STANDARD.encode(&png),
               "sha256": cm_remote::api::running_hash(&png)}),
    )
    .await
    .unwrap();
    let added = api
        .call("image.finish", json!({"upload": id}))
        .await
        .unwrap();
    assert_eq!(added["id"], "img-1");

    api.call("viewer.visible", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert_eq!(api.notes.visible(api.id).chat, Some(chat()));
    api.call(
        "push.setPrefs",
        json!({"language": "zh-Hant-TW", "isDetailed": true, "kinds": ["needsYou"]}),
    )
    .await
    .unwrap();
    assert_eq!(api.notes.prefs(api.id).unwrap().language, "zh-Hant-TW");

    assert_eq!(api.chats.open_feeds(), 1);
    api.call("chat.close", json!({"chat": chat_json()}))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(api.chats.open_feeds(), 0, "the viewer left");

    let actions: Vec<RemoteAction> = api
        .activity()
        .await
        .iter()
        .map(|done| done.action)
        .collect();
    for action in [
        RemoteAction::Send,
        RemoteAction::StartChat,
        RemoteAction::StartAccount,
    ] {
        assert!(actions.contains(&action), "{action:?} in {actions:?}");
    }

    api.call("phone.forget", json!({})).await.unwrap();
    api.harness.until(|status| status.phones.is_empty()).await;
}

#[tokio::test(start_paused = true)]
async fn a_phone_without_a_switch_never_reaches_the_service() {
    let mut api = connected().await;
    api.chats.set(chat(), {
        let mut state = live(PermissionModeId::Default);
        state.cards = vec![permission("request-1", "ls")];
        state
    });
    api.switches(false, false).await;
    let allow = command(
        "a1",
        json!({"kind": "answer", "card": "request-1",
               "answer": {"kind": "permission", "decision": "allow"}}),
    );
    assert_eq!(
        api.call("chat.command", allow).await,
        forbidden(PhoneCapability::Answer)
    );
    assert!(!api.chats.calls().contains(&"command"));
    let refused = api.activity().await;
    assert!(
        refused
            .iter()
            .any(|done| (done.action, done.outcome)
                == (RemoteAction::Answer, RemoteOutcome::Refused))
    );
}

#[tokio::test(start_paused = true)]
async fn every_way_into_full_access_needs_the_switch() {
    let mut api = connected().await;
    let mut plan = live(PermissionModeId::Plan);
    plan.cards = vec![WaitingCard {
        id: "request-2".to_owned(),
        card: Card {
            ask: CardAsk::PlanReview {
                plan: "1. fix".to_owned(),
                plan_total: None,
                then: vec![PermissionModeId::Auto, PermissionModeId::Default],
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }];
    api.chats.set(chat(), plan);
    let attempts = [
        (
            "chat.command",
            command("m1", json!({"kind": "setMode", "mode": "auto"})),
        ),
        (
            "chat.command",
            command(
                "m2",
                json!({"kind": "setMode", "mode": "bypass", "confirmDangerous": true}),
            ),
        ),
        (
            "chat.command",
            command(
                "p1",
                json!({"kind": "answer", "card": "request-2",
                       "answer": {"kind": "plan", "decision": {"kind": "approve", "then": "auto"}}}),
            ),
        ),
        (
            "chat.start",
            json!({"account": account(), "folder": "f-app", "key": "s1", "text": "hi",
                   "mode": "auto"}),
        ),
        (
            "chat.start",
            json!({"account": account(), "folder": "f-app", "key": "s2", "text": "hi",
                   "mode": "bypass", "confirmDangerous": true}),
        ),
    ];
    for (method, body) in &attempts {
        assert_eq!(
            api.call(method, body.clone()).await,
            forbidden(PhoneCapability::FullAccess),
            "{body}"
        );
    }
    assert!(!api.chats.calls().contains(&"command"));
    assert!(!api.chats.calls().contains(&"start"));

    api.chats.set(chat(), live(PermissionModeId::Auto));
    let send = command("s1", json!({"kind": "send", "text": "go on"}));
    assert_eq!(
        api.call("chat.command", send.clone()).await,
        forbidden(PhoneCapability::FullAccess),
        "a message to a conversation that already runs on its own"
    );
    let calm = command("c1", json!({"kind": "setMode", "mode": "default"}));
    assert!(api.call("chat.command", calm).await.is_ok());

    api.switches(true, true).await;
    assert!(api.call("chat.command", send).await.is_ok());
    let (method, body) = &attempts[0];
    assert!(api.call(method, body.clone()).await.is_ok());

    api.switches(true, false).await;
    let again = command("m9", json!({"kind": "setMode", "mode": "auto"}));
    assert_eq!(
        api.call("chat.command", again).await,
        forbidden(PhoneCapability::FullAccess),
        "taken back, it stops at once"
    );
    let shown: Vec<(RemoteAction, RemoteOutcome)> = api
        .activity()
        .await
        .iter()
        .map(|done| (done.action, done.outcome))
        .collect();
    assert!(shown.contains(&(RemoteAction::FullAccess, RemoteOutcome::Refused)));
    assert!(shown.contains(&(RemoteAction::FullAccess, RemoteOutcome::Succeeded)));
}

pub(in crate::remote) fn notified(
    card: &WaitingCard,
    shown: [u8; 16],
) -> crate::remote::api::Notified {
    crate::remote::api::Notified {
        digest: crate::remote::api::gate::card_digest(&card.id, &card.card),
        shown: cm_remote::api::SeenDigest::from_bytes(shown),
        at: Timestamp::from_second(100).unwrap(),
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_from_an_old_notification_does_not_land_on_another_card() {
    let mut api = connected().await;
    let shown = permission("request-1", "git status");
    api.notes
        .set_notified(api.id, &chat(), "request-1", notified(&shown, [1; 16]));
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![permission("request-1", "rm -rf build")];
    api.chats.set(chat(), state);
    let allow = command(
        "a1",
        json!({"kind": "answer", "card": "request-1",
               "answer": {"kind": "permission", "decision": "allow"}}),
    );
    let changed = Err(ApiError::Invalid {
        field: "seen".to_owned(),
    });
    assert_eq!(api.call("chat.command", allow.clone()).await, changed);
    assert!(!api.chats.calls().contains(&"command"));
    // A phone looks at the card before it answers from a notification: that look does not let
    // its answer land on a card the notification never showed.
    api.call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert_eq!(api.call("chat.command", allow.clone()).await, changed);
    assert!(!api.chats.calls().contains(&"command"));
    // Once the new card's own notification went out, it is that one that is answered.
    let now = permission("request-1", "rm -rf build");
    api.notes
        .set_notified(api.id, &chat(), "request-1", notified(&now, [2; 16]));
    assert!(api.call("chat.command", allow).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn the_dispatcher_still_bounds_what_a_session_follows() {
    let mut api = connected().await;
    for n in 0..8u8 {
        let other = json!({"instance": account(),
                           "session": format!("33333333-2222-4333-8444-66666666666{n}")});
        api.call("chat.open", json!({"chat": other})).await.unwrap();
    }
    assert_eq!(
        api.call("chat.open", json!({"chat": chat_json()})).await,
        Err(ApiError::Busy {
            reason: BusyReason::Subscriptions
        })
    );
}

#[tokio::test(start_paused = true)]
async fn follows_the_computer_and_lets_a_lagging_conversation_go() {
    use cm_chat_proto::{ChatOpened, ConversationState};
    use cm_remote::api::ComputerEvent;

    use crate::remote::api::ChatChange;
    use crate::remote::testing::chats::entry;

    let mut api = connected().await;
    let watching = api.call("computer.watch", json!({})).await.unwrap();
    let computer = watching["subscription"].as_u64().unwrap();
    api.machine.tell(ComputerEvent::RecentChanged);
    let (to, body) = api.next_event().await;
    assert_eq!(
        (to, body["kind"].as_str()),
        (computer, Some("recentChanged"))
    );
    api.chats.tell(ChatChange::Listed(Box::new(entry(
        ConversationState::Replying,
        false,
    ))));
    let (to, body) = api.next_event().await;
    assert_eq!(to, computer);
    assert_eq!(body["kind"], "chatListChanged");
    assert_eq!(body["entry"]["state"], "replying");

    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let followed = opened["subscription"].as_u64().unwrap();
    api.chats.push(&ChatPush::Opened(ChatOpened::Events {
        events: Vec::new(),
        next: 3,
        has_later: false,
    }));
    let (to, batch) = api.next_event().await;
    assert_eq!((to, batch["next"].as_u64()), (followed, Some(3)));
    api.chats.push(&ChatPush::Lagged { next: 7 });
    let (to, batch) = api.next_event().await;
    assert_eq!(to, followed);
    assert_eq!(batch["events"], json!([]));
    assert_eq!(batch["next"], 7, "the phone opens it again from there");
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(api.chats.open_feeds(), 0);

    api.call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    api.chats.push(&ChatPush::Followed { chat: chat() });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(
        api.chats.open_feeds(),
        0,
        "after /clear the phone opens the next one"
    );
}

/// The answer to taking a queued message back is its only copy: one that would not reach the
/// phone whole stays in the queue.
#[tokio::test(start_paused = true)]
async fn a_queued_message_is_taken_back_only_when_it_comes_back_whole() {
    let mut api = connected().await;
    let mut current = live(PermissionModeId::Default);
    current.queued = vec![
        QueuedWhole {
            id: "q-short".to_owned(),
            text: "看一下登入".to_owned(),
            images: Vec::new(),
        },
        QueuedWhole {
            id: "q-long".to_owned(),
            text: "你".repeat(cm_chat_proto::limits::MAX_SEND_CHARS),
            images: Vec::new(),
        },
    ];
    api.chats.set(chat(), current);
    let unqueue = |key: &str, entry: &str| {
        command(
            key,
            json!({"kind": "unqueue", "entry": entry, "isBackToBox": true}),
        )
    };
    let too_large = api
        .call("chat.command", unqueue("u1", "q-long"))
        .await
        .unwrap_err();
    assert!(
        matches!(&too_large, ApiError::TooLarge { field, .. } if field == "text"),
        "{too_large:?}"
    );
    let gone = api
        .call("chat.command", unqueue("u2", "q-gone"))
        .await
        .unwrap_err();
    assert_eq!(
        gone,
        ApiError::NotFound {
            what: cm_remote::api::Missing::Item
        }
    );
    assert!(
        api.chats.commands().is_empty(),
        "the queue was left as it is"
    );
    api.call("chat.command", unqueue("u3", "q-short"))
        .await
        .unwrap();
    let (_, taken) = api.chats.commands().pop().unwrap();
    assert!(matches!(taken.action, ChatAction::Unqueue { ref entry, .. } if entry == "q-short"));
}

/// `account.options` marks each mode for this phone by the shared rule: `acceptEdits` is one a
/// phone without full access may choose, `auto` and `bypass` are not.
#[tokio::test(start_paused = true)]
async fn account_options_mark_what_this_phone_may_choose() {
    let mut api = connected().await;
    let marks = |options: &Value| -> Vec<(String, bool, bool)> {
        options["modes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mode| {
                (
                    mode["id"].as_str().unwrap().to_owned(),
                    mode["isDangerous"].as_bool().unwrap(),
                    mode["isAllowed"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    let options = api
        .call("account.options", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(options["models"][0]["id"], "sonnet");
    let expected = |full: bool| {
        [
            ("default", false, true),
            ("acceptEdits", false, true),
            ("plan", false, true),
            ("auto", true, full),
            ("bypass", true, full),
        ]
        .map(|(id, dangerous, allowed)| (id.to_owned(), dangerous, allowed))
        .to_vec()
    };
    assert_eq!(marks(&options), expected(false));
    api.switches(true, true).await;
    let options = api
        .call("account.options", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(marks(&options), expected(true));
    let elsewhere = api
        .call(
            "account.options",
            json!({"account": "0194e3a0-0000-7000-8000-00000000beef"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        elsewhere,
        ApiError::NotFound {
            what: cm_remote::api::Missing::Account
        }
    );
}
