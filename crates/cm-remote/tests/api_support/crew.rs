//! 協作 reduced to one project, one goal and one task: a sound request of every method, in the
//! order of `Method::ALL`, and what the fake computer answers each with.

use cm_remote::api::{ApiRequest, ApiResponse, CrewGoal, CrewProject, CrewTask, Method};
use serde_json::{Value, json};

use super::{AT, INSTANCE, chat_json, from_json};

pub const PROJECT: &str = "g1a2b3";
pub const MEMBER: &str = "m1a2b3";
pub const GOAL: &str = "o1a2b3";
pub const TASK: &str = "t4k2az";
pub const LINEUP: &str = "l1a2b3";

pub fn member_json() -> Value {
    json!({
        "id": MEMBER, "name": "前端", "avatar": { "kind": "icon", "icon": "code", "color": "blue" },
        "worker": { "agent": "a7k2" }, "workerName": "Codex", "isLead": false, "model": "gpt-5.5",
        "effort": "high", "tier": "priority", "seats": 3, "note": "只改前端", "isHeld": false,
    })
}

pub fn project_json() -> Value {
    json!({
        "id": PROJECT, "name": "網站", "fromAccount": INSTANCE, "fromAccountName": "Work",
        "folders": [{ "id": "f1", "name": "app", "location": "~/Developer" }],
        "members": [member_json()], "capacities": [{ "name": "建置", "limit": 3 }],
        "askBeforeLanding": true, "handbookChangedAt": AT, "createdAt": AT, "updatedAt": AT,
    })
}

pub fn goal_json() -> Value {
    json!({
        "id": GOAL, "project": PROJECT, "title": "登入頁",
        "folder": { "id": "f1", "name": "app", "location": "~/Developer" },
        "state": "waiting",
        "waiting": {
            "reason": "folder_not_shared",
            "why": "wider_folder",
            "worker": { "worker": { "account": INSTANCE }, "name": "Work" },
            "wider": {
                "folder": { "id": "f2", "name": "Developer", "location": "~" },
                "account": INSTANCE, "name": "Work",
            },
        },
        "need": "folder",
        "lead": { "worker": { "account": INSTANCE }, "name": "Work" },
        "delay": { "reason": "handover", "since": AT, "cause": "weekly_limit" },
        "waitingMessages": [{ "key": "k1", "text": "先做登入", "images": 1, "at": AT }],
        "newsWaits": true, "chat": chat_json(), "isChatLive": true, "menuSince": AT,
        "leadChanges": [{
            "to": { "worker": { "account": INSTANCE }, "name": "Work" },
            "contextLost": true, "at": AT,
        }],
        "branch": "cm/goal/o1a2b3",
        "landing": {
            "state": "blocked", "into": "main", "ahead": 2, "problem": "dirty",
            "files": ["src/a.rs"],
        },
        "counts": { "needsYou": 1, "working": 2, "waiting": 3, "forLead": 4, "closed": 5 },
        "isArchived": false, "createdAt": AT, "updatedAt": AT,
    })
}

pub fn task_json() -> Value {
    json!({
        "id": TASK, "goal": GOAL, "project": PROJECT, "title": "登入表單", "ref": "#12",
        "member": MEMBER, "memberName": "前端", "worker": { "agent": "a7k2" },
        "workerName": "Codex", "model": "gpt-5.5-codex", "modelName": "GPT-5.5-Codex",
        "effort": "xhigh", "takesEffort": false, "tier": "priority", "tierName": "Fast",
        "state": "asking", "next": "you",
        "question": {
            "id": "q_1", "text": { "text": "用哪個？", "total": 9000 }, "options": ["A", "B"],
            "to": "you", "at": AT,
        },
        "summary": "做了一半", "dependsOn": ["ta7k2"], "uses": ["建置"], "workspace": "own",
        "branch": "cm/login-t4k2az", "changes": { "files": 2, "insertions": 30, "deletions": 4 },
        "isChatLive": false, "hasTranscript": true, "isLive": true, "canContinue": true,
        "unread": 1, "createdAt": AT, "startedAt": AT, "since": AT,
    })
}

