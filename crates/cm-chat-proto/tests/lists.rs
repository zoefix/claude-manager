//! The wire shape of the list, history paging, item text, images and `chat.hello`.

mod common;

use cm_chat_proto::{
    AttentionReason, CHAT_PROTOCOL, Capability, ChatHello, ChatHelloReply, ChatImageChunk,
    ChatImageQuery, ChatItemsPage, ChatItemsQuery, ChatListChanged, ChatListEntry, ChatListPage,
    ChatListQuery, ChatNeed, ConversationState, ImageType, ItemTextPage, ItemTextQuery, KeptCopy,
    MarkChatSeen, Provider, ViewerRef,
};
use common::{AT, INSTANCE, at, chat, chat_json, instance, pins};
use serde_json::{Value, json};

fn entry() -> ChatListEntry {
    ChatListEntry {
        chat: chat(),
        provider: Provider::Claude,
        title: "Fix auth".to_owned(),
        project: "app".to_owned(),
        worktree: Some("auth".to_owned()),
        updated_at: at(),
        state: ConversationState::NeedsAnswer,
        need: Some(ChatNeed::Terminal {
            reason: AttentionReason::Question,
            is_expired: false,
            prompt: None,
        }),
        is_unseen: true,
        is_linux_only: false,
        parent: Some("44444444-2222-4333-8444-555555555555".to_owned()),
        is_headless: false,
        previous: Vec::new(),
    }
}

fn entry_json() -> Value {
    json!({
        "chat": chat_json(),
        "title": "Fix auth",
        "project": "app",
        "worktree": "auth",
        "updatedAt": AT,
        "state": "needsAnswer",
        "need": { "kind": "terminal", "reason": "question" },
        "isUnseen": true,
        "isLinuxOnly": false,
        "parent": "44444444-2222-4333-8444-555555555555",
        "isHeadless": false,
    })
}

#[test]
fn pins_the_list() {
    pins(
        &ChatListQuery {
            instance: Some(instance()),
            cursor: Some("c-2".to_owned()),
            limit: Some(50),
        },
        json!({ "instance": INSTANCE, "cursor": "c-2", "limit": 50 }),
    );
    pins(&ChatListQuery::default(), json!({}));
    pins(
        &ChatListPage {
            live: vec![entry()],
            recent: Vec::new(),
            cursor: None,
        },
        json!({ "live": [entry_json()], "recent": [] }),
    );
    pins(
        &ChatListChanged { entry: entry() },
        json!({ "entry": entry_json() }),
    );
}

/// An entry of Claude's says nothing of a provider, and one that says nothing is Claude's, as
/// before there was another.
#[test]
fn only_an_entry_that_is_not_claudes_names_its_provider() {
    assert_eq!(entry_json().get("provider"), None);
    pins(&entry(), entry_json());
    let mut codex = entry();
    codex.provider = Provider::Codex;
    let mut json = entry_json();
    json["provider"] = json!("codex");
    pins(&codex, json);
    // One a newer computer added is kept as unknown rather than failing the whole list.
    let mut newer = entry_json();
    newer["provider"] = json!("later");
    let read: ChatListEntry = serde_json::from_value(newer).expect("deserializes");
    assert_eq!(read.provider, Provider::Unknown);
}

#[test]
fn a_headless_conversation_says_so() {
    let mut headless = entry();
    headless.is_headless = true;
    let mut json = entry_json();
    json["isHeadless"] = json!(true);
    pins(&headless, json);
    // What an older daemon sent reads as not headless.
    let mut older = entry_json();
    older
        .as_object_mut()
        .expect("an object")
        .remove("isHeadless");
    let read: ChatListEntry = serde_json::from_value(older).expect("deserializes");
    assert!(!read.is_headless);
}

