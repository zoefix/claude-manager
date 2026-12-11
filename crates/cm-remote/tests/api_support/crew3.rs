//! What the computer's third phone version added to 協作 (`crew3`), reduced to the fake
//! computer's one project: each value with all of it said, beside what a phone with `crew2`
//! alone reads of it; and a sound request of each new method, as a session given all reads it.

use cm_remote::api::{ApiRequest, Method};
use serde_json::{Value, json};

use super::AT;
use super::chat::granted;
use super::crew::{
    GOAL, PROJECT, ask_json, goal2_json, inbox_item_json, job_json, merged, project2_json,
    task2_json, watch_json, worker2_json,
};

const LATER: &str = "2026-11-21T09:30:00Z";

/// Two paths of one condition, and what a phone with `crew2` reads of them.
pub const FILES: [&str; 2] = ["out/ready", "logs/build.log"];
pub const FILES_AS_ONE: &str = "out/ready, logs/build.log";

pub fn passed_on_json() -> Value {
    json!({ "advice": { "approve": true, "note": "只刪建置目錄" }, "at": LATER })
}

/// A task as a phone with `crew3` is sent it; `task2_json` is what one with `crew2` gets.
pub fn task3_json() -> Value {
    merged(
        task2_json(),
        json!({
            "result": "unmerged",
            "wait": { "condition": { "kind": "files", "paths": FILES } },
            "question": { "summary": "清掉舊的建置再重建", "passedOn": passed_on_json() },
            "closed": { "landedAt": LATER },
        }),
    )
}

/// `task2_json` with its condition the one `task3_json`'s becomes.
pub fn task2_of_files_json() -> Value {
    merged(
        task2_json(),
        json!({ "wait": { "condition": { "kind": "file", "path": FILES_AS_ONE } } }),
    )
}

pub fn ask3_json() -> Value {
    merged(
        ask_json(),
        json!({
            "urgency": "high", "due": LATER, "reminded": { "stage": "soon", "at": AT },
        }),
    )
}

/// A goal as a phone with `crew3` is sent it; with `crew2` alone, `goal2_of_new_json`.
pub fn goal3_json() -> Value {
    let mut goal = goal2_json();
    goal["delay"]["actualCause"] = json!("nearly_full");
    goal["asks"][0] = ask3_json();
    goal["asks"][1]["kind"] = json!("new_goal");
    goal["counts"]["landed"] = json!(6);
    goal["counts"]["unlanded"] = json!(2);
    goal["counts"]["unmerged"] = json!(1);
    goal
}

pub fn goal2_of_new_json() -> Value {
    let mut goal = goal2_json();
    goal["delay"]["actualCause"] = json!("unknown");
    goal["asks"][1]["kind"] = json!("unknown");
    goal
}

pub fn project3_json() -> Value {
    merged(
        project2_json(),
        json!({
            "workflow": { "dashboard": { "text": "scripts/numbers.sh" } },
            "leadsOpenGoals": false, "maxOpenGoals": 20, "maxWatches": 64,
            "readFolders": [{ "id": "f9", "name": "docs", "location": "~/Shared" }],
        }),
    )
}

pub fn worker3_json() -> Value {
    let mut worker = merged(
        worker2_json(),
        json!({ "familyRests": [{ "family": "Claude/GPT", "until": LATER }] }),
    );
    worker["windows"][0]["runsOutAt"] = json!(LATER);
    worker
}

pub fn inbox_item3_json() -> Value {
    merged(
        inbox_item_json(),
        json!({ "summary": "清掉舊的建置再重建", "passedOn": passed_on_json() }),
    )
}

pub fn new_goal_item3_json() -> Value {
    json!({
        "key": "ask-o2b3c4-a_9", "kind": "new_goal", "goal": "o2b3c4", "title": "註冊頁",
        "text": { "text": "登入頁" }, "id": "a_9", "at": AT, "urgency": "low",
    })
}

pub fn new_goal_item2_json() -> Value {
    json!({
        "key": "ask-o2b3c4-a_9", "kind": "unknown", "goal": "o2b3c4", "title": "註冊頁",
        "text": { "text": "登入頁" }, "id": "a_9", "at": AT,
    })
}

pub fn watch3_json() -> Value {
    merged(
        watch_json(),
        json!({ "condition": { "kind": "files", "paths": FILES } }),
    )
}

pub fn watch2_of_files_json() -> Value {
    merged(
        watch_json(),
        json!({ "condition": { "kind": "file", "path": FILES_AS_ONE } }),
    )
}

pub fn job3_json() -> Value {
    merged(job_json(), json!({ "pid": 4242 }))
}

pub fn disk_json() -> Value {
    json!({
        "name": "Macintosh HD", "freeBytes": 20_000_000_000_u64,
        "totalBytes": 500_000_000_000_u64, "hasProject": true, "isLow": true,
    })
}

/// A sound body of every method of 協作 the third version added, by name.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::CrewHandover | Method::CrewFlow => json!({ "goal": GOAL }),
        Method::CrewDashboard => json!({ "project": PROJECT }),
        Method::CrewDecisions => json!({ "project": PROJECT, "goal": GOAL, "text": "登入" }),
        _ => return None,
    })
}

/// What the computer answers each of those with, all of it said.
pub fn answer_json(method: &str) -> Option<Value> {
    Some(match method {
        "crew.handover" => json!({
            "goal": GOAL, "at": AT, "tasks": [task3_json()],
            "more": { "needsYou": 0, "working": 3, "waiting": 1, "forLead": 0, "closed": 0 },
            "watches": [watch3_json()], "jobs": [job3_json()], "asks": [ask3_json()],
            "answered": [{ "id": "a_0", "kind": "question", "text": "先做哪個？", "answer": "登入", "at": AT }],
            "merged": [{ "task": "ta7k2", "title": "表單", "memberName": "前端", "at": AT }],
            "notes": [{ "text": "下一步：補測試", "by": "Work", "at": AT, "cause": "nearly_full" }],
            "planned": {
                "cause": "nearly_full", "since": AT, "isAsked": true, "until": LATER, "to": "Home",
            },
        }),
        "crew.flow" => json!({
            "goal": GOAL, "landedToday": 3, "landedYesterday": 7, "queue": 2, "queueSince": AT,
            "branch": { "state": "red", "at": AT },
            "stages": [{ "step": "queue", "count": 2, "oldest": AT }],
        }),
        "crew.dashboard" => json!({
            "project": PROJECT, "hasCommand": true,
            "metrics": [{
                "key": "coverage", "label": "覆蓋率", "value": 81.5, "unit": "%", "better": "up",
                "days": [{ "day": "2026-11-20", "value": 80 }, { "day": "2026-11-21", "value": 81.5 }],
            }],
            "status": "green", "readAt": AT, "checkedAt": LATER,
            "problems": [{ "kind": "metric", "metric": 2, "fault": "value" }],
            "isChecking": true,
        }),
        "crew.decisions" => json!({
            "project": PROJECT,
            "decisions": [{
                "id": "a_0", "goal": GOAL, "title": "登入頁", "kind": "question",
                "text": "先做哪個？", "options": ["登入", "註冊"], "recommended": "登入",
                "urgency": "high", "due": LATER, "answer": "登入", "by": "you",
                "askedAt": AT, "at": LATER,
            }],
            "next": "d-50",
        }),
        _ => return None,
    })
}

/// A sound request of every method of 協作 the third version added, in the order of
/// `Method::ALL`, as a session given all of it reads them.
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