pub fn worker_json() -> Value {
    json!({
        "worker": { "account": INSTANCE }, "name": "Work", "kind": "account", "state": "resting",
        "until": AT,
        "windows": [{
            "window": "five_hour", "minutes": 300, "source": "claude_code", "usedPercent": 100,
            "resetsAt": AT, "isLimited": true, "isStale": false, "observedAt": AT,
        }],
        "running": [TASK], "leading": [GOAL], "isLive": true,
        "desktop": { "state": "unavailable", "problem": "needs_authorization" },
        "engine": "cli",
    })
}

pub fn lineup_json() -> Value {
    json!({
        "id": LINEUP, "project": PROJECT, "goal": GOAL, "intro": "這個目標需要兩位",
        "cards": [{
            "member": {
                "name": "後端", "worker": { "account": INSTANCE }, "isLead": false, "seats": 2,
            },
            "workerName": "Work", "reason": "要寫 API", "exists": false,
        }],
        "state": "pending", "createdAt": AT,
    })
}

pub fn project() -> CrewProject {
    from_json(project_json())
}

pub fn goal() -> CrewGoal {
    from_json(goal_json())
}

pub fn task() -> CrewTask {
    from_json(task_json())
}

/// The member card a phone writes.
fn card() -> Value {
    json!({
        "name": "後端", "worker": { "account": INSTANCE },
        "avatar": { "kind": "text", "text": "後", "color": "green" },
        "isLead": true, "seats": 2, "engine": "desktop",
    })
}

/// What a phone asks with each method of 協作.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::CrewOverview => json!({}),
        Method::WatchCrew => json!({}),
        Method::UnwatchCrew => json!({}),
        Method::CrewGoals => json!({ "project": PROJECT, "isArchived": true, "limit": 10 }),
        Method::CrewGoal => json!({ "goal": GOAL }),
        Method::CrewTasks => json!({ "goal": GOAL, "closed": true, "text": "登入" }),
        Method::CrewTaskDetail => json!({ "task": TASK }),
        Method::CrewTaskText => json!({ "task": TASK, "of": "report", "offset": 10 }),
        Method::CrewTranscript => json!({ "task": TASK, "after": 3 }),
        Method::FollowCrewTask => json!({ "task": TASK }),
        Method::UnfollowCrewTask => json!({ "task": TASK }),
        Method::CrewHandbook => json!({ "project": PROJECT }),
        Method::CrewMemberImage => {
            json!({ "project": PROJECT, "member": MEMBER, "version": "00ff" })
        }
        Method::CrewHostUsage => json!({}),
        Method::CrewLineups => json!({ "project": PROJECT }),
        Method::CrewFolders => json!({}),
        Method::CrewChoices => json!({ "worker": { "agent": "a7k2" } }),
        Method::StopCrewTask => json!({ "task": TASK }),
        Method::StopCrewGoal => json!({ "goal": GOAL }),
        Method::PauseCrew => json!({}),
        Method::HoldCrewMember => {
            json!({ "project": PROJECT, "member": MEMBER, "isHeld": true })
        }
        Method::ResumeCrew => json!({}),
        Method::StartCrewGoal => json!({
            "key": "k-goal", "project": PROJECT, "text": "做登入頁", "images": ["i_1"],
            "folder": "f1", "lead": MEMBER,
        }),
        Method::OpenCrewGoal => json!({ "goal": GOAL }),
        Method::SendCrewGoal => json!({ "goal": GOAL, "key": "k-say", "text": "先做表單" }),
        Method::UpdateCrewGoal => json!({ "goal": GOAL, "title": "登入", "isArchived": false }),
        Method::LandCrewGoal => json!({ "goal": GOAL }),
        Method::SendCrewTask => json!({
            "key": "k-task", "task": TASK, "text": "改用 B", "interrupt": true,
        }),
        Method::AnswerCrewTask => json!({ "task": TASK, "question": "q_1", "answer": "B" }),
        Method::MoveCrewTask => json!({ "task": TASK, "member": MEMBER }),
        Method::MergeCrewTasks => json!({ "tasks": [TASK] }),
        Method::CloseCrewTask => json!({ "task": TASK, "how": "discarded" }),
        Method::CreateCrewProject => json!({
            "key": "k-project", "name": "網站", "folders": ["f1"], "lead": INSTANCE,
        }),
        Method::UpdateCrewProject => json!({
            "project": PROJECT, "folders": ["f1", "f2"],
            "capacities": [{ "name": "建置", "limit": 3 }], "askBeforeLanding": true,
        }),
        Method::DeleteCrewProject => json!({ "project": PROJECT }),
        Method::AddCrewMember => {
            json!({ "key": "k-member", "project": PROJECT, "member": card() })
        }
        Method::UpdateCrewMember => {
            json!({ "project": PROJECT, "id": MEMBER, "member": card() })
        }
        Method::RemoveCrewMember => json!({ "project": PROJECT, "member": MEMBER }),
        Method::MoveCrewMember => {
            json!({ "project": PROJECT, "member": MEMBER, "before": "m00002" })
        }
        Method::SetCrewMemberImage => json!({ "project": PROJECT, "member": MEMBER }),
        Method::SetCrewHandbook => json!({ "project": PROJECT, "text": "先跑測試" }),
        Method::GiveCrewFolder => {
            json!({ "project": PROJECT, "folder": "f2", "account": INSTANCE })
        }
        Method::EndCrewRest => json!({ "worker": { "account": INSTANCE } }),
        Method::ApplyCrewLineup => json!({ "lineup": LINEUP, "members": [card()] }),
        Method::DismissCrewLineup => json!({ "lineup": LINEUP }),
        Method::BeginCrewImage => json!({
            "for": { "kind": "goal", "goal": GOAL }, "mediaType": "image/png", "bytes": 8,
        }),
        Method::FinishCrewImage => json!({ "upload": "u1" }),
        _ => return crew2_body(method.name()),
    })
}

