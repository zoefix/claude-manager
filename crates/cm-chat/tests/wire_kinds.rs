//! The kinds `protocol.test.ts` leaves to other files: each read as the desktop read it, and
//! refused where it refused it.

mod common;

use common::{assert_equal, assert_matches, event_of, normalize, parse};
use serde_json::{Value, json};

const SESSION: &str = "33333333-2222-4333-8444-555555555555";

#[test]
fn reads_the_top_level_messages() {
    assert_equal(
        parse(&json!({ "type": "failed", "reason": "x".repeat(400) })),
        &json!({ "type": "failed", "reason": "x".repeat(300) }),
    );
    assert_equal(
        parse(&json!({ "type": "failed" })),
        &json!({ "type": "failed", "reason": "" }),
    );
    assert_equal(
        parse(
            &json!({ "type": "permission", "id": "3", "tool": "mcp__cm__start_session", "kind": "session_message", "input": { "m": 1 } }),
        ),
        &json!({ "type": "app_request", "id": "3", "kind": "session_message", "input": { "m": 1 } }),
    );
    assert_equal(
        parse(
            &json!({ "type": "permission", "id": "3", "tool": "mcp__cm__set_session_model", "kind": "session_model", "input": { "model": "opus" } }),
        ),
        &json!({ "type": "app_request", "id": "3", "kind": "session_model", "input": { "model": "opus" } }),
    );
    assert_matches(
        parse(
            &json!({ "type": "permission", "id": "4", "tool": "AskUserQuestion", "kind": "question", "canRemember": 1 }),
        ),
        &json!({ "type": "permission", "kind": "question", "canRemember": false, "suggestions": [] }),
    );
    assert_matches(
        parse(&json!({ "type": "permission", "id": "5", "tool": "Bash", "kind": "other" })),
        &json!({ "kind": "permission" }),
    );
    assert_equal(
        parse(
            &json!({ "type": "image_saved", "id": "i1", "path": "/home/u/.cache/cm/s-1-images/i1.png" }),
        ),
        &json!({ "type": "image_saved", "id": "i1", "path": "/home/u/.cache/cm/s-1-images/i1.png" }),
    );
    for path in ["relative.png", "/a b.png", "/", "/é.png"] {
        assert_eq!(
            parse(&json!({ "type": "image_saved", "id": "i1", "path": path })),
            None,
            "{path}"
        );
    }
    assert_equal(
        parse(&json!({ "type": "image_failed", "id": "i1" })),
        &json!({ "type": "image_failed", "id": "i1", "reason": "" }),
    );
    assert_matches(
        parse(&json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r", "claimed": true })),
        &json!({ "claimed": true }),
    );
    assert_eq!(
        parse(&json!({ "type": "dropped", "bytes": 2_000_000 })),
        None
    );
}

#[test]
fn reads_a_turn_its_text_and_its_steps() {
    assert_equal(
        event_of(&json!({ "kind": "turn_start", "turn": "t1", "session": SESSION })),
        &json!({ "kind": "turn_start", "turn": "t1", "session": SESSION }),
    );
    assert_matches(
        event_of(&json!({ "kind": "turn_start", "turn": "t1", "session": "../x" })),
        &json!({ "session": null }),
    );
    assert_equal(
        event_of(&json!({ "kind": "thinking", "turn": "t1", "block": "0", "text": "hmm" })),
        &json!({ "kind": "thinking", "turn": "t1", "block": "0", "text": "hmm" }),
    );
    assert_equal(
        event_of(&json!({ "kind": "user", "text": "hi", "images": -2 })),
        &json!({ "kind": "user", "text": "hi", "origin": "", "images": 0 }),
    );
    assert_equal(
        event_of(&json!({ "kind": "step", "model": "claude-opus-5-5" })),
        &json!({ "kind": "step", "model": "claude-opus-5-5", "effort": null }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "tool_start", "id": "c1", "tool": "Bash", "input": { "command": "ls" }, "agent": "a1" }),
        ),
        &json!({ "kind": "tool_start", "id": "c1", "tool": "Bash", "input": { "command": "ls" }, "agent": "a1" }),
    );
    assert_equal(
        event_of(&json!({
            "kind": "tool_end",
            "id": "c1",
            "isError": "yes",
            "task": { "id": "bash_1", "name": 3 },
            "worktree": { "path": "/w/.claude/worktrees/a", "branch": "" },
        })),
        &json!({
            "kind": "tool_end",
            "id": "c1",
            "isError": false,
            "text": "",
            "agent": null,
            "task": { "id": "bash_1", "name": "" },
            "worktree": { "path": "/w/.claude/worktrees/a", "branch": null },
        }),
    );
    assert_matches(
        event_of(&json!({ "kind": "tool_end", "id": "c1", "worktree": { "path": "/w/../x" } })),
        &json!({ "worktree": null }),
    );
}

