//! The wire shape of commands, starting a conversation, images and the results.

mod common;

use cm_chat_proto::desktop::DesktopWorktreeBase;
use cm_chat_proto::{
    AddChatImage, CardAnswer, ChatAction, ChatCommand, ChatCommandResult, ChatImage,
    ChatImageAdded, ChatItem, ChatStarted, ImageType, ItemBody, PermissionDecision,
    PermissionModeId, Provider, ResumeChat, SendWhen, StartChat, TerminalSize, WorktreeStart,
};
use common::{AT, INSTANCE, SESSION, at, chat, chat_json, instance, pins};
use serde_json::{Value, json};

fn command(action: ChatAction) -> ChatCommand {
    ChatCommand {
        chat: chat(),
        key: "k-1".to_owned(),
        action,
        viewer: None,
    }
}

fn command_json(action: Value) -> Value {
    json!({ "chat": chat_json(), "key": "k-1", "action": action })
}

#[test]
fn pins_every_action() {
    let cases = [
        (
            ChatAction::Send {
                text: "run the tests".to_owned(),
                images: vec!["img-1".to_owned()],
                when: SendWhen::Now,
            },
            json!({ "kind": "send", "text": "run the tests", "images": ["img-1"], "when": "now" }),
        ),
        (ChatAction::Stop, json!({ "kind": "stop" })),
        (
            ChatAction::Answer {
                card: "request-7".to_owned(),
                answer: CardAnswer::Permission {
                    decision: PermissionDecision::AllowSession,
                    option: None,
                    note: None,
                },
            },
            json!({ "kind": "answer", "card": "request-7", "answer": { "kind": "permission", "decision": "allowSession" } }),
        ),
        (
            ChatAction::SetMode {
                mode: PermissionModeId::Bypass,
                confirm_dangerous: true,
            },
            json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }),
        ),
        (
            ChatAction::SetModel {
                model: "opus[1m]".to_owned(),
            },
            json!({ "kind": "setModel", "model": "opus[1m]" }),
        ),
        (
            ChatAction::SetEffort {
                level: "xhigh".to_owned(),
            },
            json!({ "kind": "setEffort", "level": "xhigh" }),
        ),
        (
            ChatAction::Unqueue {
                entry: "q1".to_owned(),
                is_back_to_box: true,
            },
            json!({ "kind": "unqueue", "entry": "q1", "isBackToBox": true }),
        ),
        (ChatAction::Retry, json!({ "kind": "retry" })),
    ];
    for (action, json) in cases {
        pins(&command(action), command_json(json));
    }
}

#[test]
fn reads_a_send_without_images_or_when_as_queued_text() {
    let read: ChatCommand =
        serde_json::from_value(command_json(json!({ "kind": "send", "text": "hi" })))
            .expect("reads");
    assert_eq!(
        read.action,
        ChatAction::Send {
            text: "hi".to_owned(),
            images: Vec::new(),
            when: SendWhen::Queue,
        }
    );
}

#[test]
fn pins_starting_a_conversation() {
    pins(
        &StartChat {
            engine: None,
            provider: None,
            instance: instance(),
            folder: "/Users/me/app".to_owned(),
            key: "s-1".to_owned(),
            text: "Fix the login".to_owned(),
            images: Vec::new(),
            mode: Some(PermissionModeId::Plan),
            confirm_dangerous: false,
            model: Some("opus".to_owned()),
            effort: Some("high".to_owned()),
            worktree: Some("login".to_owned()),
            worktree_start: None,
            host: None,
            resume: None,
            size: None,
            parent: None,
        },
        json!({
            "instance": INSTANCE,
            "folder": "/Users/me/app",
            "key": "s-1",
            "text": "Fix the login",
            "images": [],
            "mode": "plan",
            "model": "opus",
            "effort": "high",
            "worktree": "login",
        }),
    );
    pins(
        &ChatStarted {
            chat: chat(),
            host: None,
        },
        json!({ "chat": chat_json() }),
    );
}