/// A sound request of every method of 協作, in the order of `Method::ALL`.
pub fn sound_requests() -> Vec<ApiRequest> {
    Method::ALL
        .iter()
        .filter_map(|method| Some((*method, body(*method)?)))
        .map(|(method, body)| {
            ApiRequest::decode(method, body.to_string().as_bytes())
                .unwrap_or_else(|error| panic!("{method:?}: {error:?}"))
        })
        .collect()
}

/// What the computer answers each method of 協作 with, all of it said.
pub fn answer_json(method: Method) -> Value {
    let pause = json!({ "isPaused": true, "since": AT, "held": 2, "waiting": 1 });
    match method {
        Method::CrewOverview => json!({
            "pause": pause, "projects": [project_json()], "workers": [worker_json()],
            "goals": [goal_json()], "tasks": [task_json()], "lineups": [lineup_json()],
            "next": "o-2",
        }),
        Method::WatchCrew | Method::FollowCrewTask => {
            json!({ "subscription": 4, "sequence": 1 })
        }
        Method::CrewGoals => json!({ "goals": [goal_json()], "next": "c-1" }),
        Method::CrewTasks => json!({ "tasks": [task_json()], "next": "c-1", "total": 12 }),
        Method::CrewTaskDetail => json!({
            "task": task_json(), "spec": { "text": "寫表單" }, "model": "gpt-5.5",
            "report": { "text": "完成", "total": 70_000 }, "kept": "有未提交的檔案",
            "files": [{ "path": "src/a.rs", "added": 3, "removed": 1 }], "filesTotal": 300,
            "history": [{ "at": AT, "by": "lead", "what": "created" }],
        }),
        Method::CrewTaskText => json!({ "text": "報告", "next": 20 }),
        Method::CrewTranscript => json!({
            "task": TASK,
            "events": [
                { "seq": 4, "at": AT, "item": { "kind": "text", "text": { "text": "好" } } },
                { "seq": 5, "at": AT, "item": {
                    "kind": "tool", "id": "c1", "name": "Bash", "category": "command",
                    "target": "npm test",
                } },
            ],
            "from": 4, "to": 6, "next": 6, "hasEarlier": true, "hasLater": false,
        }),
        Method::CrewHandbook | Method::SetCrewHandbook => json!({
            "project": PROJECT, "text": "先跑測試", "updatedAt": AT, "by": "lead",
            "before": "以前的",
        }),
        Method::CrewMemberImage => json!({ "version": "00ff" }),
        Method::CrewHostUsage => json!({
            "memoryTotal": 16_000_000_000_u64, "memoryAvailable": 6_000_000_000_u64,
            "memoryReserve": 1_700_000_000_u64, "cpuPercent": 42, "agentsRunning": 2,
            "tasksWaitingForMemory": 1, "observedAt": AT,
        }),
        Method::CrewLineups => json!({ "lineups": [lineup_json()] }),
        Method::CrewFolders => {
            json!({ "folders": [{ "id": "f1", "name": "app", "location": "~/Developer" }] })
        }
        Method::CrewChoices => json!({
            "models": [{
                "id": "gpt-5.5", "label": "GPT-5.5", "efforts": ["low", "high"],
                "tiers": [{ "id": "priority", "label": "Fast", "description": "1.5x usage" }],
            }],
            "defaultModel": "gpt-5.5", "isUnreadable": false,
            "engines": [{ "engine": "cli", "isReady": true },
                { "engine": "desktop", "isReady": false, "problem": "needs_authorization" }],
            "engine": "cli",
        }),
        Method::StopCrewTask
        | Method::AnswerCrewTask
        | Method::MoveCrewTask
        | Method::CloseCrewTask => task_json(),
        Method::SendCrewTask => {
            json!({ "id": "s1", "when": "interrupts", "state": "sent", "task": task_json() })
        }
        Method::MergeCrewTasks => json!({ "merges": [{
            "task": task_json(), "result": "conflict", "files": ["src/a.rs"], "reason": "衝突",
        }] }),
        Method::CrewGoal
        | Method::StopCrewGoal
        | Method::StartCrewGoal
        | Method::OpenCrewGoal
        | Method::SendCrewGoal
        | Method::UpdateCrewGoal
        | Method::LandCrewGoal => goal_json(),
        Method::PauseCrew | Method::ResumeCrew => pause,
        Method::HoldCrewMember
        | Method::CreateCrewProject
        | Method::UpdateCrewProject
        | Method::AddCrewMember
        | Method::UpdateCrewMember
        | Method::RemoveCrewMember
        | Method::MoveCrewMember
        | Method::SetCrewMemberImage => project_json(),
        Method::EndCrewRest => worker_json(),
        Method::ApplyCrewLineup | Method::DismissCrewLineup => lineup_json(),
        Method::BeginCrewImage => json!({ "upload": "u1", "partBytes": 1024 }),
        Method::FinishCrewImage => json!({ "id": "i_1" }),
        _ => crew2_answer_json(method.name())
            .or_else(|| super::crew3::answer_json(method.name()))
            .or_else(|| super::crew4::answer_json(method.name()))
            .unwrap_or_else(|| json!({})),
    }
}