#[test]
fn reads_background_work() {
    assert_equal(
        event_of(
            &json!({ "kind": "agent_start", "agent": "a1", "type": "Explore", "isBackground": true }),
        ),
        &json!({ "kind": "agent_start", "tool": null, "agent": "a1", "description": "", "type": "Explore", "isBackground": true, "parent": null }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "agent_start", "agent": "a2", "type": "Explore", "isBackground": true, "parent": "a1" }),
        ),
        &json!({ "kind": "agent_start", "tool": null, "agent": "a2", "description": "", "type": "Explore", "isBackground": true, "parent": "a1" }),
    );
    assert_equal(
        event_of(&json!({ "kind": "agent_end", "agent": "a1" })),
        &json!({ "kind": "agent_end", "agent": "a1", "reason": "", "answer": "" }),
    );
    assert_eq!(
        event_of(&json!({ "kind": "task_end", "status": "completed" })),
        None
    );
    assert_equal(
        event_of(&json!({ "kind": "task_end", "tool": "c1", "status": "completed" })),
        &json!({ "kind": "task_end", "task": null, "tool": "c1", "status": "completed", "summary": "", "result": "" }),
    );
    assert_equal(
        event_of(&json!({ "kind": "task_output", "task": "bash_1", "text": "x".repeat(70_000) })),
        &json!({ "kind": "task_output", "task": "bash_1", "text": "x".repeat(64 * 1024) }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "task_output", "task": "bash_1", "text": "", "isUnreadable": true }),
        ),
        &json!({ "kind": "task_output", "task": "bash_1", "text": "", "isUnreadable": true }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "tasks_inflight", "tasks": [{ "id": "t", "type": "bash" }, { "type": "x" }] }),
        ),
        &json!({ "kind": "tasks_inflight", "tasks": [{ "id": "t", "type": "bash", "description": "", "command": "", "detail": "" }] }),
    );
    assert_eq!(
        event_of(&json!({ "kind": "tasks_inflight", "tasks": {} })),
        None
    );
    assert_equal(
        event_of(
            &json!({ "kind": "plan", "items": [{ "content": "a", "status": "in_progress" }, { "content": "b", "status": "done" }, { "content": "", "status": "pending" }] }),
        ),
        &json!({ "kind": "plan", "items": [{ "content": "a", "status": "in_progress" }] }),
    );
}

#[test]
fn reads_the_sessions_surroundings() {
    assert_equal(
        event_of(&json!({
            "kind": "usage",
            "context": { "tokens": 10, "window": 200, "percent": 5 },
            "rateLimits": [{ "kind": "five_hour", "percentUsed": 12.5, "resetsAt": "soon" }, { "kind": "" }],
            "cost": { "usd": 0.5 },
        })),
        &json!({
            "kind": "usage",
            "usage": {
                "contextTokens": 10,
                "contextWindow": 200,
                "contextPercent": 5,
                "rateLimits": [{ "kind": "five_hour", "percentUsed": 12.5, "resetsAt": "soon" }],
                "costUsd": 0.5,
            },
        }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "context", "total": 10, "max": 100, "categories": [{ "name": "System", "tokens": 3 }, { "tokens": 1 }] }),
        ),
        &json!({ "kind": "context", "model": "", "total": 10, "max": 100, "percent": 0, "categories": [{ "name": "System", "tokens": 3, "kind": "" }] }),
    );
    assert_eq!(
        event_of(&json!({ "kind": "context", "total": 10, "max": 100 })),
        None
    );
    assert_equal(
        event_of(
            &json!({ "kind": "commands", "list": [{ "name": "review", "description": 3 }, {}] }),
        ),
        &json!({ "kind": "commands", "list": [{ "name": "review", "description": "" }] }),
    );
    assert_equal(
        event_of(&json!({ "kind": "cwd", "cwd": "/w/app" })),
        &json!({ "kind": "cwd", "cwd": "/w/app" }),
    );
    for cwd in [json!("w"), json!("/w/../etc"), json!("/w\n")] {
        assert_eq!(event_of(&json!({ "kind": "cwd", "cwd": cwd })), None);
    }
    assert_equal(
        event_of(
            &json!({ "kind": "agent_worktree", "agent": "a1", "path": "/w/x", "branch": "b\u{0001}" }),
        ),
        &json!({ "kind": "agent_worktree", "agent": "a1", "path": "/w/x", "branch": null }),
    );
    assert_equal(
        event_of(&json!({ "kind": "gap", "lost": 3 })),
        &json!({ "kind": "gap", "lost": 3 }),
    );
    assert_eq!(event_of(&json!({ "kind": "gap", "lost": "3" })), None);
    assert_equal(
        event_of(&json!({ "kind": "notice", "code": "submit_failed", "detail": "no box" })),
        &json!({ "kind": "notice", "code": "submit_failed", "detail": "no box" }),
    );
    assert_equal(
        event_of(&json!({ "kind": "company_announcements", "texts": ["Hi", "Hi", " "] })),
        &json!({ "kind": "company_announcements", "texts": ["Hi"], "isFromOrganization": false }),
    );
    assert_eq!(
        event_of(&json!({ "kind": "company_announcements", "texts": "Hi" })),
        None
    );
}

