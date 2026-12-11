//! A phone's switches and phone remote control's own switch live in the keychain: changing the
//! database around the daemon gives no phone more and turns nothing on, and is recorded; a
//! keychain that says less decides every rule that asks for a switch. A phone without sending
//! can only look.

use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::PermissionModeId;
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::UpdatePairedPhone;
use cm_remote::api::{ApiError, Missing, PhoneCapability};
use cm_remote::{ErrorCode as RemoteCode, Message, Received};
use cm_store::Store;
use serde_json::{Value, json};

use super::api::{Api, chat_json, command, connected, forbidden};
use crate::remote::api::{Notes, PhoneApi, QueuedWhole, Shared};
use crate::remote::secrets::Pairings;
use crate::remote::switches::Switches;
use crate::remote::testing::chats::{FakeChats, FakeMachine, account, chat, live};
use crate::remote::testing::leaky::{self, has_what_a_phone_sees, leaks};
use crate::remote::testing::phone::FakePhone;
use crate::remote::testing::server::{COMPUTER, FakeServer};
use crate::remote::testing::{self, Harness, Options};
use crate::store_handle::StoreHandle;

struct Kept {
    server: Arc<FakeServer>,
    secrets: Arc<dyn SecretStore>,
    store: StoreHandle,
}

impl Kept {
    fn new() -> Self {
        Self {
            server: Arc::new(FakeServer::signed_in()),
            secrets: Arc::new(MemoryStore::new()),
            store: StoreHandle::new(Store::open_in_memory().unwrap()),
        }
    }

    /// The daemon started on what is kept here, with phone remote control `is_enabled`.
    async fn start(&self, is_enabled: bool) -> Harness {
        Harness::with(Options {
            is_enabled,
            server: Arc::clone(&self.server),
            secrets: Arc::clone(&self.secrets),
            store: self.store.clone(),
            ..Options::default()
        })
        .await
    }

    fn pairings(&self) -> Pairings {
        Pairings::decode(&self.secrets.pairings().unwrap().unwrap()).unwrap()
    }

    /// Writes `switches` into every pairing's keychain item, as a program around the daemon
    /// could, leaving the database as it is.
    fn keep_switches(&self, switches: Switches) {
        let mut pairings = self.pairings();
        for keys in pairings.phones.values_mut() {
            keys.switches = switches;
        }
        self.secrets
            .set_pairings(&pairings.encode().unwrap())
            .unwrap();
    }

