//! What the notices' tests stand on: a conversation, the limits of its account and a project of
//! 協作 as they are read.

use std::collections::HashMap;

use cm_chat_proto::{
    CardAsk, ChatControls, ChatRef, ChatStatus, ConversationState, PermissionModeId,
};
use cm_model::InstanceId;
use cm_proto::{
    CrewGoal, CrewInboxItem, CrewProject, CrewTask, CrewThread, CrewWorker, InstanceStatus,
    InstanceView,
};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::chat::Glance;
use crate::chat::current::WaitingCard;
use crate::chat::limit_over::LimitOver;
use crate::remote::accounts::{AlertEvent, QuotaAlert};

pub(super) const PROJECT: &str = "g1a2b3";
pub(super) const GOAL: &str = "o1a2b3";
pub(super) const TASK: &str = "t1a2b3";
const ACCOUNT: &str = "0192f0c1-2345-7abc-8def-0123456789ab";
const AT: &str = "2026-12-22T09:00:00Z";

pub(super) fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the daemon has it")
}

pub(super) fn at() -> Timestamp {
    AT.parse().unwrap()
}

pub(super) fn instance() -> InstanceId {
    InstanceId::from(ACCOUNT.parse::<uuid::Uuid>().unwrap())
}

/// The account as the list of all has it.
pub(super) fn view(name: &str, status: InstanceStatus) -> InstanceView {
    InstanceView {
        instance: read(json!({
            "id": instance(), "slot": 1, "name": name, "color": "blue", "avatar": "v1",
            "proxyId": null,
            "environment": {"timezone": "UTC", "locale": "en_US.UTF-8"},
            "resources": {"cpus": 4, "memoryMib": 4096, "diskGib": 32},
            "shareSessions": false, "sortOrder": 1, "createdAt": AT, "updatedAt": AT,
        })),
        status,
        proxy_hidden: false,
        managed: false,
    }
}

pub(super) fn chat(session: &str) -> ChatRef {
    ChatRef {
        instance: cm_chat_proto::InstanceId::from(instance().as_uuid()),
        session: session.to_owned(),
    }
}

/// The live conversation `session` with nothing in it that waits.
pub(super) fn glance(session: &str, state: ConversationState) -> Glance {
    Glance {
        chat: chat(session),
        status: ChatStatus {
            state,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        },
        controls: ChatControls {
            mode: Some(PermissionModeId::Default),
            ..ChatControls::default()
        },
        cards: Vec::new(),
        answered: HashMap::new(),
        last_lines: None,
        failure: None,
    }
}

pub(super) fn waits(card: &str, ask: Value) -> WaitingCard {
    WaitingCard {
        card: card.to_owned(),
        ask: read::<CardAsk>(ask),
        words: Vec::new(),
        since: at(),
    }
}

/// Claude asks which of `labels`.
pub(super) fn asks(card: &str, text: &str, labels: &[&str]) -> WaitingCard {
    let options: Vec<Value> = labels.iter().map(|label| json!({"label": label})).collect();
    waits(
        card,
        json!({"kind": "question", "questions": [{"text": text, "options": options}]}),
    )
}

pub(super) fn wants(card: &str, tool: &str, detail: &str) -> WaitingCard {
    waits(
        card,
        json!({
            "kind": "permission", "tool": tool, "subject": "one line", "detail": detail,
        }),
    )
}

/// The account's own `window` is used up, or back.
pub(super) fn alert(window: &str, event: AlertEvent) -> QuotaAlert {
    QuotaAlert {
        account: instance(),
        name: "Work".to_owned(),
        kind: window.to_owned(),
        event,
    }
}

/// The second sign-in's five hours are back, for which `session` kept two messages.
pub(super) fn limit_ended(session: &str) -> LimitOver {
    LimitOver {
        entry: read(json!({
            "chat": chat(session), "title": session, "project": "/work", "updatedAt": AT,
            "state": "failed",
        })),
        window: "five_hour".to_owned(),
        waiting: 2,
    }
}

