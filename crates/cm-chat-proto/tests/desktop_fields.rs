//! What was added so that the desktop loses nothing it showed before: each field pinned to its
//! JSON, left out when it says nothing, read as nothing from what an older daemon sends, and the
//! one a phone is not given taken out of everything it is sent.

mod common;

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopCardInput, DesktopModes, DesktopOutcome, DesktopOutcomeAction,
    DesktopOutcomeResult, DesktopSlashCommand, DesktopTask, DesktopTaskStep, DesktopUsageLimit,
    DesktopWorktreeBase,
};
use cm_chat_proto::{
    Capability, CardAnswer, CardState, ChatCommand, ChatCommandResult, ChatControls, ChatEvent,
    ChatEventBatch, ChatEventBody, ChatItem, ChatItemsPage, ChatOpened, ChatSnapshot, ChatStatus,
    ConversationState, ItemBody, ModelChoice, ModelTier, RequestError, STANDARD_TIER, ToolCall,
    ToolCategory, ToolState, TurnEndReason, Usd, ViewerKind, ViewerRequest, WorktreeChange,
    parse_request, sees_desktop_fields,
};
use common::{AT, at, chat, chat_json, pins};
use serde_json::{Value, json};

fn item(body: ItemBody) -> ChatItem {
    ChatItem {
        id: "item-1".to_owned(),
        order: 7,
        at: at(),
        fallback: None,
        body,
    }
}

fn item_json(body: Value) -> Value {
    json!({ "id": "item-1", "order": 7, "at": AT, "body": body })
}

fn message(reference: Option<&str>) -> ItemBody {
    ItemBody::User {
        text: "fix it".to_owned(),
        text_total: None,
        images: Vec::new(),
        from_queue: false,
        is_automatic: false,
        is_report: false,
        reference: reference.map(str::to_owned),
    }
}

const REF: &str = "00000000-0000-4000-8000-000000000042";

#[test]
fn pins_the_new_fields_of_items() {
    pins(
        &item(message(Some(REF))),
        item_json(
            json!({ "kind": "user", "text": "fix it", "images": [], "fromQueue": false, "ref": REF }),
        ),
    );
    pins(
        &item(ItemBody::Thinking {
            text: "hmm".to_owned(),
            text_total: None,
            is_streaming: false,
            ended_at: Some(at()),
        }),
        item_json(
            json!({ "kind": "thinking", "text": "hmm", "isStreaming": false, "endedAt": AT }),
        ),
    );
    pins(
        &item(ItemBody::TurnEnd {
            reason: TurnEndReason::Done,
            files: Vec::new(),
            duration_ms: None,
            tokens: None,
            cost_usd: Some(Usd(0.0421)),
        }),
        item_json(json!({ "kind": "turnEnd", "reason": "done", "files": [], "costUsd": 0.0421 })),
    );
    pins(
        &item(ItemBody::Worktree {
            change: WorktreeChange::Created,
            name: "fix-login".to_owned(),
            branch: Some("worktree-fix-login".to_owned()),
            base: Some(DesktopWorktreeBase::Fresh),
            default_branch: Some("main".to_owned()),
        }),
        item_json(json!({
            "kind": "worktree", "change": "created", "name": "fix-login", "branch": "worktree-fix-login",
            "base": "fresh", "defaultBranch": "main",
        })),
    );
    let call = ToolCall {
        call: "toolu_1".to_owned(),
        name: "Read".to_owned(),
        category: ToolCategory::Read,
        group: "toolu_1".to_owned(),
        target: None,
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: None,
        output: None,
        output_total: None,
        detail: None,
        ended_at: Some(at()),
        crew: None,
    };
    pins(
        &item(ItemBody::Tool(Box::new(call))),
        item_json(json!({
            "kind": "tool", "call": "toolu_1", "name": "Read", "category": "read", "group": "toolu_1",
            "state": "done", "isBlocked": false, "endedAt": AT,
        })),
    );
}

#[test]
fn reads_items_from_a_daemon_that_knows_none_of_them() {
    let read = |body: Value| -> ItemBody {
        serde_json::from_value::<ChatItem>(item_json(body))
            .expect("an item")
            .body
    };
    assert_eq!(
        read(json!({ "kind": "user", "text": "fix it" })),
        message(None)
    );
    assert!(matches!(
        read(json!({ "kind": "turnEnd", "reason": "done" })),
        ItemBody::TurnEnd { cost_usd: None, .. }
    ));
    assert!(matches!(
        read(json!({ "kind": "worktree", "change": "created", "name": "x", "base": "somewhere" })),
        ItemBody::Worktree {
            base: Some(DesktopWorktreeBase::Unknown),
            ..
        }
    ));
}