    /// The daemon started on what is kept here with its remote methods on fakes, and `phone`,
    /// paired before, in a session with it.
    async fn serve(&self, mut phone: FakePhone) -> Api {
        let chats = Arc::new(FakeChats::default());
        let machine = Arc::new(FakeMachine::default());
        let notes = Arc::new(Notes::default());
        let lists = Arc::new(crate::remote::testing::lists::FakeLists::default());
        let shared = Arc::new(Shared {
            chats: Arc::clone(&chats) as Arc<dyn crate::remote::api::Chats>,
            machine: Arc::clone(&machine) as Arc<dyn crate::remote::api::Machine>,
            notes: Arc::clone(&notes),
            accounts: Arc::new(crate::remote::accounts::NoAccounts::default()),
            crews: Arc::new(crate::remote::crew::NoCrews::default()),
            lists: lists.feeds(),
            answers: crate::remote::api::Answers::default(),
            terminals: std::sync::Arc::default(),
        });
        let mut harness = Harness::with(Options {
            is_enabled: true,
            server: Arc::clone(&self.server),
            secrets: Arc::clone(&self.secrets),
            store: self.store.clone(),
            services: Box::new(PhoneApi::new(Arc::clone(&shared))),
            shared,
            desk: Arc::new(crate::remote::push::Away),
        })
        .await;
        let mut conn = harness.relay.connected(COMPUTER).await;
        harness.connect(&mut conn, &mut phone).await;
        let id = harness.status().await.phones[0].id.parse().unwrap();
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

    async fn mismatches(&self, harness: &Harness) -> Vec<Option<String>> {
        harness.status().await;
        self.store
            .call(|store| store.remote_audit(&["switchesMismatch"], 50))
            .await
            .unwrap()
            .into_iter()
            .map(|record| record.phone)
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn the_keychain_holds_the_switches_and_the_database_cannot_give_more() {
    let kept = Kept::new();
    let mut harness = kept.start(true).await;
    let (_conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    harness
        .remote
        .set_phone(UpdatePairedPhone {
            phone: id.clone(),
            name: None,
            can_send: Some(false),
            can_answer: None,
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    let phone_id = id.parse().unwrap();
    assert_eq!(
        kept.pairings().phones[&phone_id].switches,
        Switches::VIEW_ONLY,
        "answering builds on sending, so it went off with it"
    );
    assert!(kept.mismatches(&harness).await.is_empty());
    drop(harness);

    // Something writes full access into the database while the daemon is not looking.
    let mut row = kept
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap()
        .remove(0);
    row.can_full_access = true;
    kept.store
        .call(move |store| store.save_remote_phone(&row))
        .await
        .unwrap();

    let harness = kept.start(true).await;
    let status = harness.status().await;
    let phone = &status.phones[0];
    assert!(!phone.can_use_full_access && !phone.can_send && !phone.can_answer);
    assert_eq!(kept.mismatches(&harness).await, [Some(id)]);
    let rows = kept
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert!(!rows[0].can_full_access, "the copy says what holds again");
    assert!(!kept.pairings().phones[&phone_id].switches.can_full_access);
}

#[tokio::test(start_paused = true)]
async fn a_switch_turned_on_in_the_database_does_not_turn_phone_remote_on() {
    let kept = Kept::new();
    let mut harness = kept.start(true).await;
    let (_conn, _phone) = harness.paired().await;
    harness.remote.set_enabled(false, None).await.unwrap();
    assert!(kept.pairings().is_off);
    drop(harness);

    // The preference says on, as if a program had changed it.
    let harness = kept.start(true).await;
    let status = harness.status().await;
    assert!(!status.is_enabled);
    assert_eq!(status.link.state, cm_proto::RemoteLinkState::Off);
    assert_eq!(kept.mismatches(&harness).await, [None]);

    let status = harness
        .remote
        .set_enabled(true, testing::VERIFIED)
        .await
        .unwrap();
    assert!(status.is_enabled);
    assert!(!kept.pairings().is_off);
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_may_not_send_can_only_look() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    let id = harness.status().await.phones[0].id.clone();
    harness
        .remote
        .set_phone(UpdatePairedPhone {
            phone: id,
            name: None,
            can_send: Some(false),
            can_answer: Some(false),
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    let (_, payload) = conn.next_data().await;
    let Some(Received::Message(Message::Event(event))) = phone.receive(&payload) else {
        panic!("a capabilities event");
    };
    let body = String::from_utf8(event.body.to_vec()).unwrap();
    assert!(body.contains("view") && !body.contains("send"), "{body}");

    let refused = harness
        .call(&mut conn, &mut phone, "folder.list", r#"{"account":"a"}"#)
        .await;
    let error = refused.result.unwrap_err();
    assert_eq!(error.code, RemoteCode::Forbidden);
    tokio::time::sleep(Duration::from_millis(10)).await;
}

fn start_in(mode: &str) -> Value {
    json!({"account": account(), "folder": "f-app", "key": format!("start-{mode}"), "text": "hi",
           "mode": mode, "confirmDangerous": mode == "bypass"})
}

fn set_mode(key: &str, mode: &str) -> Value {
    command(
        key,
        json!({"kind": "setMode", "mode": mode, "confirmDangerous": mode == "bypass"}),
    )
}

/// The keychain says less than the database: what the keychain says holds, the database's copy
/// comes down to it, and each rule that asks for a switch goes by it. Without full access in the
/// keychain, `auto` and `bypass` are refused for it while `acceptEdits` is not; without the switch
/// to answer as well, `acceptEdits` is refused for that, and so are `auto` and `bypass` first.
#[tokio::test(start_paused = true)]
async fn a_keychain_that_says_less_than_the_database_decides_every_rule() {
    let kept = Kept::new();
    let mut phone = FakePhone::new(1);
    {
        let mut harness = kept.start(true).await;
        let (_, mut conn) = harness.begin().await;
        let id = harness.pair(&mut conn, &mut phone).await;
        harness
            .remote
            .set_phone(UpdatePairedPhone {
                phone: id.to_string(),
                name: None,
                can_send: None,
                can_answer: None,
                can_use_full_access: Some(true),
                can_start_stop: None,
                can_use_terminal: None,
            })
            .await
            .unwrap();
    }
    let without_full_access = Switches {
        can_full_access: false,
        ..Switches::NEW_PHONE
    };
    let without_answering = Switches {
        can_answer: false,
        ..without_full_access
    };
    let phases = [
        (without_full_access, ["view", "send", "answer"].as_slice()),
        (without_answering, ["view", "send"].as_slice()),
    ];
    for (round, (switches, capabilities)) in phases.into_iter().enumerate() {
        kept.keep_switches(switches);
        let mut api = kept.serve(phone).await;
        let status = api.harness.status().await;
        let shown = &status.phones[0];
        assert_eq!(
            (shown.can_send, shown.can_answer, shown.can_use_full_access),
            (true, switches.can_answer, false),
            "the keychain's, not the database's"
        );
        let rows = kept
            .store
            .call(|store| store.remote_phones())
            .await
            .unwrap();
        assert_eq!(
            (rows[0].can_answer, rows[0].can_full_access),
            (switches.can_answer, false),
            "the copy came down to what holds"
        );
        assert_eq!(
            kept.mismatches(&api.harness).await.len(),
            round + 1,
            "recorded each time"
        );
        let info = api
            .call("computer.get", json!({"chat": {"protocol": 1}}))
            .await
            .unwrap();
        assert_eq!(info["capabilities"], json!(capabilities));

        let lacking = if switches.can_answer {
            PhoneCapability::FullAccess
        } else {
            PhoneCapability::Answer
        };
        api.chats.set(chat(), live(PermissionModeId::Default));
        for mode in ["auto", "bypass"] {
            assert_eq!(
                api.call("chat.command", set_mode(&format!("into-{mode}"), mode))
                    .await,
                forbidden(lacking),
                "{mode}"
            );
            assert_eq!(
                api.call("chat.start", start_in(mode)).await,
                forbidden(lacking),
                "{mode}"
            );
        }
        let into_edits = api
            .call("chat.command", set_mode("into-edits", "acceptEdits"))
            .await;
        let started_in_edits = api.call("chat.start", start_in("acceptEdits")).await;
        if switches.can_answer {
            assert!(into_edits.is_ok(), "{into_edits:?}");
            assert!(started_in_edits.is_ok(), "{started_in_edits:?}");
        } else {
            assert_eq!(into_edits, forbidden(PhoneCapability::Answer));
            assert_eq!(started_in_edits, forbidden(PhoneCapability::Answer));
        }

        // Where the conversation already is, set at the computer.
        api.chats.set(chat(), live(PermissionModeId::Auto));
        let send = command("go-on-auto", json!({"kind": "send", "text": "go on"}));
        assert_eq!(api.call("chat.command", send).await, forbidden(lacking));
        api.chats.set(chat(), live(PermissionModeId::AcceptEdits));
        let send = command("go-on-edits", json!({"kind": "send", "text": "go on"}));
        let sent = api.call("chat.command", send).await;
        if switches.can_answer {
            assert!(sent.is_ok(), "{sent:?}");
        } else {
            assert_eq!(sent, forbidden(PhoneCapability::Answer));
        }
        assert!(
            api.call("chat.command", set_mode("calm", "default"))
                .await
                .is_ok(),
            "a phone may always take it back to a mode that asks"
        );
        let Api {
            phone: kept_phone, ..
        } = api;
        phone = kept_phone;
    }
}

/// With the switch to send off a phone can only look: it reads the list, a conversation, its
/// history and a whole text as before, with what no phone sees kept back as before, and every way
/// to change something is refused before the chat service hears of it.
#[tokio::test(start_paused = true)]
async fn a_phone_that_may_not_send_reads_everything_and_changes_nothing() {
    let mut api = connected().await;
    api.chats.hold(leaky::items());
    let mut state = live(PermissionModeId::Default);
    state.queued = vec![QueuedWhole {
        id: "q1".to_owned(),
        text: "看一下登入".to_owned(),
        images: Vec::new(),
    }];
    api.chats.set(chat(), state);
    api.harness
        .remote
        .set_phone(UpdatePairedPhone {
            phone: api.id.to_string(),
            name: None,
            can_send: Some(false),
            can_answer: None,
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    let (subscription, changed) = api.next_event().await;
    assert_eq!(subscription, 0);
    assert_eq!(changed["kind"], "capabilitiesChanged");
    assert_eq!(
        changed["capabilities"],
        json!(["view"]),
        "answering went off with sending"
    );

    let refused = forbidden(PhoneCapability::Send);
    for (key, action) in [
        ("send", json!({"kind": "send", "text": "go on"})),
        ("stop", json!({"kind": "stop"})),
        ("plan", json!({"kind": "setMode", "mode": "plan"})),
        ("edits", json!({"kind": "setMode", "mode": "acceptEdits"})),
        ("auto", json!({"kind": "setMode", "mode": "auto"})),
        ("model", json!({"kind": "setModel", "model": "opus"})),
        (
            "take-back",
            json!({"kind": "unqueue", "entry": "q1", "isBackToBox": true}),
        ),
    ] {
        assert_eq!(
            api.call("chat.command", command(key, action.clone())).await,
            refused,
            "{action}"
        );
    }
    let start = json!({"account": account(), "folder": "f-app", "key": "n1", "text": "hi"});
    assert_eq!(api.call("chat.start", start).await, refused);
    assert!(api.chats.commands().is_empty());
    assert!(api.chats.starts().is_empty());

    let list = api.call("chat.list", json!({})).await;
    assert!(list.is_ok(), "{list:?}");
    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let page = api
        .call("chat.items", json!({"chat": chat_json(), "cursor": "o99"}))
        .await
        .unwrap();
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        leaky::items().len(),
        "it pages back through the whole history"
    );
    for received in [&opened, &page] {
        let text = received.to_string();
        assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
        assert!(has_what_a_phone_sees(&text), "{text}");
    }
    let whole = api
        .call("chat.itemText", json!({"chat": chat_json(), "item": "a1"}))
        .await;
    assert!(whole.is_ok(), "{whole:?}");
    assert_eq!(
        api.call(
            "chat.itemText",
            json!({"chat": chat_json(), "item": "bash"})
        )
        .await,
        Err(ApiError::NotFound {
            what: Missing::Item
        }),
        "what no phone reads stays kept back"
    );
}

fn change(
    phone: &str,
    send: Option<bool>,
    answer: Option<bool>,
    full: Option<bool>,
) -> UpdatePairedPhone {
    UpdatePairedPhone {
        phone: phone.to_owned(),
        name: None,
        can_send: send,
        can_answer: answer,
        can_use_full_access: full,
        can_start_stop: None,
        can_use_terminal: None,
    }
}

/// Each switch builds on the one before it, in the daemon whatever the settings show: turning
/// one off turns off what builds on it, in the keychain, the database's copy, the answer and
/// the audit log; turning one on over one that is off is refused before the system is asked.
#[tokio::test(start_paused = true)]
async fn each_switch_builds_on_the_one_before_it() {
    let kept = Kept::new();
    let mut harness = kept.start(true).await;
    let (_conn, _phone) = harness.paired().await;
    let id = harness.status().await.phones[0].id.clone();
    let phone_id = id.parse().unwrap();
    let all = harness
        .remote
        .set_phone(change(&id, None, None, Some(true)))
        .await
        .unwrap();
    assert!(all.can_send && all.can_answer && all.can_use_full_access);

    let lowered = harness
        .remote
        .set_phone(change(&id, None, Some(false), None))
        .await
        .unwrap();
    assert_eq!(
        (
            lowered.can_send,
            lowered.can_answer,
            lowered.can_use_full_access
        ),
        (true, false, false),
        "full access went off with answering"
    );
    assert_eq!(
        kept.pairings().phones[&phone_id].switches,
        Switches::BEFORE_KEPT
    );
    let rows = kept
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert_eq!(
        (rows[0].can_answer, rows[0].can_full_access),
        (false, false)
    );
    harness.status().await;
    let revoked = kept
        .store
        .call(|store| store.remote_audit(&["answerRevoked", "fullAccessRevoked"], 10))
        .await
        .unwrap();
    assert_eq!(revoked.len(), 2, "each switch that went off is recorded");

    let asked = harness.presence.asked();
    let refused = harness
        .remote
        .set_phone(change(&id, None, None, Some(true)))
        .await
        .unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::InvalidRequest);
    assert_eq!(refused.param("needs"), Some("canAnswer"));
    harness
        .remote
        .set_phone(change(&id, Some(false), None, None))
        .await
        .unwrap();
    let refused = harness
        .remote
        .set_phone(change(&id, None, Some(true), None))
        .await
        .unwrap_err();
    assert_eq!(refused.param("needs"), Some("canSend"));
    let contrary = harness
        .remote
        .set_phone(change(&id, Some(false), Some(true), None))
        .await
        .unwrap_err();
    assert_eq!(contrary.param("needs"), Some("canSend"));
    assert_eq!(
        harness.presence.asked(),
        asked,
        "nothing was asked for them"
    );
    let status = harness.status().await;
    let shown = &status.phones[0];
    assert!(!shown.can_send && !shown.can_answer && !shown.can_use_full_access);

    let together = harness
        .remote
        .set_phone(change(&id, Some(true), Some(true), Some(true)))
        .await
        .unwrap();
    assert!(together.can_send && together.can_answer && together.can_use_full_access);
    assert_eq!(harness.presence.asked(), asked + 1, "once for all three");
}

/// A keychain written before the switches built on each other, or around the daemon, that has a
/// phone answer or use full access without sending: the phone can only look, and the keychain
/// and the database come down to that.
#[tokio::test(start_paused = true)]
async fn a_switch_kept_on_over_one_that_is_off_counts_as_off() {
    let kept = Kept::new();
    let mut phone = FakePhone::new(1);
    {
        let mut harness = kept.start(true).await;
        let (_, mut conn) = harness.begin().await;
        harness.pair(&mut conn, &mut phone).await;
    }
    kept.keep_switches(Switches {
        can_send: false,
        can_answer: true,
        can_full_access: true,
        can_start_stop: false,
        can_terminal: true,
    });
    let mut api = kept.serve(phone).await;
    let status = api.harness.status().await;
    let shown = &status.phones[0];
    assert!(!shown.can_send && !shown.can_answer && !shown.can_use_full_access);
    let info = api
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    assert_eq!(info["capabilities"], json!(["view"]));
    assert_eq!(
        kept.pairings().phones.values().next().unwrap().switches,
        Switches::VIEW_ONLY
    );
    let rows = kept
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert_eq!(
        (rows[0].can_answer, rows[0].can_full_access),
        (false, false)
    );
}