#[test]
fn pins_a_desktop_tab_starting_or_taking_up_a_conversation() {
    pins(
        &StartChat {
            engine: None,
            provider: None,
            instance: instance(),
            folder: "/Users/me/app".to_owned(),
            key: "s-2".to_owned(),
            text: String::new(),
            images: Vec::new(),
            mode: None,
            confirm_dangerous: false,
            model: None,
            effort: None,
            worktree: None,
            worktree_start: None,
            host: Some("h1".to_owned()),
            resume: Some(ResumeChat {
                session: SESSION.to_owned(),
                is_fork: true,
                take_over: false,
                unarchive: false,
            }),
            size: Some(TerminalSize {
                cols: 120,
                rows: 40,
            }),
            parent: Some("44444444-2222-4333-8444-555555555555".to_owned()),
        },
        json!({
            "instance": INSTANCE,
            "folder": "/Users/me/app",
            "key": "s-2",
            "text": "",
            "images": [],
            "host": "h1",
            "resume": { "session": SESSION, "isFork": true },
            "size": { "cols": 120, "rows": 40 },
            "parent": "44444444-2222-4333-8444-555555555555",
        }),
    );
    pins(
        &ChatStarted {
            chat: chat(),
            host: Some("h1".to_owned()),
        },
        json!({ "chat": chat_json(), "host": "h1" }),
    );
    let without_text: StartChat =
        serde_json::from_value(json!({ "instance": INSTANCE, "folder": "/w", "key": "s-3" }))
            .expect("reads");
    assert_eq!(without_text.text, "");
}

#[test]
fn pins_whom_a_new_conversation_is_with() {
    let start = |provider: Option<&str>| {
        let mut start = json!({
            "instance": INSTANCE, "folder": "/w", "key": "s-5", "text": "", "images": [],
            "host": "h1",
        });
        if let Some(provider) = provider {
            start["provider"] = json!(provider);
        }
        start
    };
    for (word, provider) in [
        (None, None),
        (Some("claude"), Some(Provider::Claude)),
        (Some("codex"), Some(Provider::Codex)),
    ] {
        let read: StartChat = serde_json::from_value(start(word)).expect("reads");
        assert_eq!(read.provider, provider);
        pins(&read, start(word));
    }
}

#[test]
fn pins_that_the_person_takes_a_conversation_over() {
    pins(
        &ResumeChat {
            session: SESSION.to_owned(),
            is_fork: false,
            take_over: true,
            unarchive: false,
        },
        json!({ "session": SESSION, "isFork": false, "takeOver": true }),
    );
    let without: ResumeChat = serde_json::from_value(json!({ "session": SESSION })).expect("reads");
    assert!(!without.is_fork && !without.take_over && !without.unarchive);
}

#[test]
fn pins_that_the_person_has_a_conversation_back() {
    pins(
        &ResumeChat {
            session: SESSION.to_owned(),
            is_fork: false,
            take_over: false,
            unarchive: true,
        },
        json!({ "session": SESSION, "isFork": false, "unarchive": true }),
    );
}

#[test]
fn pins_a_desktop_tab_starting_in_full_access_and_a_worktree_of_its_choosing() {
    let tab = |worktree_start| StartChat {
        engine: None,
        provider: None,
        instance: instance(),
        folder: "/Users/me/app".to_owned(),
        key: "s-4".to_owned(),
        text: String::new(),
        images: Vec::new(),
        mode: Some(PermissionModeId::Bypass),
        confirm_dangerous: true,
        model: None,
        effort: None,
        worktree: None,
        worktree_start,
        host: Some("h1".to_owned()),
        resume: None,
        size: None,
        parent: None,
    };
    let wire = |worktree_start: Value| {
        json!({
            "instance": INSTANCE,
            "folder": "/Users/me/app",
            "key": "s-4",
            "text": "",
            "images": [],
            "mode": "bypass",
            "confirmDangerous": true,
            "host": "h1",
            "worktreeStart": worktree_start,
        })
    };
    pins(
        &tab(Some(WorktreeStart {
            name: None,
            base: Some(DesktopWorktreeBase::Head),
            sets_base: true,
            is_existing: false,
        })),
        wire(json!({ "base": "head", "setsBase": true })),
    );
    pins(
        &tab(Some(WorktreeStart {
            name: Some("login".to_owned()),
            base: None,
            sets_base: false,
            is_existing: true,
        })),
        wire(json!({ "name": "login", "isExisting": true })),
    );
    pins(&tab(Some(WorktreeStart::default())), wire(json!({})));
    let plain: StartChat =
        serde_json::from_value(json!({ "instance": INSTANCE, "folder": "/w", "key": "s-5" }))
            .expect("reads");
    assert!(!plain.confirm_dangerous && plain.worktree_start.is_none());
    assert!(
        serde_json::to_value(&plain)
            .unwrap()
            .get("confirmDangerous")
            .is_none(),
        "left out while false"
    );
}

