//! How a conversation begins: what the engine is made of, and the server's answers to its opening.

use cm_chat::codex::{CodexConfig, CodexStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ChatRef, PermissionModeId};
use serde_json::{Map, Value, json};

use super::sample::Line;

/// The daemon's name for a conversation the server has not named yet.
const STAND_IN: &str = "33333333-2222-4333-8444-555555555555";

pub fn chat_ref(session: &str) -> ChatRef {
    ChatRef {
        instance: "11111111-2222-4333-8444-555555555555"
            .parse()
            .expect("an instance id"),
        session: session.to_owned(),
    }
}

pub fn config(start: CodexStart) -> CodexConfig {
    let session = match &start {
        CodexStart::Resume { thread } | CodexStart::Unheard { thread } => thread.as_str(),
        CodexStart::New | CodexStart::Fork { .. } => STAND_IN,
    };
    CodexConfig {
        chat: chat_ref(session),
        epoch: "epoch1".to_owned(),
        cwd: "/home/lab/work".to_owned(),
        title: String::new(),
        start,
        mode: Some(PermissionModeId::Default),
        model: None,
        effort: None,
        tier: None,
        request_prefix: "t".to_owned(),
        person: PersonMessages::AfterTurn,
        models: Vec::new(),
        settings: Map::new(),
        instructions: None,
    }
}

/// The conversation that `opening`, a client's request, opened. `next_turn` finds the turn after
/// the one it names: a client may name the last turn to keep, the engine names the first to drop.
pub fn config_of(opening: &Line, next_turn: impl Fn(&str) -> Option<String>) -> CodexConfig {
    let params = opening.params();
    let named = |name: &str| params[name].as_str().map(str::to_owned);
    let thread = named("threadId").unwrap_or_default();
    let start = match opening.method() {
        Some("thread/resume") => CodexStart::Resume { thread },
        Some("thread/fork") => CodexStart::Fork {
            thread,
            before_turn: named("beforeTurnId")
                .or_else(|| next_turn(params["lastTurnId"].as_str()?)),
        },
        _ => CodexStart::New,
    };
    let mode = match (
        params["approvalPolicy"].as_str(),
        params["sandbox"].as_str(),
    ) {
        (Some("never"), Some("danger-full-access")) => Some(PermissionModeId::Bypass),
        (_, Some("workspace-write")) => Some(PermissionModeId::AcceptEdits),
        (None, None) => None,
        _ => Some(PermissionModeId::Default),
    };
    let mut config = config(start);
    config.mode = mode;
    config.model = named("model");
    config.cwd = named("cwd").unwrap_or(config.cwd);
    config
}

pub fn page(turns: &[Value]) -> Value {
    let newest_first: Vec<&Value> = turns.iter().rev().collect();
    json!({ "data": newest_first, "nextCursor": null })
}

/// The answer that opens `thread`, with `turns` of its history, the oldest first.
pub fn opened(thread: &str, turns: Option<&[Value]>) -> Value {
    let mut answer = json!({
        "thread": {
            "id": thread,
            "forkedFromId": null,
            "parentThreadId": null,
            "preview": "",
            "name": null,
            "model": "gpt-5.5",
            "cwd": "/home/lab/work",
            "status": { "type": "idle" },
            "turns": [],
        },
        "model": "gpt-5.5",
        "cwd": "/home/lab/work",
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandbox": { "type": "readOnly", "networkAccess": false },
        "reasoningEffort": null,
    });
    if let Some(turns) = turns {
        answer["initialTurnsPage"] = page(turns);
    }
    answer
}