#[test]
fn compares_amounts_by_their_number() {
    assert_eq!(Usd(0.5), Usd(0.5));
    assert_ne!(Usd(0.5), Usd(0.25));
    let read: Usd = serde_json::from_value(json!(1.25)).expect("a number");
    assert_eq!(read, Usd(1.25));
}

#[test]
fn pins_an_answer_known_only_by_its_words_and_a_skipped_question() {
    pins(
        &CardState::Answered {
            answer: CardAnswer::Question {
                answers: Vec::new(),
                is_skipped: false,
            },
            by: ViewerKind::Unknown,
            at: at(),
            viewer: None,
            label: Some("Postgres".to_owned()),
        },
        json!({ "state": "answered", "answer": { "kind": "question", "answers": [] }, "by": "unknown", "at": AT, "label": "Postgres" }),
    );
    pins(
        &CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        },
        json!({ "kind": "question", "answers": [], "isSkipped": true }),
    );
}

fn answer_command(answer: Value) -> Value {
    json!({ "chat": chat_json(), "key": "k-1", "action": { "kind": "answer", "card": "q", "answer": answer } })
}

#[test]
fn takes_a_skipped_question_only_whole_and_only_from_a_viewer_given_it() {
    let skip = answer_command(json!({ "kind": "question", "answers": [], "isSkipped": true }));
    let command: ChatCommand = parse_request(&skip.to_string()).expect("a skip");
    assert!(
        command
            .check_rights(&[Capability::V1, Capability::DESKTOP].concat())
            .is_ok()
    );
    assert!(matches!(
        command.check_rights(Capability::V1),
        Err(RequestError::Unsupported("skipQuestions"))
    ));
    for refused in [
        answer_command(
            json!({ "kind": "question", "answers": [{ "labels": ["A"] }], "isSkipped": true }),
        ),
        answer_command(json!({ "kind": "question", "answers": [], "isSkipped": false })),
        answer_command(json!({ "kind": "question", "answers": [], "skipped": true })),
    ] {
        assert!(
            parse_request::<ChatCommand>(&refused.to_string()).is_err(),
            "{refused}"
        );
    }
    let answered = answer_command(json!({ "kind": "question", "answers": [{ "labels": ["A"] }] }));
    let command: ChatCommand = parse_request(&answered.to_string()).expect("an answer");
    assert!(command.check_rights(Capability::V1).is_ok());
    assert!(command.validate().is_ok());
}

#[test]
fn pins_the_new_fields_of_the_status_and_the_controls() {
    let status = ChatStatus {
        state: ConversationState::Idle,
        need: None,
        is_live: true,
        turn_started_at: None,
        turn_tokens: 0,
        cannot_send: None,
        cannot_resume: None,
        is_unseen: true,
        engine_block: None,
        cannot_start: None,
        codex_block: None,
    };
    pins(
        &status,
        json!({ "state": "idle", "isLive": true, "turnTokens": 0, "isUnseen": true }),
    );
    let seen: ChatStatus =
        serde_json::from_value(json!({ "state": "idle", "isLive": true })).expect("a status");
    assert!(!seen.is_unseen);
    let controls = ChatControls {
        model: Some("claude-opus-5-5".to_owned()),
        models: vec![ModelChoice {
            id: "opus".to_owned(),
            label: "Opus 5.5".to_owned(),
            description: Some("Most capable".to_owned()),
            ..ModelChoice::default()
        }],
        picked_model: Some("opus[1m]".to_owned()),
        model_options: vec!["opus".to_owned(), "sonnet".to_owned()],
        ..ChatControls::default()
    };
    pins(
        &controls,
        json!({
            "modes": [], "model": "claude-opus-5-5", "efforts": [],
            "models": [{ "id": "opus", "label": "Opus 5.5", "description": "Most capable" }],
            "pickedModel": "opus[1m]", "modelOptions": ["opus", "sonnet"],
        }),
    );
    pins(
        &ChatControls::default(),
        json!({ "modes": [], "models": [], "efforts": [] }),
    );
}

fn desktop() -> ChatDesktop {
    serde_json::from_value(json!({
        "chat": chat_json(),
        "org": { "usesPluginDir": true },
        "modes": {},
        "ultracode": {},
    }))
    .expect("a desktop state from an older daemon")
}

#[test]
fn reads_the_desktops_state_from_a_daemon_that_knows_none_of_it() {
    let desktop = desktop();
    assert_eq!(
        (
            desktop.cli,
            desktop.outcomes.len(),
            desktop.cards.len(),
            desktop.is_clearing
        ),
        (None, 0, 0, false)
    );
    assert_eq!(desktop.chat, chat());
}