#[test]
fn reads_mcp_servers_once_each() {
    assert_equal(
        event_of(&json!({
            "kind": "mcp",
            "servers": [
                { "name": "github", "status": "connected", "source": "user", "tools": 12 },
                { "name": "github", "status": "failed" },
                { "name": "db", "status": "failed", "tools": 3, "error": "x".repeat(1200) },
                { "name": "a\nb", "status": "connected" },
                { "name": "c", "status": "sleeping" },
            ],
        })),
        &json!({
            "kind": "mcp",
            "servers": [
                { "name": "github", "status": "connected", "source": "user", "tools": 12, "error": "" },
                { "name": "db", "status": "failed", "source": null, "tools": null, "error": "x".repeat(1000) },
            ],
        }),
    );
    assert_equal(
        event_of(&json!({ "kind": "mcp_reconnect", "requestId": "c-1", "server": "all" })),
        &json!({ "kind": "mcp_reconnect", "requestId": "c-1", "server": "all", "text": "" }),
    );
    assert_eq!(
        event_of(&json!({ "kind": "mcp_reconnect", "requestId": "C", "server": "all" })),
        None
    );
}

#[test]
fn reads_past_sessions() {
    assert_equal(
        parse(&json!({
            "type": "history_list",
            "requestId": "h-1",
            "sessions": [
                { "id": SESSION, "title": "Fix", "updatedAt": 5, "headless": true },
                { "id": "x", "title": "Bad", "updatedAt": 5 },
                { "id": SESSION, "title": "", "updatedAt": 5 },
            ],
        })),
        &json!({
            "type": "history_list",
            "requestId": "h-1",
            "sessions": [
                { "id": SESSION, "title": "Fix", "prompt": "", "updatedAt": 5, "isHeadless": true },
                { "id": SESSION, "title": "", "prompt": "", "updatedAt": 5 },
            ],
            "isPartial": false,
        }),
    );
    assert_equal(
        parse(&json!({
            "type": "history_chunk",
            "requestId": "h-1",
            "items": [
                { "k": "user", "text": "hi", "images": 300, "ref": SESSION },
                {
                    "k": "user", "text": "look", "images": 4, "ref": SESSION,
                    "sizes": [[1600, 1000], null, [0, 5], [3, 4, 5]],
                },
                { "k": "text", "text": "" },
                { "k": "tool", "id": "c", "name": "Bash", "isOpen": true, "agentModel": "opus", "ended": { "status": "done" } },
                { "k": "stopped" },
                { "k": "nope" },
            ],
        })),
        &json!({
            "type": "history_chunk",
            "requestId": "h-1",
            "items": [
                { "k": "user", "text": "hi", "images": 100, "ref": SESSION },
                {
                    "k": "user", "text": "look", "images": 4, "ref": SESSION,
                    "sizes": [[1600, 1000], null, null, null],
                },
                {
                    "k": "tool", "id": "c", "name": "Bash", "isError": false, "output": "", "isOpen": true,
                    "ended": { "status": "done", "summary": "" }, "agentRun": { "model": "opus", "effort": null },
                },
                { "k": "stopped" },
            ],
        }),
    );
    let failed = json!({ "type": "history_failed", "requestId": "h-2" });
    assert_equal(
        parse(&json!({ "type": "history_image_chunk", "requestId": "h-2", "data": 3 })),
        &failed,
    );
    assert_equal(
        parse(
            &json!({ "type": "history_image_end", "requestId": "h-2", "mediaType": "image/svg+xml" }),
        ),
        &failed,
    );
    assert_equal(
        parse(
            &json!({ "type": "history_image_end", "requestId": "h-2", "mediaType": "image/png", "chunks": 2 }),
        ),
        &json!({ "type": "history_image_end", "requestId": "h-2", "chunks": 2, "mediaType": "image/png" }),
    );
    assert_equal(
        parse(
            &json!({ "type": "session_title", "requestId": "h-3", "id": SESSION, "title": "  Fix \n the\tlogin " }),
        ),
        &json!({ "type": "session_title", "requestId": "h-3", "id": SESSION, "title": "Fix the login", "isCustom": false }),
    );
    assert_matches(
        parse(&json!({ "type": "session_title", "requestId": "h-3", "id": SESSION, "title": " " })),
        &json!({ "title": null }),
    );
    assert_equal(
        parse(&json!({ "type": "history_end", "requestId": "h-4" })),
        &json!({ "type": "history_end", "requestId": "h-4", "chunks": 0, "isPartial": false }),
    );
}

