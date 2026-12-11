//! The board (`crew4`), reduced to the fake computer's one goal: a sound request of each of its
//! methods, as a session given all reads it, and what the computer answers each with, all of it
//! said.

use cm_remote::api::{ApiRequest, Method};
use serde_json::{Value, json};

use super::AT;
use super::chat::granted;
use super::crew::{GOAL, PROJECT, TASK};

pub const THREAD: &str = "h0123456789ab";

pub fn post_json() -> Value {
    json!({
        "id": "p0123456789ab", "thread": THREAD, "kind": "question",
        "by": { "kind": "task", "task": TASK, "title": "登入頁", "member": "m1a2b3", "name": "前端" },
        "to": [{ "who": { "kind": "task", "task": "ta7k2", "name": "後端" }, "stage": "read" }],
        "paths": ["src/auth/login.rs"],
        "text": { "text": "token 放哪？", "total": 4096 },
        "isFromText": true,
        "at": AT,
    })
}

pub fn decision_json() -> Value {
    json!({
        "id": "p0123456789ac", "thread": THREAD, "kind": "decision",
        "by": { "kind": "you" }, "isToAll": true,
        "text": { "text": "用 JWT" }, "at": AT,
    })
}

pub fn system_json() -> Value {
    json!({
        "id": "p0123456789ad", "thread": THREAD, "kind": "system", "by": { "kind": "system" },
        "text": { "text": "合併了" },
        "fact": { "kind": "merged", "task": "ta7k2", "title": "後端 API" }, "at": AT,
    })
}

pub fn thread_json() -> Value {
    json!({
        "id": THREAD, "project": PROJECT, "goal": GOAL, "kind": "question",
        "state": "with_lead", "passedUp": "unanswered", "isForYou": true, "canWake": "ta7k2",
        "posts": [post_json(), system_json()], "more": 3, "at": AT, "updatedAt": AT,
    })
}

pub fn budget_json() -> Value {
    json!({ "turns": 7, "limit": 20, "mode": "on", "brakedUntil": AT })
}

pub fn verification_json() -> Value {
    json!({
        "state": "sent_back", "member": "m1a2b4", "memberName": "審查", "chosen": "default",
        "review": "t9r3vw", "round": 2, "roundLimit": 3, "isSameFamily": true,
    })
}

/// A sound body of every method of the board, by name.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::CrewBoard => json!({
            "goal": GOAL, "filter": { "kind": "question", "member": "m1a2b3" },
            "after": "1765400000000:h0123456789aa",
        }),
        Method::CrewThread | Method::WakeCrewThread => json!({ "thread": THREAD }),
        Method::PostCrewBoard => json!({
            "key": "k-post-1", "goal": GOAL, "thread": THREAD, "kind": "answer", "to": [TASK],
            "paths": ["src/auth"], "text": "放在 cookie",
        }),
        Method::SettleCrewThread => json!({ "thread": THREAD, "to": "decided", "text": "用 JWT" }),
        _ => return None,
    })
}

/// What the computer answers each of those with, all of it said.
pub fn answer_json(method: &str) -> Option<Value> {
    Some(match method {
        "crew.board" => json!({
            "project": PROJECT, "goal": GOAL, "threads": [thread_json()],
            "decisions": [decision_json()], "budget": budget_json(),
            "next": "1765400000000:h0123456789ab",
        }),
        "crew.thread" | "crew.boardPost" | "crew.boardSettle" | "crew.boardWake" => thread_json(),
        _ => return None,
    })
}

pub fn sound_requests() -> Vec<ApiRequest> {
    Method::ALL
        .iter()
        .filter_map(|method| Some((*method, body(*method)?)))
        .map(|(method, body)| {
            ApiRequest::decode_granted(method, body.to_string().as_bytes(), &granted())
                .unwrap_or_else(|error| panic!("{method:?}: {error:?}"))
        })
        .collect()
}
