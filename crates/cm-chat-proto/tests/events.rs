//! The wire shape of events, status, controls, the queue and opening a conversation.

mod common;

use cm_chat_proto::{
    AttentionReason, CannotResume, CannotSend, ChatControls, ChatEndReason, ChatEvent,
    ChatEventBatch, ChatEventBody, ChatItem, ChatNeed, ChatOpened, ChatSnapshot, ChatStatus,
    CloseChat, ConversationState, ItemBody, KeptCopy, ModelChoice, OpenChat, PermissionModeId,
    Provider, QueuedMessage, Switching,
};
use common::{AT, at, chat, chat_json, pins};
use serde_json::{Value, json};

fn event(body: ChatEventBody) -> ChatEvent {
    ChatEvent {
        seq: 12,
        at: at(),
        body,
    }
}

fn event_json(body: Value) -> Value {
    json!({ "seq": 12, "at": AT, "body": body })
}

fn assistant() -> ChatItem {
    ChatItem {
        id: "text-t1-0".to_owned(),
        order: 11,
        at: at(),
        fallback: None,
        body: ItemBody::Assistant {
            text: "Hi".to_owned(),
            text_total: None,
            is_streaming: true,
        },
    }
}

fn assistant_json() -> Value {
    json!({ "id": "text-t1-0", "order": 11, "at": AT, "body": { "kind": "assistant", "text": "Hi", "isStreaming": true } })
}

fn status() -> ChatStatus {
    ChatStatus {
        state: ConversationState::NeedsApproval,
        need: Some(ChatNeed::Approval {
            tool: "Bash".to_owned(),
            subject: "pnpm test".to_owned(),
        }),
        is_live: true,
        turn_started_at: Some(at()),
        turn_tokens: 420,
        cannot_send: Some(CannotSend::InTerminal),
        cannot_resume: None,
        is_unseen: false,
        engine_block: None,
        cannot_start: None,
        codex_block: None,
    }
}

fn status_json() -> Value {
    json!({
        "state": "needsApproval",
        "need": { "kind": "approval", "tool": "Bash", "subject": "pnpm test" },
        "isLive": true,
        "turnStartedAt": AT,
        "turnTokens": 420,
        "cannotSend": "inTerminal",
    })
}

fn controls() -> ChatControls {
    ChatControls {
        mode: Some(PermissionModeId::AcceptEdits),
        modes: vec![
            PermissionModeId::Default,
            PermissionModeId::Plan,
            PermissionModeId::Bypass,
        ],
        model: Some("claude-opus-5-5".to_owned()),
        models: vec![ModelChoice {
            id: "opus".to_owned(),
            label: "Opus 5.5".to_owned(),
            ..ModelChoice::default()
        }],
        effort: Some("high".to_owned()),
        efforts: vec!["low".to_owned(), "high".to_owned()],
        switching: Some(Switching {
            mode: None,
            model: Some("sonnet".to_owned()),
            effort: Some("max".to_owned()),
        }),
        picked_model: None,
        model_options: Vec::new(),
    }
}

fn controls_json() -> Value {
    json!({
        "mode": "acceptEdits",
        "modes": ["default", "plan", "bypass"],
        "model": "claude-opus-5-5",
        "models": [{ "id": "opus", "label": "Opus 5.5" }],
        "effort": "high",
        "efforts": ["low", "high"],
        "switching": { "model": "sonnet", "effort": "max" },
    })
}

fn queued() -> QueuedMessage {
    QueuedMessage {
        id: "q1".to_owned(),
        key: "k-1".to_owned(),
        text: "and then lint".to_owned(),
        images: Vec::new(),
        is_failed: false,
        stage: None,
    }
}

fn queued_json() -> Value {
    json!({ "id": "q1", "key": "k-1", "text": "and then lint", "images": [], "isFailed": false })
}

#[test]
fn pins_every_event_body() {
    let cases = [
        (
            ChatEventBody::ItemAdded { item: assistant() },
            json!({ "kind": "itemAdded", "item": assistant_json() }),
        ),
        (
            ChatEventBody::ItemChanged { item: assistant() },
            json!({ "kind": "itemChanged", "item": assistant_json() }),
        ),
        (
            ChatEventBody::TextAppended {
                id: "text-t1-0".to_owned(),
                text: " there".to_owned(),
            },
            json!({ "kind": "textAppended", "id": "text-t1-0", "text": " there" }),
        ),
        (
            ChatEventBody::StatusChanged { status: status() },
            json!({ "kind": "statusChanged", "status": status_json() }),
        ),
        (
            ChatEventBody::ControlsChanged {
                controls: controls(),
            },
            json!({ "kind": "controlsChanged", "controls": controls_json() }),
        ),
        (
            ChatEventBody::QueueChanged {
                queue: vec![queued()],
            },
            json!({ "kind": "queueChanged", "queue": [queued_json()] }),
        ),
        (
            ChatEventBody::Cleared { next: chat() },
            json!({ "kind": "cleared", "next": chat_json() }),
        ),
        (
            ChatEventBody::Ended {
                reason: ChatEndReason::Failed,
            },
            json!({ "kind": "ended", "reason": "failed" }),
        ),
    ];
    for (body, json) in cases {
        pins(&event(body), event_json(json));
    }
}