/// The page goes by these names (`history/historyParity.test.ts`), which are not all the bridge's.
#[test]
fn passes_past_sessions_on_as_written_down() {
    let written: Value = serde_json::from_str(include_str!("fixtures/past_sessions.json")).unwrap();
    let cases = written["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let passed_on = normalize(case["daemon"].clone());
        assert_eq!(parse(&case["bridge"]), Some(passed_on), "{}", case["name"]);
    }
}

#[test]
fn reads_the_repository_and_its_worktrees() {
    assert_equal(
        parse(
            &json!({ "type": "repo_info", "requestId": "w-1", "state": "ready", "root": "/w", "head": "ABCD1234", "isIgnored": true }),
        ),
        &json!({
            "type": "repo_info", "requestId": "w-1", "state": "ready", "root": "/w", "branch": null,
            "head": "ABCD1234", "defaultBranch": null, "isIgnored": true,
        }),
    );
    assert_eq!(
        parse(&json!({ "type": "repo_info", "requestId": "w-1", "state": "ready" })),
        None
    );
    assert_eq!(
        parse(
            &json!({ "type": "repo_info", "requestId": "w-1", "state": "no_git", "head": "xyz" })
        ),
        None
    );
    let rows: Vec<_> = (0..51).map(|index| json!({ "path": format!("/w/{index}"), "name": format!("n{index}"), "changes": 2.0, "lastActiveAt": 1.9 })).collect();
    let list = parse(&json!({ "type": "worktree_list", "requestId": "w-2", "worktrees": rows }));
    assert_matches(list.clone(), &json!({ "isPartial": true }));
    assert_matches(
        list.and_then(|line| line["worktrees"].get(0).cloned()),
        &json!({ "path": "/w/0", "changes": 2, "lastActiveAt": 1, "session": null, "isBusy": false }),
    );
    // Who keeps it goes unsaid for the app's own, and one kept by nobody known is not listed.
    let kept = |keeper: Value| json!({ "path": "/h/8f5e/w", "name": "8f5e", "keeper": keeper });
    let rows = [Value::Null, json!("codex"), json!("claude"), json!(1)].map(kept);
    let list = parse(&json!({ "type": "worktree_list", "requestId": "w-2", "worktrees": rows }));
    let list = list.unwrap();
    let rows = list["worktrees"].as_array().unwrap();
    let keepers: Vec<_> = rows.iter().map(|row| row.get("keeper")).collect();
    assert_eq!(keepers, [None, Some(&json!("codex"))]);
    assert_equal(
        parse(
            &json!({ "type": "worktree_status", "requestId": "w-3", "path": "/w", "worktree": null }),
        ),
        &json!({ "type": "worktree_status", "requestId": "w-3", "path": "/w", "worktree": null }),
    );
    assert_eq!(
        parse(&json!({ "type": "worktree_status", "requestId": "w-3", "path": "/w" })),
        None
    );
    assert_equal(
        parse(
            &json!({ "type": "worktree_removed", "requestId": "w-4", "ok": false, "reason": "" }),
        ),
        &json!({ "type": "worktree_removed", "requestId": "w-4", "ok": false, "reason": "", "isBranchDeleted": false }),
    );
    assert_eq!(
        parse(
            &json!({ "type": "worktree_removed", "requestId": "w-4", "ok": true, "reason": "maybe" })
        ),
        None
    );
    assert_equal(
        parse(&json!({ "type": "worktree_released", "requestId": "w-5", "ok": "yes" })),
        &json!({ "type": "worktree_released", "requestId": "w-5", "ok": false }),
    );
    assert_eq!(
        parse(&json!({ "type": "worktree_failed", "requestId": "W" })),
        None
    );
}
