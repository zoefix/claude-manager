//! What the pretend daemon answers in the checks' tests: answers as the daemon gives them, with
//! everything plugins must not read marked `SECRET`.

use cm_model::{
    Color, Environment, Instance, InstanceId, InstanceName, Locale, Preferences, Resources, Slot,
    Timezone, VoiceAsr, VoiceLlm, VoicePreferences,
};
use cm_proto::plugin_api;
use cm_proto::{InstanceStatus, InstanceView};
use jiff::Timestamp;
use serde_json::{Value, json};

pub(super) const AT: &str = "2026-12-01T08:00:00Z";
const ACCOUNT: &str = "00000000-0000-0000-0000-000000000001";

/// The daemon's own name of the method plugins call `api`.
pub(super) fn internal(api: &str) -> &'static str {
    plugin_api::by_api(api).unwrap().method
}

/// Whether `value` still holds anything plugins must not read.
pub(super) fn has_secret(value: &Value) -> bool {
    value.to_string().contains("SECRET")
}

/// What a program said when it failed.
fn said() -> String {
    "codex said: zoe-MAIL-SECRET@example.com is not signed in, see /Users/me-SECRET/.codex"
        .to_owned()
}

pub(super) fn status_json() -> Value {
    json!({
        "state": {"kind": "running"}, "since": AT, "sessions": 1, "pendingRestart": false,
        "receiverPlugins": [
            {"name": "audit", "state": "failed", "detail": format!("exit 1: {}", said())},
            {"name": "notes", "state": "installed"},
        ],
        "codex": {
            "setup": {"kind": "failed", "error": {
                "code": "codex_not_installed", "message": "Codex is not installed in this account",
                "params": {"account": "Work", "detail": said()},
            }},
            "signIn": {
                "kind": "signedIn", "email": "zoe-SECRET@example.com", "plan": "SECRET",
                "isKey": false,
            },
            "signingIn": {
                "way": "deviceCode", "startedAt": AT,
                "step": {
                    "kind": "waiting", "userCode": "ABCD-SECRET",
                    "page": "https://auth.example.com/SECRET",
                },
            },
        },
    })
}