#[test]
fn pins_a_command_from_a_desktop_window() {
    let mut from_window = command(ChatAction::Stop);
    from_window.viewer = Some("w1:tab".to_owned());
    pins(
        &from_window,
        json!({ "chat": chat_json(), "key": "k-1", "action": { "kind": "stop" }, "viewer": "w1:tab" }),
    );
}

#[test]
fn pins_adding_an_image() {
    pins(
        &AddChatImage {
            instance: instance(),
            data: "iVBORw0KGgo=".to_owned(),
            upload: None,
            offset: None,
            total: None,
        },
        json!({ "instance": INSTANCE, "data": "iVBORw0KGgo=" }),
    );
    pins(
        &ChatImageAdded {
            id: "img-1".to_owned(),
            image: ChatImage {
                id: "img-1".to_owned(),
                media_type: ImageType::Jpeg,
                bytes: 10,
                thumbnail: None,
            },
            next: None,
        },
        json!({ "id": "img-1", "image": { "id": "img-1", "mediaType": "image/jpeg", "bytes": 10 } }),
    );
}

#[test]
fn pins_an_image_sent_in_parts() {
    let first = AddChatImage {
        instance: instance(),
        data: "iVBORw0KGgo=".to_owned(),
        upload: None,
        offset: Some(0),
        total: Some(300_000),
    };
    assert!(first.is_part());
    pins(
        &first,
        json!({ "instance": INSTANCE, "data": "iVBORw0KGgo=", "offset": 0, "total": 300_000 }),
    );
    pins(
        &ChatImageAdded {
            id: "img-2".to_owned(),
            image: ChatImage {
                id: "img-2".to_owned(),
                media_type: ImageType::Unknown,
                bytes: 300_000,
                thumbnail: None,
            },
            next: Some(8),
        },
        json!({ "id": "img-2", "image": { "id": "img-2", "mediaType": "unknown", "bytes": 300_000 }, "next": 8 }),
    );
    let later = AddChatImage {
        upload: Some("img-2".to_owned()),
        offset: Some(8),
        ..first
    };
    pins(
        &later,
        json!({ "instance": INSTANCE, "data": "iVBORw0KGgo=", "upload": "img-2", "offset": 8, "total": 300_000 }),
    );
}

#[test]
fn pins_every_result_already_answered_included() {
    pins(&ChatCommandResult::Done, json!({ "outcome": "done" }));
    pins(
        &ChatCommandResult::Queued { position: 3 },
        json!({ "outcome": "queued", "position": 3 }),
    );
    let card = ChatItem {
        id: "request-7".to_owned(),
        order: 4,
        at: at(),
        fallback: None,
        body: ItemBody::Command {
            name: "x".to_owned(),
            text: String::new(),
        },
    };
    pins(
        &ChatCommandResult::AlreadyAnswered { item: card },
        json!({
            "outcome": "alreadyAnswered",
            "item": { "id": "request-7", "order": 4, "at": AT, "body": { "kind": "command", "name": "x", "text": "" } },
        }),
    );
    pins(
        &ChatCommandResult::Withdrawn {
            text: "the whole message".to_owned(),
            images: vec![ChatImage {
                id: "img-3".to_owned(),
                media_type: ImageType::Png,
                bytes: 7,
                thumbnail: None,
            }],
        },
        json!({
            "outcome": "withdrawn",
            "text": "the whole message",
            "images": [{ "id": "img-3", "mediaType": "image/png", "bytes": 7 }],
        }),
    );
    pins(&SendWhen::Queue, json!("queue"));
    pins(&SendWhen::Now, json!("now"));
    pins(&SendWhen::NextStep, json!("nextStep"));
}