pub fn answer(method: Method) -> ApiResponse {
    ApiResponse::decode(method, answer_json(method).to_string().as_bytes())
        .unwrap_or_else(|error| panic!("{method:?}: {error}"))
}

/// `extra` laid over `base`: objects merge field by field, anything else is replaced.
pub fn merged(base: Value, extra: Value) -> Value {
    match (base, extra) {
        (Value::Object(mut base), Value::Object(extra)) => {
            for (name, value) in extra {
                let old = base.remove(&name).unwrap_or(Value::Null);
                base.insert(name, merged(old, value));
            }
            Value::Object(base)
        }
        (_, extra) => extra,
    }
}

/// A task as an older phone is sent it: waiting on a worker at rest, stopped once, kept.
pub fn task_old_json() -> Value {
    merged(
        task_json(),
        json!({
            "wait": { "reason": "resting", "until": AT },
            "stop": { "reason": "error", "detail": "網路斷了" },
            "closed": { "how": "kept", "by": "user", "at": AT },
        }),
    )
}

/// The same task as a phone with `crew2` is sent it: every mark of its row, the real reason of
/// its wait and what its question asks to run.
pub fn task2_json() -> Value {
    merged(
        task_old_json(),
        json!({
            "variant": { "group": "v1a2b3", "index": 2, "of": 3 },
            "forkedFrom": "ta7k2",
            "review": { "of": "ta7k2", "round": 2, "verdict": "fix_then_merge", "isSentBack": true },
            "standing": "unverified",
            "handIn": {
                "state": "queued", "id": "#88", "position": 2, "commit": "0a1b2c3d", "byHand": true,
                "isReleased": true, "at": AT, "checkedAt": AT,
            },
            "lastToolAt": AT, "lastOutputAt": AT, "buildQueue": 1, "isRestricted": true,
            "scope": ["src/login/"], "overlaps": ["ta7k2"], "outsideScope": ["README.md"],
            "wait": {
                "actualReason": "quota", "position": 2, "queue": 5, "holders": ["ta7k2"],
                "eta": AT, "condition": { "kind": "log", "path": "build.log", "contains": "done" },
                "watch": "w_7",
            },
            "question": {
                "kind": "command",
                "command": { "text": "rm -rf build⟨U+200B⟩", "hasHidden": true },
            },
            "stop": { "cause": "network" },
            "closed": { "keepsWorktree": true },
        }),
    )
}