#[test]
fn pins_the_new_fields_of_the_desktops_state() {
    let mut state = desktop();
    state.cli = Some("2.1.330".to_owned());
    state.outcomes = vec![
        DesktopOutcome {
            key: "f1".to_owned(),
            action: DesktopOutcomeAction::SetFast,
            result: DesktopOutcomeResult::Failed,
            reason: Some("Fast mode requires usage credits.".to_owned()),
        },
        DesktopOutcome {
            key: "x1".to_owned(),
            action: DesktopOutcomeAction::StopTask,
            result: DesktopOutcomeResult::Unconfirmed,
            reason: None,
        },
    ];
    state.cards = vec![DesktopCardInput {
        card: "request-4".to_owned(),
        input: Some(json!({ "file_path": "/w/a.rs", "old_string": "a", "new_string": "b" })),
        can_remember: true,
    }];
    state.is_clearing = true;
    state.lacks_tools = true;
    state.usage_limit = Some(DesktopUsageLimit {
        window: Some("five_hour".to_owned()),
        resets_at: Some(at()),
    });
    let wire = serde_json::to_value(&state).expect("serializes");
    assert_eq!(wire["cli"], "2.1.330");
    assert_eq!(
        wire["outcomes"],
        json!([
            { "key": "f1", "action": "setFast", "result": "failed", "reason": "Fast mode requires usage credits." },
            { "key": "x1", "action": "stopTask", "result": "unconfirmed" },
        ])
    );
    assert_eq!(
        wire["cards"],
        json!([{ "card": "request-4", "input": { "file_path": "/w/a.rs", "old_string": "a", "new_string": "b" }, "canRemember": true }])
    );
    assert_eq!(wire["isClearing"], true);
    assert_eq!(wire["lacksTools"], true);
    assert_eq!(
        wire["usageLimit"],
        json!({ "window": "five_hour", "resetsAt": AT })
    );
    assert_eq!(
        serde_json::from_value::<ChatDesktop>(wire).expect("reads back"),
        state
    );
    let quiet = serde_json::to_value(desktop()).expect("serializes");
    for field in [
        "cli",
        "outcomes",
        "cards",
        "isClearing",
        "lacksTools",
        "usageLimit",
    ] {
        assert!(quiet.get(field).is_none(), "{field}: {quiet}");
    }
    let outcome: DesktopOutcome =
        serde_json::from_value(json!({ "key": "k", "action": "setLights", "result": "dimmed" }))
            .expect("an outcome");
    assert_eq!(
        (outcome.action, outcome.result),
        (DesktopOutcomeAction::Unknown, DesktopOutcomeResult::Unknown)
    );
}

#[test]
fn pins_a_stop_on_its_way_and_when_a_subagents_call_ended() {
    let task: DesktopTask = serde_json::from_value(json!({
        "id": "b", "kind": "shell", "title": "build", "state": "running", "isStopping": true,
        "steps": [{ "id": "s", "tool": "Bash", "state": "done", "startedAt": AT, "endedAt": AT }],
    }))
    .expect("a task");
    assert!(task.is_stopping);
    assert_eq!(task.steps[0].ended_at, Some(at()));
    let wire = serde_json::to_value(&task).expect("serializes");
    assert_eq!(
        (&wire["isStopping"], &wire["steps"][0]["endedAt"]),
        (&json!(true), &json!(AT))
    );
    let step: DesktopTaskStep = serde_json::from_value(
        json!({ "id": "s", "tool": "Bash", "state": "running", "startedAt": AT }),
    )
    .expect("a step");
    assert_eq!(step.ended_at, None);
    let mut idle = task.clone();
    idle.is_stopping = false;
    assert!(
        serde_json::to_value(&idle)
            .expect("serializes")
            .get("isStopping")
            .is_none()
    );
}

fn fast() -> ModelTier {
    ModelTier {
        id: "priority".to_owned(),
        label: "Fast".to_owned(),
        description: Some("1.5x speed, increased usage".to_owned()),
    }
}