pub(super) fn view_json(id: InstanceId) -> Value {
    let instance = Instance {
        id,
        slot: Slot::FIRST,
        name: InstanceName::parse("Work").unwrap(),
        color: Color::Blue,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        hardware: cm_model::HardwareProfile::default(),
        proxy_location_override: None,
        follow_proxy_region: Some(false),
        is_timezone_settled: true,
        share_sessions: false,
        sync_host_sessions: true,
        lan_access: false,
        claude_options: Vec::new(),
        task_limit: None,
        build_place: Default::default(),
        engine: Default::default(),
        has_claude: true,
        has_codex: true,
        claude_version: None,
        avatar: None,
        disk_location: None,
        sort_order: 0,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let status: InstanceStatus = serde_json::from_value(status_json()).unwrap();
    serde_json::to_value(InstanceView {
        instance,
        status,
        proxy_hidden: false,
        managed: false,
    })
    .unwrap()
}

/// The app's settings with voice input set up.
pub(super) fn preferences() -> Preferences {
    Preferences {
        menu_bar: false,
        voice: VoicePreferences {
            enabled: true,
            asr: VoiceAsr {
                endpoint: "wss://speech.example.com/SECRET".to_owned(),
                ..VoiceAsr::default()
            },
            llm: VoiceLlm {
                base_url: "https://llm.example.com/SECRET".to_owned(),
                ..VoiceLlm::default()
            },
            glossary: vec!["SECRET".to_owned()],
            ..VoicePreferences::default()
        },
        ..Preferences::default()
    }
}

pub(super) fn task_json(id: &str) -> Value {
    json!({
        "id": id, "goal": "o1a2b3", "project": "g1a2b3", "title": "Fix the login page",
        "member": "m1a2b3", "memberName": "前端", "worker": {"account": ACCOUNT},
        "workerName": "Work", "state": "asking", "next": "you",
        "activity": {"kind": "command", "text": "cat ~/.ssh/id-SECRET", "since": AT},
        "question": {
            "id": "q1", "text": "May I read the key?", "to": "you", "at": AT,
            "kind": "command", "command": "cat ~/.ssh/id-SECRET", "summary": "Reads one file.",
            "script": script(),
        },
        "stop": {"reason": "exited", "detail": said()},
        "summary": "Half done", "dependsOn": [], "uses": [], "workspace": "own",
        "branch": "cm/x-t1a2b3", "input": {"isLive": true, "canContinue": true},
        "lastTool": {"text": "Bash: curl -H 'Authorization: SECRET'", "at": AT},
        "agents": {
            "running": 1, "done": 0, "failed": 0,
            "items": [{
                "id": "toolu_1", "title": "Check the login form", "kind": "Explore",
                "state": "running", "started": AT, "steps": 3,
                "now": "Bash curl -H 'Authorization: SECRET'",
            }],
        },
        "createdAt": AT, "since": AT,
    })
}

/// `crew.send`'s receipt, with its task.
pub(super) fn sent_json() -> Value {
    json!({"id": "s1", "when": "next_step", "state": "queued", "task": task_json("t1a2b3")})
}

pub(super) fn detail_json() -> Value {
    json!({
        "task": task_json("t1a2b3"), "spec": "Fix the login page.", "files": [],
        "history": [
            {"at": AT, "by": "you", "what": "messaged", "text": "Use the new form."},
            {"at": AT, "by": "you", "what": "approved", "text": "rm -rf build-SECRET"},
            {"at": AT, "by": "lead", "what": "denied", "text": "curl SECRET"},
            {"at": AT, "what": "rested", "text": said()},
            {"at": AT, "what": "retried", "text": said()},
            {"at": AT, "what": "stopped", "text": said()},
        ],
        "reportCard": {
            "standing": "done", "conclusion": "The form loses what was typed.",
            "verdict": "fix_then_merge", "at": AT,
            "comments": [{
                "file": "src/login.ts", "line": 12, "text": "The form clears on error.",
                "test": "login keeps the name",
                "evidence": format!("npm test -- --token SECRET\n{}", said()),
            }],
        },
    })
}

pub(super) fn worker_json() -> Value {
    json!({
        "worker": {"account": ACCOUNT}, "name": "Work", "kind": "account", "state": "unavailable",
        "problem": "cannot_start", "detail": said(), "running": [], "isLive": true,
        "desktop": {"state": "unavailable", "problem": "signed_out", "detail": said()},
    })
}

/// A script a command runs, named as the command names it.
fn script() -> Value {
    json!({"path": "scripts/SECRET.sh", "sha256": "a".repeat(64), "bytes": 12, "change": "new"})
}

/// A rule 駕駛員 proposed: its value is a command, or a folder's whole path.
fn rule() -> Value {
    json!({
        "id": "r1a2b3", "goal": "o1a2b3", "kind": "read", "value": "/Users/me-SECRET/data",
        "reason": "To read the data.", "state": "proposed", "proposedAt": AT,
    })
}

fn inbox_items() -> Value {
    json!([
        {
            "key": "approval:q1", "kind": "approval", "task": "t1a2b3", "id": "q1",
            "text": "Needs the key", "detail": "cat ~/.ssh/id-SECRET", "script": script(),
            "at": AT,
        },
        {
            "key": "hand_in:t1a2b3", "kind": "hand_in", "task": "t1a2b3",
            "detail": "gh pr merge --admin SECRET", "at": AT,
        },
        {"key": "question:q2", "kind": "question", "text": "Which colour?", "at": AT},
        {
            "key": "rule:r1a2b3", "kind": "rule", "goal": "o1a2b3", "id": "r1a2b3",
            "text": "To read the data.", "detail": "read:/Users/me-SECRET/data", "rule": rule(),
            "at": AT,
        },
        {
            "key": "thread:h1a2b3", "kind": "thread", "goal": "o1a2b3", "id": "h1a2b3",
            "task": "t1a2b3", "title": "Ship the login page",
            "text": "Which token does `curl -H 'Authorization: SECRET'` need?", "at": AT,
        },
    ])
}

pub(super) fn goal_json() -> Value {
    json!({
        "id": "o1a2b3", "project": "g1a2b3", "title": "Ship the login page", "folder": "/repo",
        "state": "idle", "branch": "cm/goal/o1a2b3", "workBranch": "release",
        "rules": [rule()],
        "counts": {"needsYou": 0, "working": 0, "waiting": 0, "forLead": 0, "closed": 0},
        "createdAt": AT, "updatedAt": AT,
    })
}

pub(super) fn inbox_json() -> Value {
    json!({ "project": "g1a2b3", "items": inbox_items() })
}

pub(super) fn digest_json() -> Value {
    json!({
        "project": "g1a2b3", "day": "today", "from": AT, "to": AT, "merged": [],
        "returned": [], "working": [], "waiting": [], "boss": inbox_items(), "quota": [],
    })
}

pub(super) fn lineup_json() -> Value {
    json!({
        "id": "l1a2b3", "project": "g1a2b3", "goal": "o1a2b3", "conversation": "c1",
        "intro": "Two members.", "cards": [], "workers": [worker_json()], "state": "pending",
        "createdAt": AT,
    })
}

pub(super) fn system_status_json() -> Value {
    json!({
        "daemonVersion": "0.1.60", "protocol": 9, "pid": 4242, "profile": "prod",
        "runtime": "real", "startedAt": AT, "recoveredFromCrash": false, "instances": 2,
        "running": 1, "sessions": 3, "dataDir": "/Users/me-SECRET/Library/Claude Manager",
        "logDir": "/Users/me-SECRET/Library/Logs/Claude Manager",
    })
}

pub(super) fn doctor_json() -> Value {
    json!([
        {
            "id": "daemon", "status": "ok", "outcome": "ok",
            "params": {"version": "0.1.60", "protocol": "9", "proxyEngine": "installed"},
        },
        {
            "id": "data_dir", "status": "error", "outcome": "insecure",
            "params": {"path": "/Users/me-SECRET/Library", "mode": "755"},
            "fix": "chmod 700 /Users/me-SECRET/Library",
        },
        {
            "id": "shortcuts", "status": "warning", "outcome": "conflict",
            "params": {"dir": "/Users/me-SECRET/.local/bin", "commands": "claude1"},
        },
    ])
}

pub(super) fn disk_usage_json() -> Value {
    json!({
        "linuxImages": 1, "downloads": 2, "logs": 3, "trash": 4, "conversations": 5,
        "other": 6, "accounts": [], "isPartial": false,
    })
}

pub(super) fn agents_json() -> Value {
    json!([
        {"kind": "codex", "program": "/Users/me-SECRET/.local/bin/codex", "version": "1.2.0"},
        {"kind": "gemini", "program": r"C:\Users\me-SECRET\bin\gemini.exe"},
    ])
}

fn page(id: &str, title: &str, enabled: bool, status: &str) -> Value {
    json!({
        "id": id, "url": format!("https://example.com/{id}"), "title": title,
        "enabled": enabled, "locked": false, "status": status, "expiresAt": null,
        "createdAt": AT, "updatedAt": AT, "bytes": 10, "files": 1, "account": "Work",
    })
}

pub(super) fn share_pages_json() -> Value {
    json!({
        "pages": [
            page("p1", "Shared", true, "active"),
            page("p2", "Off-SECRET", false, "disabled"),
            page("p3", "Ended-SECRET", true, "expired"),
        ],
        "usage": {"pages": 3, "bytes": 30, "quotaBytes": 50_000_000, "maxPages": 100},
    })
}

/// An account whose Claude starts with the launch options `options`.
pub(super) fn view_with_options(id: InstanceId, options: &[&str]) -> Value {
    let mut view = view_json(id);
    view["instance"]["claudeOptions"] = json!(options);
    view
}

pub(super) const SESSION: &str = "0b9a6f2e-5f3c-4c1e-9d2a-7f00c0ffee00";
pub(super) const PARENT: &str = "1c8b5e3d-6a4b-4d2f-8e3b-8a11d1ffee11";
pub(super) const PROJECT: &str = "/Users/me/app";

fn conversation(session: &str) -> Value {
    json!({
        "session": session, "project": PROJECT, "cwd": PROJECT, "isTitleCustom": false,
        "isPasteOnly": false, "updatedAt": AT, "isOpen": false,
    })
}

pub(super) fn index_json(id: InstanceId) -> Value {
    json!({
        "instance": id, "source": "live",
        "projects": [{"path": PROJECT, "isLinuxOnly": false, "updatedAt": AT, "conversations": 2}],
        "conversations": [conversation(SESSION), conversation(PARENT)],
        "isArranged": false, "isPartial": false, "readAt": AT,
    })
}

/// Pages that end at `expires_at`, `null` for never.
pub(super) fn pages_ending(expires_at: Value) -> Value {
    let mut pages = share_pages_json();
    pages["pages"][0]["expiresAt"] = expires_at;
    pages
}