#[test]
fn an_entry_names_the_sessions_it_went_on_from_and_older_readers_pass_it_by() {
    let mut successor = entry();
    successor.parent = None;
    successor.previous = vec![
        "55555555-2222-4333-8444-555555555555".to_owned(),
        "66666666-2222-4333-8444-555555555555".to_owned(),
    ];
    let mut json = entry_json();
    json.as_object_mut().expect("an object").remove("parent");
    json["previous"] = json!([
        "55555555-2222-4333-8444-555555555555",
        "66666666-2222-4333-8444-555555555555"
    ]);
    pins(&successor, json.clone());
    // What an older daemon sent reads as none.
    let mut older = entry_json();
    older.as_object_mut().expect("an object").remove("parent");
    let read: ChatListEntry = serde_json::from_value(older).expect("deserializes");
    assert!(read.previous.is_empty());
    // A reader built before the field, as the phones are, passes it by.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Older {
        title: String,
        state: ConversationState,
        #[serde(default)]
        parent: Option<String>,
    }
    let read: Older = serde_json::from_value(json).expect("unknown fields are passed by");
    assert_eq!(
        (read.title.as_str(), read.state, read.parent),
        ("Fix auth", ConversationState::NeedsAnswer, None)
    );
}

#[test]
fn pins_history_paging_item_text_and_images() {
    pins(
        &ChatItemsQuery {
            chat: chat(),
            cursor: "c-1".to_owned(),
            limit: Some(100),
        },
        json!({ "chat": chat_json(), "cursor": "c-1", "limit": 100 }),
    );
    pins(
        &ChatItemsPage {
            items: Vec::new(),
            earlier: Some("c-0".to_owned()),
            kept: None,
        },
        json!({ "items": [], "earlier": "c-0" }),
    );
    pins(
        &ChatItemsPage {
            items: Vec::new(),
            earlier: None,
            kept: Some(KeptCopy {
                until: at(),
                is_cut: false,
            }),
        },
        json!({ "items": [], "kept": { "until": AT } }),
    );
    pins(
        &ItemTextQuery {
            chat: chat(),
            item: "text-t1-0".to_owned(),
            offset: 65_536,
        },
        json!({ "chat": chat_json(), "item": "text-t1-0", "offset": 65536 }),
    );
    pins(
        &ItemTextPage {
            text: "more".to_owned(),
            next: Some(327_680),
        },
        json!({ "text": "more", "next": 327680 }),
    );
    pins(
        &ChatImageQuery {
            chat: chat(),
            image: "img-1".to_owned(),
            offset: 0,
        },
        json!({ "chat": chat_json(), "image": "img-1", "offset": 0 }),
    );
    pins(
        &ChatImageChunk {
            media_type: ImageType::Gif,
            data: "R0lGOD".to_owned(),
            next: None,
        },
        json!({ "mediaType": "image/gif", "data": "R0lGOD" }),
    );
}

#[test]
fn pins_the_hello_and_every_capability() {
    pins(
        &ChatHello {
            protocol: CHAT_PROTOCOL,
            capabilities: vec![Capability::Images, Capability::PlanModes],
        },
        json!({ "protocol": 1, "capabilities": ["images", "planModes"] }),
    );
    pins(
        &ChatHelloReply {
            protocol: 1,
            min_protocol: 1,
            capabilities: Capability::V1.to_vec(),
            viewer: None,
        },
        json!({
            "protocol": 1,
            "minProtocol": 1,
            "capabilities": ["images", "queue", "planModes", "fullAccess", "itemText", "history"],
        }),
    );
    pins(
        &ChatHelloReply {
            protocol: 1,
            min_protocol: 1,
            capabilities: vec![Capability::Images, Capability::ImageParts],
            viewer: Some(ViewerRef {
                id: "phone-7c1d".to_owned(),
                name: Some("Zoe's iPhone".to_owned()),
            }),
        },
        json!({
            "protocol": 1,
            "minProtocol": 1,
            "capabilities": ["images", "imageParts"],
            "viewer": { "id": "phone-7c1d", "name": "Zoe's iPhone" },
        }),
    );
    let desktop: Vec<Value> = Capability::DESKTOP
        .iter()
        .map(|capability| serde_json::to_value(capability).expect("serializes"))
        .collect();
    assert_eq!(
        desktop,
        [
            "slashCommands",
            "tasks",
            "subSessions",
            "terminal",
            "desktopControls",
            "skipQuestions",
            "retry",
            "takeOver"
        ]
    );
}

#[test]
fn pins_marking_a_conversation_seen() {
    pins(
        &MarkChatSeen { chat: chat() },
        json!({ "chat": chat_json() }),
    );
}