pub fn ask_json() -> Value {
    json!({
        "id": "a_1", "goal": GOAL, "kind": "question", "text": { "text": "要先做哪一個？" },
        "options": ["登入", "註冊"], "recommended": "登入", "at": AT,
    })
}

/// A goal as a phone with `crew2` is sent it; `goal_json` is what an older one gets.
pub fn goal2_json() -> Value {
    let mut lead_changes = goal_json()["leadChanges"].clone();
    lead_changes[0]["actualCause"] = json!("record_too_large");
    merged(
        goal_json(),
        json!({
            "delay": { "actualCause": "weekly_limit" },
            "leadChanges": lead_changes,
            "asks": [ask_json(), {
                "id": "a_2", "goal": GOAL, "task": TASK, "kind": "report",
                "text": { "text": "要不要保留舊的 API？", "total": 4000 }, "at": AT,
            }],
            "cardSince": AT,
            "record": { "bytes": 600_000_000_u64, "limit": 500_000_000_u64 },
        }),
    )
}

pub fn workflow_json() -> Value {
    json!({
        "handIn": { "text": "scripts/hand-in.sh" },
        "handInStatus": { "text": "scripts/status.sh --json" },
        "memberCommands": [{ "text": "pnpm test" }, { "text": "rm⟨U+00A0⟩-rf", "hasHidden": true }],
        "machineCommand": { "text": "x".repeat(1000), "isCut": true },
        "keepMergedWorktrees": true,
        "spareWorktrees": 2,
    })
}

/// A project as a phone with `crew2` is sent it; `project_json` is what an older one gets.
pub fn project2_json() -> Value {
    merged(
        project_json(),
        json!({
            "workflow": workflow_json(),
            "members": [merged(member_json(), json!({
                "specTemplate": ["要做什麼", "怎麼驗"], "handbookSections": ["部署"],
            }))],
        }),
    )
}

/// A worker as a phone with `crew2` is sent it; `worker_json` is what an older one gets.
pub fn worker2_json() -> Value {
    merged(
        worker_json(),
        json!({ "holdsNewStarts": true, "desktop": { "holdsNewStarts": true } }),
    )
}

pub fn inbox_item_json() -> Value {
    json!({
        "key": "approval-t4k2az-q_1", "kind": "approval", "task": TASK, "title": "登入表單",
        "worker": { "worker": { "agent": "a7k2" }, "name": "Codex" },
        "text": { "text": "要清掉舊的建置" },
        "command": { "text": "rm -rf build⟨U+200B⟩", "hasHidden": true },
        "id": "q_1", "at": AT,
    })
}

pub fn watch_json() -> Value {
    json!({
        "id": "w_7", "project": PROJECT, "goal": GOAL, "task": TASK,
        "condition": { "kind": "file", "path": "out/ready" }, "note": "等建置",
        "deadline": AT, "state": "met", "detail": "出現了", "at": AT, "endedAt": AT,
    })
}

pub fn job_json() -> Value {
    json!({
        "id": "job_3", "project": PROJECT, "goal": GOAL, "task": TASK,
        "command": { "text": "cargo build --release" }, "isDetached": true, "state": "exited",
        "exitCode": 101, "startedAt": AT, "endedAt": AT,
        "tail": { "text": "error: linking failed", "total": 9000 },
    })
}