/// A project with a 駕駛員 and a member, both the same account's.
pub(super) fn project() -> CrewProject {
    let card = |id: &str, name: &str, is_lead: bool| {
        json!({
            "id": id, "name": name, "avatar": {"kind": "icon", "icon": "code", "color": "blue"},
            "worker": {"account": ACCOUNT}, "workerName": "Work", "isLead": is_lead, "seats": 2,
        })
    };
    read(json!({
        "id": PROJECT, "name": "Editor", "fromAccount": ACCOUNT,
        "folders": ["/work/app"],
        "members": [card("m1a2b3", "Frontend", false), card("m9a8b7", "Pilot", true)],
        "capacities": [], "askBeforeLanding": true, "createdAt": AT, "updatedAt": AT,
    }))
}

/// A goal whose 駕駛員 rests, with `change` over it.
pub(super) fn goal(change: Value) -> CrewGoal {
    let base = json!({
        "id": GOAL, "project": PROJECT, "title": "Ship 1.0", "folder": "/work/app",
        "state": "idle", "session": "lead-session",
        "chat": {"instance": ACCOUNT, "session": "lead-session"},
        "lead": {"worker": {"account": ACCOUNT}, "name": "Work"},
        "counts": {"needsYou": 0, "working": 0, "waiting": 0, "forLead": 0, "closed": 3},
        "createdAt": AT, "updatedAt": AT,
    });
    read(merged(base, change))
}

pub(super) fn counts(needs_you: u32, working: u32, closed: u32) -> Value {
    json!({
        "needsYou": needs_you, "working": working, "waiting": 0, "forLead": 0, "closed": closed,
    })
}

/// A task of [`goal`]'s that a member works on, with `change` over it.
pub(super) fn task(change: Value) -> CrewTask {
    let base = json!({
        "id": TASK, "goal": GOAL, "project": PROJECT, "title": "Login page",
        "member": "m1a2b3", "memberName": "Frontend", "worker": {"account": ACCOUNT},
        "workerName": "Work", "state": "working", "next": "member",
        "dependsOn": [], "uses": [], "workspace": "own", "session": "task-session",
        "input": {"isLive": true, "canContinue": true}, "createdAt": AT, "since": AT,
    });
    read(merged(base, change))
}

/// The members' account as a worker of 協作, in `state`.
pub(super) fn worker(state: &str, problem: Option<&str>) -> CrewWorker {
    let mut all = json!({
        "worker": {"account": ACCOUNT}, "name": "Work", "kind": "account", "state": state,
        "running": [], "isLive": true,
    });
    if let Some(problem) = problem {
        all["problem"] = json!(problem);
    }
    read(all)
}

/// What of the project waits for the person.
pub(super) fn item(kind: &str, key: &str, change: Value) -> CrewInboxItem {
    let base = json!({"key": key, "kind": kind, "goal": GOAL, "at": AT});
    read(merged(base, change))
}

/// The task's question `q1`.
pub(super) fn asked(text: &str, options: &[&str]) -> CrewInboxItem {
    item(
        "question",
        &format!("question:{TASK}:q1"),
        json!({"task": TASK, "id": "q1", "text": text, "options": options}),
    )
}

/// A thread the task opened with a question.
pub(super) fn thread(posts: &[Value]) -> CrewThread {
    read(json!({
        "id": "h1", "project": PROJECT, "goal": GOAL, "kind": "question", "state": "with_lead",
        "isForYou": true, "posts": posts, "at": AT, "updatedAt": AT,
    }))
}

pub(super) fn post(id: &str, kind: &str, by: &Value, text: &str) -> Value {
    json!({"id": id, "thread": "h1", "kind": kind, "by": by, "text": text, "at": AT})
}

fn merged(mut base: Value, change: Value) -> Value {
    if let (Value::Object(base), Value::Object(change)) = (&mut base, change) {
        base.extend(change);
    }
    base
}