#[test]
fn pins_each_need_state_and_reason() {
    for (need, json) in [
        (
            ChatNeed::Questions { count: 2 },
            json!({ "kind": "questions", "count": 2 }),
        ),
        (ChatNeed::PlanReview, json!({ "kind": "planReview" })),
        (
            ChatNeed::Terminal {
                reason: AttentionReason::Elicitation,
                is_expired: false,
                prompt: None,
            },
            json!({ "kind": "terminal", "reason": "elicitation" }),
        ),
        (
            ChatNeed::Terminal {
                reason: AttentionReason::Question,
                is_expired: true,
                prompt: None,
            },
            json!({ "kind": "terminal", "reason": "question", "isExpired": true }),
        ),
    ] {
        pins(&need, json);
    }
    for (state, text) in [
        (ConversationState::NeedsApproval, "needsApproval"),
        (ConversationState::NeedsAnswer, "needsAnswer"),
        (ConversationState::NeedsPlanReview, "needsPlanReview"),
        (ConversationState::Replying, "replying"),
        (ConversationState::Idle, "idle"),
        (ConversationState::Finished, "finished"),
        (ConversationState::Failed, "failed"),
    ] {
        pins(&state, json!(text));
    }
    for (reason, text) in [
        (AttentionReason::Question, "question"),
        (AttentionReason::Plan, "plan"),
        (AttentionReason::Permission, "permission"),
        (AttentionReason::Elicitation, "elicitation"),
        (AttentionReason::Dialog, "dialog"),
        (AttentionReason::Menu, "menu"),
    ] {
        pins(&reason, json!(text));
    }
    for (reason, text) in [
        (CannotSend::InTerminal, "inTerminal"),
        (CannotSend::QueueFull, "queueFull"),
        (CannotSend::InUse, "inUse"),
        (CannotSend::NotRunning, "notRunning"),
    ] {
        pins(&reason, json!(text));
    }
    for (reason, text) in [
        (CannotResume::NoRecord, "noRecord"),
        (CannotResume::FolderGone, "folderGone"),
        (CannotResume::EngineOff, "engineOff"),
        (CannotResume::EnginePaused, "enginePaused"),
        (CannotResume::Archived, "archived"),
        (CannotResume::Missing, "missing"),
    ] {
        pins(&reason, json!(text));
    }
    for (mode, text) in [
        (PermissionModeId::Default, "default"),
        (PermissionModeId::AcceptEdits, "acceptEdits"),
        (PermissionModeId::Plan, "plan"),
        (PermissionModeId::Auto, "auto"),
        (PermissionModeId::Bypass, "bypass"),
        (PermissionModeId::DontAsk, "dontAsk"),
    ] {
        pins(&mode, json!(text));
    }
    for (reason, text) in [
        (ChatEndReason::Exited, "exited"),
        (ChatEndReason::Failed, "failed"),
        (ChatEndReason::Unsupported, "unsupported"),
    ] {
        pins(&reason, json!(text));
    }
}

fn snapshot() -> ChatSnapshot {
    ChatSnapshot {
        chat: chat(),
        provider: Provider::Claude,
        epoch: "e-1".to_owned(),
        next: 13,
        title: "Fix auth".to_owned(),
        cwd: "/w".to_owned(),
        status: status(),
        controls: controls(),
        queue: vec![queued()],
        items: vec![assistant()],
        earlier: Some("c-1".to_owned()),
        kept: None,
    }
}

fn snapshot_json() -> Value {
    json!({
        "chat": chat_json(),
        "epoch": "e-1",
        "next": 13,
        "title": "Fix auth",
        "cwd": "/w",
        "status": status_json(),
        "controls": controls_json(),
        "queue": [queued_json()],
        "items": [assistant_json()],
        "earlier": "c-1",
    })
}

#[test]
fn a_snapshot_says_when_it_is_what_the_computer_kept() {
    for (is_cut, kept) in [
        (false, json!({ "until": AT })),
        (true, json!({ "until": AT, "isCut": true })),
    ] {
        let mut shown = snapshot();
        shown.kept = Some(KeptCopy {
            until: at(),
            is_cut,
        });
        let mut expected = snapshot_json();
        expected["kept"] = kept;
        pins(&shown, expected);
    }
}

/// A snapshot of Claude's says nothing of a provider, and one that says nothing is Claude's, as
/// before there was another.
#[test]
fn only_a_snapshot_that_is_not_claudes_names_its_provider() {
    assert_eq!(snapshot_json().get("provider"), None);
    pins(&snapshot(), snapshot_json());
    let mut codex = snapshot();
    codex.provider = Provider::Codex;
    let mut json = snapshot_json();
    json["provider"] = json!("codex");
    pins(&codex, json);
}

#[test]
fn pins_opening_following_and_closing() {
    pins(
        &OpenChat {
            chat: chat(),
            epoch: Some("e-1".to_owned()),
            after: Some(12),
        },
        json!({ "chat": chat_json(), "epoch": "e-1", "after": 12 }),
    );
    pins(
        &OpenChat {
            chat: chat(),
            epoch: None,
            after: None,
        },
        json!({ "chat": chat_json() }),
    );
    pins(
        &ChatOpened::Events {
            events: vec![event(ChatEventBody::Cleared { next: chat() })],
            next: 13,
            has_later: true,
        },
        json!({
            "kind": "events",
            "events": [event_json(json!({ "kind": "cleared", "next": chat_json() }))],
            "next": 13,
            "hasLater": true,
        }),
    );
    let mut opened = snapshot_json();
    opened["kind"] = json!("snapshot");
    pins(&ChatOpened::Snapshot(Box::new(snapshot())), opened);
    pins(&snapshot(), snapshot_json());
    pins(
        &ChatEventBatch {
            chat: chat(),
            epoch: "e-1".to_owned(),
            events: Vec::new(),
            next: 40,
        },
        json!({ "chat": chat_json(), "epoch": "e-1", "events": [], "next": 40 }),
    );
    pins(&CloseChat { chat: chat() }, json!({ "chat": chat_json() }));
}