pub fn worktrees_json() -> Value {
    json!({
        "project": PROJECT,
        "worktrees": [{
            "id": "wt_4", "name": "cm-t4k2az", "branch": "cm/login-t4k2az", "task": TASK,
            "goal": GOAL, "title": "登入表單", "state": "merged", "isMerged": true,
            "bytes": 1_048_576, "changedAt": AT,
        }],
        "isMeasuring": true, "next": "w2",
    })
}

pub fn agent_json() -> Value {
    json!({
        "id": "a7k2", "name": "Codex", "kind": "codex",
        "program": { "text": "~/.local/bin/codex" },
        "args": [{ "text": "--sandbox" }], "codexHome": "~/.codex-work",
        "model": "gpt-5.5", "effort": "high", "concurrency": 2, "version": "0.98.0",
        "problem": "signed out",
    })
}

pub fn old_worktrees_json() -> Value {
    json!({
        "project": PROJECT,
        "tasks": [{ "task": "ta7k2", "title": "舊的任務", "folder": "cm-ta7k2", "kept": "有未提交的檔案" }],
        "total": 3, "isAgreed": true,
    })
}

/// A sound body of every method of 協作 the computer's second phone version added, by name.
pub fn crew2_body(method: &str) -> Option<Value> {
    Some(match method {
        "crew.inbox" => json!({ "project": PROJECT, "after": "p2" }),
        "crew.answerAsk" => json!({ "goal": GOAL, "ask": "a_1", "answer": "登入\n比較急" }),
        "crew.dismissAsk" => json!({ "goal": GOAL, "ask": "a_1" }),
        "crew.reviewComments" => json!({ "task": TASK, "after": "c2" }),
        "crew.sendBack" => json!({ "task": TASK, "comments": [0, 2], "note": "先修這兩條" }),
        "crew.forkTask" => json!({
            "key": "k-fork", "task": TASK, "direction": "改用伺服器端", "member": MEMBER,
        }),
        "crew.batch" => json!({
            "key": "k-batch", "tasks": [TASK, "ta7k2"], "action": "close", "how": "kept",
        }),
        "crew.digest" => json!({ "project": PROJECT, "day": "yesterday", "after": "d2" }),
        "crew.handIn" => json!({ "task": TASK, "step": "mark_merged", "commit": "0a1b2c3d" }),
        "crew.watches" => json!({ "project": PROJECT }),
        "crew.cancelWatch" => json!({ "watch": "w_7" }),
        "crew.jobs" => json!({ "project": PROJECT, "after": "j2" }),
        "crew.stopJob" => json!({ "project": PROJECT, "job": "job_3" }),
        "crew.machines" => json!({ "project": PROJECT }),
        "crew.openGoalAnew" => json!({ "goal": GOAL }),
        "crew.taskDiff" => json!({ "task": TASK, "file": "f12", "after": "h2" }),
        "crew.approve" => json!({
            "task": TASK, "question": "q_1", "approve": true, "note": "只這一次",
        }),
        "crew.worktrees" => json!({ "project": PROJECT, "after": "w2" }),
        "crew.removeWorktree" => json!({
            "project": PROJECT, "id": "wt_4", "confirm": true, "unmerged": true,
        }),
        "crew.agents" => json!({ "project": PROJECT }),
        "crew.setAgentChoice" => json!({
            "project": PROJECT, "agent": "a7k2", "model": "gpt-5.5", "effort": "high",
        }),
        "crew.oldWorktrees" => json!({ "project": PROJECT }),
        "crew.cleanOldWorktrees" => json!({ "project": PROJECT, "confirm": true }),
        _ => return None,
    })
}