#[test]
fn pins_the_speeds_of_a_model_and_the_effort_it_goes_at() {
    let tier =
        json!({ "id": "priority", "label": "Fast", "description": "1.5x speed, increased usage" });
    let plain = json!({ "id": "o", "label": "O" });
    pins(
        &ModelChoice {
            id: "o".to_owned(),
            label: "O".to_owned(),
            default_effort: Some("medium".to_owned()),
            tiers: vec![fast()],
            ..ModelChoice::default()
        },
        json!({ "id": "o", "label": "O", "defaultEffort": "medium", "tiers": [tier] }),
    );
    let older: ModelChoice = serde_json::from_value(plain.clone()).expect("an older daemon's");
    assert_eq!((&older.default_effort, older.tiers.len()), (&None, 0));
    pins(&older, plain);

    let modes = DesktopModes {
        tiers: vec![fast()],
        tier: Some("priority".to_owned()),
        is_switching_tier: true,
        ..DesktopModes::default()
    };
    let wire = serde_json::to_value(&modes).expect("serializes");
    assert_eq!(wire["tiers"], json!([tier]));
    assert_eq!(
        (&wire["tier"], &wire["isSwitchingTier"]),
        (&json!("priority"), &json!(true))
    );
    let quiet = serde_json::to_value(DesktopModes::default()).expect("serializes");
    for field in ["tiers", "tier", "isSwitchingTier"] {
        assert!(quiet.get(field).is_none(), "{field}: {quiet}");
    }
    assert_eq!(STANDARD_TIER, "default");
    pins(&DesktopOutcomeAction::SetTier, json!("setTier"));
}

#[test]
fn pins_what_is_a_skill_and_what_was_turned_down() {
    pins(
        &DesktopSlashCommand {
            name: "deck".to_owned(),
            description: "Makes slides".to_owned(),
            is_skill: true,
        },
        json!({ "name": "deck", "description": "Makes slides", "isSkill": true }),
    );
    let step: DesktopTaskStep = serde_json::from_value(json!({
        "id": "s", "tool": "Bash", "state": "stopped", "startedAt": AT, "isRefused": true,
    }))
    .expect("a step");
    assert!(step.is_refused);
    let body: ItemBody = serde_json::from_value(json!({
        "kind": "tool", "call": "c", "name": "Bash", "category": "command", "group": "c",
        "state": "stopped", "isBlocked": false, "isRefused": true,
    }))
    .expect("a call");
    let ItemBody::Tool(call) = &body else {
        panic!("not a call: {body:?}");
    };
    assert!(call.is_refused);
    assert_eq!(
        serde_json::to_value(&body).expect("serializes")["isRefused"],
        true
    );
}

#[test]
fn takes_a_messages_ref_out_of_everything_sent_to_a_viewer_without_terminal() {
    let desktop = [Capability::V1, Capability::DESKTOP].concat();
    assert!(sees_desktop_fields(&desktop));
    assert!(!sees_desktop_fields(Capability::V1));
    let has_ref = |item: &ChatItem| {
        matches!(
            &item.body,
            ItemBody::User {
                reference: Some(_),
                ..
            }
        )
    };
    let named = item(message(Some(REF)));
    let event = ChatEvent {
        seq: 3,
        at: at(),
        body: ChatEventBody::ItemChanged {
            item: named.clone(),
        },
    };
    let snapshot: ChatSnapshot = serde_json::from_value(json!({
        "chat": chat_json(), "epoch": "e", "next": 4, "title": "", "cwd": "/w",
        "status": { "state": "idle" }, "items": [serde_json::to_value(&named).expect("an item")],
    }))
    .expect("a snapshot");
    let mut batch = ChatEventBatch {
        chat: chat(),
        epoch: "e".to_owned(),
        events: vec![event.clone()],
        next: 4,
    };
    let mut opened = ChatOpened::Events {
        events: vec![event.clone()],
        next: 4,
        has_later: false,
    };
    let mut reopened = ChatOpened::Snapshot(Box::new(snapshot.clone()));
    let mut page = ChatItemsPage {
        items: vec![named.clone()],
        earlier: None,
        kept: None,
    };
    let mut late = ChatCommandResult::AlreadyAnswered {
        item: named.clone(),
    };
    let mut kept = batch.clone();
    kept.redact_for(&desktop);
    assert_eq!(kept, batch);
    batch.redact_for(Capability::V1);
    opened.redact_for(Capability::V1);
    reopened.redact_for(Capability::V1);
    page.redact_for(Capability::V1);
    late.redact_for(Capability::V1);
    let ChatEventBody::ItemChanged { item: from_batch } = &batch.events[0].body else {
        panic!("a change");
    };
    let ChatOpened::Events { events, .. } = &opened else {
        panic!("events");
    };
    let ChatEventBody::ItemChanged { item: from_events } = &events[0].body else {
        panic!("a change");
    };
    let ChatOpened::Snapshot(snapshot) = &reopened else {
        panic!("a snapshot");
    };
    let ChatCommandResult::AlreadyAnswered { item: from_result } = &late else {
        panic!("a card");
    };
    for item in [
        from_batch,
        from_events,
        &snapshot.items[0],
        &page.items[0],
        from_result,
    ] {
        assert!(!has_ref(item), "{item:?}");
    }
    // Nothing else of the message changes.
    let mut plain = named.clone();
    plain.redact_for(Capability::V1);
    assert_eq!(plain, item(message(None)));
}
