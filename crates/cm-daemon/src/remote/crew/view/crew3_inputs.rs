//! 協作 as the computer keeps it, with what PR #8 and #9 added in every place a phone reads it:
//! the inputs of the third phone version's tests, and of the record of what a phone with `crew2`
//! alone reads of them (`crew2_bytes.json`).

use serde_json::{Value, json};

use crate::remote::testing::crew as sample;

pub(super) const AT: &str = sample::AT;
/// A command as a member asks to run it.
pub(super) const COMMAND: &str = "rm -rf build && make";

pub(super) fn home(rest: &str) -> String {
    format!("{}/{rest}", sample::HOME)
}

/// What a model wrote: a place of this computer, and a line that looks like it holds a secret.
pub(super) fn model_said(what: &str) -> String {
    format!(
        "{what} in {}\nexport API_KEY=abc123KEY-SECRET\nthen done",
        home("app/src")
    )
}

fn reading(runs_out: bool) -> Value {
    let mut window = json!({
        "window": "five_hour", "usedPercent": 80, "resetsAt": AT, "observedAt": AT,
    });
    if runs_out {
        window["runsOutAt"] = json!("2026-11-21T07:30:00Z");
    }
    window
}

/// A task that asks the person to approve a command 駕駛員 passed on, done once, merged and
/// landed.
pub(super) fn task() -> Value {
    let mut task = sample::task_json("t1a2b3", "asking", "you");
    task["question"]["kind"] = json!("command");
    task["question"]["command"] = json!(COMMAND);
    task["question"]["summary"] = json!(model_said("Deletes the build"));
    task["question"]["passedOn"] = json!({
        "advice": {"approve": true, "note": model_said("Safe")}, "at": AT,
    });
    task["result"] = json!("landed");
    task["closed"] = json!({
        "how": "merged", "by": "lead", "at": AT, "landedAt": "2026-11-21T09:00:00Z",
    });
    task
}

/// A goal another goal's 駕駛員 opened, whose 駕駛員 asks with a due time, handed over as its
/// account nearly ran out.
pub(super) fn goal() -> Value {
    let mut goal = sample::goal_json("o1a2b3");
    let lead = json!({"worker": {"account": sample::ACCOUNT}, "name": "Work"});
    goal["asks"] = json!([
        {"id": "k1a2b3", "goal": "o1a2b3", "kind": "new_goal", "text": "Billing", "at": AT},
        {"id": "k2b3c4", "goal": "o1a2b3", "kind": "question", "text": "Which?",
            "options": ["A", "B"], "at": AT, "urgency": "high", "due": "2026-11-21T10:00:00Z",
            "reminded": {"stage": "soon", "at": "2026-11-21T09:50:00Z"}},
    ]);
    goal["delay"] = json!({"reason": "handover", "since": AT, "cause": "nearly_full"});
    goal["leadChanges"] = json!([{"from": lead, "to": lead, "cause": "nearly_full", "at": AT}]);
    goal["counts"] = json!({
        "needsYou": 1, "working": 0, "waiting": 1, "forLead": 0, "closed": 4,
        "landed": 2, "unlanded": 1, "unmerged": 1,
    });
    goal
}

pub(super) fn project() -> Value {
    let mut project = serde_json::to_value(sample::project()).expect("JSON");
    project["leadsOpenGoals"] = json!(false);
    project["maxOpenGoals"] = json!(5);
    project["maxWatches"] = json!(64);
    project["memberReadFolders"] = json!([home("Shared/docs"), home("Shared/specs")]);
    project["dashboardCommand"] = json!("./scripts/dash.sh");
    project["machineCommand"] = json!("./scripts/machines.sh");
    project
}

pub(super) fn worker() -> Value {
    let mut worker = serde_json::to_value(sample::worker("ready")).expect("JSON");
    worker["windows"] = json!([reading(true)]);
    worker["familyRests"] = json!([{
        "family": "Claude/GPT\nPATH-SECRET", "until": AT, "cards": ["m1a2b3"],
        "others": ["Gemini"],
    }]);
    worker
}

pub(super) fn inbox() -> Value {
    let worker = json!({"worker": {"account": sample::ACCOUNT}, "name": "Work"});
    json!([
        {"key": "approval:t1a2b3:q1", "kind": "approval", "task": "t1a2b3",
            "text": "Clean the build", "detail": COMMAND, "id": "q1", "worker": worker,
            "summary": model_said("Deletes the build"),
            "passedOn": {"advice": {"approve": false, "note": model_said("Risky")}, "at": AT},
            "at": AT},
        {"key": "approval:t2b3c4:q2", "kind": "approval", "task": "t2b3c4",
            "text": "Push", "detail": "git push", "id": "q2", "worker": worker,
            "passedOn": {"at": AT}, "at": AT},
        {"key": "ask:k2b3c4", "kind": "ask", "goal": "o1a2b3", "text": "Which?",
            "options": ["A", "B"], "id": "k2b3c4", "urgency": "high",
            "due": "2026-11-21T10:00:00Z", "at": AT},
        {"key": "ask:k1a2b3", "kind": "new_goal", "goal": "o9z8y7", "title": "Billing",
            "text": "Fix the app", "id": "k1a2b3", "at": AT},
    ])
}

pub(super) fn watch() -> Value {
    json!({
        "id": "w1a2b3", "project": "g1a2b3", "goal": "o1a2b3",
        "condition": {"kind": "files", "paths": [home("app/a.rs"), home("app/docs/b.md")]},
        "note": "either", "deadline": "2026-11-22T08:00:00Z", "state": "pending", "at": AT,
    })
}

pub(super) fn jobs() -> Value {
    json!([
        {"id": "0b5e8f0e-3a3c-4e57-9d55-4b1f6c0c7e21.j12", "project": "g1a2b3",
            "command": "make watch", "state": "running", "startedAt": AT, "pid": 4242,
            "log": home("Library/LOG-SECRET.log")},
        {"id": "0b5e8f0e-3a3c-4e57-9d55-4b1f6c0c7e21.j13", "project": "g1a2b3",
            "command": "make once", "state": "exited", "exitCode": 0, "startedAt": AT,
            "endedAt": AT, "pid": 4243, "log": home("Library/LOG-SECRET.log")},
    ])
}

pub(super) fn machines() -> Value {
    let disk = |name: &str, path: Option<String>| {
        json!({"name": name, "path": path, "freeBytes": 10_000_000_000_u64,
               "totalBytes": 500_000_000_000_u64, "hasProject": true, "isLow": true})
    };
    json!({
        "project": "g1a2b3",
        "buildSlots": {"slots": 2, "running": [], "queued": []},
        "machines": [{"name": "builder", "running": [], "queued": [],
            "disks": [disk("data", None)]}],
        "hasCommand": true,
        "chats": {"inUse": 18, "limit": 64, "waiting": 2},
        "disks": [disk("Macintosh HD", Some(home("DISK-SECRET"))),
                  disk("NAS\u{202e}\nPATH-SECRET", Some("/Volumes/NAS-SECRET".into()))],
    })
}

pub(super) fn digest() -> Value {
    json!({
        "project": "g1a2b3", "day": "today", "from": AT, "to": AT,
        "merged": [], "returned": [], "working": [], "waiting": [],
        "boss": inbox(),
        "quota": [{"worker": {"account": sample::ACCOUNT}, "name": "Work",
            "windows": [reading(true)]}],
    })
}

pub(super) fn detail() -> Value {
    let mut detail = serde_json::to_value(sample::detail()).expect("JSON");
    detail["task"] = task();
    detail["watches"] = json!([watch()]);
    detail
}