/// What the computer answers each of those with, all of it said, by name.
pub fn crew2_answer_json(method: &str) -> Option<Value> {
    let entry = json!({
        "task": TASK, "goal": GOAL, "title": "登入表單", "ref": "#12", "memberName": "前端",
        "at": AT,
    });
    Some(match method {
        "crew.inbox" => json!({
            "project": PROJECT,
            "items": [inbox_item_json(), {
                "key": "folder-o1a2b3", "kind": "folder", "goal": GOAL,
                "folder": {
                    "folder": { "id": "f2", "name": "Developer", "location": "~" },
                    "account": INSTANCE, "name": "Work",
                },
                "at": AT,
            }],
            "next": "p2",
        }),
        "crew.answerAsk" | "crew.dismissAsk" | "crew.openGoalAnew" => goal2_json(),
        "crew.reviewComments" => json!({
            "task": TASK,
            "comments": [{
                "index": 0, "file": "src/a.rs", "line": 12, "text": { "text": "這裡會溢位" },
                "test": "login::overflows",
            }],
            "next": "c2",
        }),
        "crew.sendBack" | "crew.forkTask" | "crew.handIn" | "crew.approve" => task2_json(),
        "crew.batch" => {
            json!({ "outcomes": [{ "id": TASK }, { "id": "ta7k2", "reason": "handed_in" }] })
        }
        "crew.digest" => json!({
            "project": PROJECT, "day": "today", "from": AT, "to": AT,
            "merged": [entry.clone()],
            "returned": [merged(entry.clone(), json!({ "how": "discarded", "reason": "CI 失敗" }))],
            "working": [entry.clone()], "waiting": [],
            "boss": [inbox_item_json()],
            "quota": [{
                "worker": { "account": INSTANCE }, "name": "Work", "holdsNewStarts": true,
                "windows": [{
                    "window": "weekly", "usedPercent": 92, "isLimited": false, "isStale": false,
                    "observedAt": AT,
                }],
            }],
            "next": "d2",
        }),
        "crew.watches" => json!({ "project": PROJECT, "watches": [watch_json()] }),
        "crew.cancelWatch" => watch_json(),
        "crew.jobs" => json!({ "project": PROJECT, "jobs": [job_json()], "next": "j2" }),
        "crew.stopJob" => job_json(),
        "crew.machines" => json!({
            "project": PROJECT,
            "buildSlots": {
                "slots": 2,
                "running": [{
                    "name": "Work", "account": INSTANCE, "task": TASK, "label": "cargo build",
                    "since": AT,
                }],
                "queued": [{ "name": "Home", "since": AT }],
            },
            "machines": [{
                "name": "ci-1", "slots": 4,
                "running": [{ "label": "web", "task": TASK, "since": AT }], "queued": [],
            }],
            "problem": "狀態指令逾時", "checkedAt": AT, "hasCommand": true,
        }),
        "crew.taskDiff" => json!({
            "task": TASK,
            "files": [{
                "id": "f12", "path": "src/a.rs", "from": "src/b.rs", "status": "renamed",
                "added": 3, "removed": 1,
            }, { "id": "f13", "path": "logo.png", "status": "added", "isBinary": true }],
            "file": "f12",
            "hunks": [{
                "oldStart": 1, "oldLines": 2, "newStart": 1, "newLines": 3,
                "lines": [" fn a() {", "+    b();", " }"],
            }],
            "isBinary": false, "isCut": true, "base": "0a1b2c3", "head": "4d5e6f7", "next": "h2",
        }),
        "crew.worktrees" | "crew.removeWorktree" => worktrees_json(),
        "crew.agents" => json!({ "agents": [agent_json()] }),
        "crew.setAgentChoice" => agent_json(),
        "crew.oldWorktrees" | "crew.cleanOldWorktrees" => old_worktrees_json(),
        _ => return None,
    })
}

/// Every method of 協作 the computer's second phone version added.
pub const CREW2_METHODS: &[&str] = &[
    "crew.inbox",
    "crew.answerAsk",
    "crew.dismissAsk",
    "crew.reviewComments",
    "crew.sendBack",
    "crew.forkTask",
    "crew.batch",
    "crew.digest",
    "crew.handIn",
    "crew.watches",
    "crew.cancelWatch",
    "crew.jobs",
    "crew.stopJob",
    "crew.machines",
    "crew.openGoalAnew",
    "crew.taskDiff",
    "crew.approve",
    "crew.worktrees",
    "crew.removeWorktree",
    "crew.agents",
    "crew.setAgentChoice",
    "crew.oldWorktrees",
    "crew.cleanOldWorktrees",
];
