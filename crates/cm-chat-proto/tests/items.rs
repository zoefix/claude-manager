//! The wire shape of every item body and the tool types, pinned to JSON.

mod common;

use std::collections::BTreeMap;

use cm_chat_proto::{
    ChatImage, ChatItem, FileChange, ImageType, ItemBody, PatchHunk, Source, TaskEnd, ToolCall,
    ToolCategory, ToolDetail, ToolState, TurnEndReason, TurnTokens, WorktreeChange, notice,
};
use common::{AT, at, pins};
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

fn image() -> ChatImage {
    ChatImage {
        id: "img-1".to_owned(),
        media_type: ImageType::Png,
        bytes: 2048,
        thumbnail: Some("iVBORw0K".to_owned()),
    }
}

#[test]
fn pins_messages_and_their_text_totals() {
    pins(
        &item(ItemBody::User {
            text: "run the tests".to_owned(),
            text_total: Some(70_000),
            images: vec![image()],
            from_queue: true,
            is_automatic: false,
            is_report: false,
            reference: None,
        }),
        item_json(json!({
            "kind": "user",
            "text": "run the tests",
            "textTotal": 70000,
            "images": [{ "id": "img-1", "mediaType": "image/png", "bytes": 2048, "thumbnail": "iVBORw0K" }],
            "fromQueue": true,
        })),
    );
    pins(
        &item(ItemBody::Assistant {
            text: "Done.".to_owned(),
            text_total: None,
            is_streaming: true,
        }),
        item_json(json!({ "kind": "assistant", "text": "Done.", "isStreaming": true })),
    );
    pins(
        &item(ItemBody::Thinking {
            text: "hmm".to_owned(),
            text_total: Some(20_000),
            is_streaming: false,
            ended_at: None,
        }),
        item_json(
            json!({ "kind": "thinking", "text": "hmm", "textTotal": 20000, "isStreaming": false }),
        ),
    );
}

#[test]
fn pins_the_fallback_beside_the_body() {
    let mut row = item(ItemBody::Command {
        name: "cost".to_owned(),
        text: "$0.42".to_owned(),
    });
    row.fallback = Some("/cost: $0.42".to_owned());
    pins(
        &row,
        json!({
            "id": "item-1",
            "order": 7,
            "at": AT,
            "fallback": "/cost: $0.42",
            "body": { "kind": "command", "name": "cost", "text": "$0.42" },
        }),
    );
}

#[test]
fn pins_notices_turn_ends_worktrees_and_task_results() {
    let params = BTreeMap::from([(notice::DETAIL.to_owned(), "overloaded".to_owned())]);
    pins(
        &item(ItemBody::Notice {
            code: notice::TURN_ERROR.to_owned(),
            params,
        }),
        item_json(
            json!({ "kind": "notice", "code": "turn_error", "params": { "detail": "overloaded" } }),
        ),
    );
    pins(
        &item(ItemBody::TurnEnd {
            reason: TurnEndReason::Done,
            files: vec![FileChange {
                path: "src/auth.rs".to_owned(),
                added: 12,
                removed: 3,
                is_created: false,
            }],
            duration_ms: Some(72_000),
            tokens: Some(TurnTokens {
                input: 1200,
                output: 8400,
                cache_read: 51_000,
                cache_write: 3100,
            }),
            cost_usd: None,
        }),
        item_json(json!({
            "kind": "turnEnd",
            "reason": "done",
            "files": [{ "path": "src/auth.rs", "added": 12, "removed": 3, "isCreated": false }],
            "durationMs": 72000,
            "tokens": { "input": 1200, "output": 8400, "cacheRead": 51000, "cacheWrite": 3100 },
        })),
    );
    pins(
        &item(ItemBody::Worktree {
            change: WorktreeChange::Entered,
            name: "auth".to_owned(),
            branch: Some("worktree-auth".to_owned()),
            base: None,
            default_branch: None,
        }),
        item_json(
            json!({ "kind": "worktree", "change": "entered", "name": "auth", "branch": "worktree-auth" }),
        ),
    );
    pins(
        &item(ItemBody::TaskResult {
            task: "bash_7".to_owned(),
            title: "pnpm test".to_owned(),
            state: TaskEnd::Failed,
            summary: "2 failed".to_owned(),
        }),
        item_json(json!({
            "kind": "taskResult", "task": "bash_7", "title": "pnpm test", "state": "failed", "summary": "2 failed",
        })),
    );
}

fn call(detail: Option<ToolDetail>) -> ToolCall {
    ToolCall {
        call: "toolu_1".to_owned(),
        name: "Edit".to_owned(),
        category: ToolCategory::Edit,
        group: "toolu_1".to_owned(),
        target: Some("auth.rs".to_owned()),
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: Some(FileChange {
            path: "/w/src/auth.rs".to_owned(),
            added: 2,
            removed: 1,
            is_created: false,
        }),
        input: Some(json!({ "file_path": "/w/src/auth.rs" })),
        output: Some("ok".to_owned()),
        output_total: Some(40_000),
        detail,
        ended_at: None,
        crew: None,
    }
}

fn call_json(detail: Value) -> Value {
    let mut body = json!({
        "kind": "tool",
        "call": "toolu_1",
        "name": "Edit",
        "category": "edit",
        "group": "toolu_1",
        "target": "auth.rs",
        "state": "done",
        "isBlocked": false,
        "fileChange": { "path": "/w/src/auth.rs", "added": 2, "removed": 1, "isCreated": false },
        "input": { "file_path": "/w/src/auth.rs" },
        "output": "ok",
        "outputTotal": 40000,
    });
    if !detail.is_null() {
        body["detail"] = detail;
    }
    item_json(body)
}

#[test]
fn pins_a_tool_call_with_each_detail() {
    pins(
        &item(ItemBody::Tool(Box::new(call(None)))),
        call_json(Value::Null),
    );
    let details = [
        (
            ToolDetail::Bash {
                stdout: "out".to_owned(),
                stderr: "err".to_owned(),
                is_interrupted: true,
                note: "cut".to_owned(),
                cut_chars: 10,
            },
            json!({ "kind": "bash", "stdout": "out", "stderr": "err", "isInterrupted": true, "note": "cut", "cutChars": 10 }),
        ),
        (
            ToolDetail::Patch {
                path: "/w/a.rs".to_owned(),
                hunks: vec![PatchHunk {
                    old_start: 1,
                    old_lines: 2,
                    new_start: 1,
                    new_lines: 3,
                    lines: vec![" a".to_owned(), "+b".to_owned()],
                }],
                is_new_file: false,
                cut_lines: 0,
            },
            json!({
                "kind": "patch", "path": "/w/a.rs", "isNewFile": false, "cutLines": 0,
                "hunks": [{ "oldStart": 1, "oldLines": 2, "newStart": 1, "newLines": 3, "lines": [" a", "+b"] }],
            }),
        ),
        (
            ToolDetail::Sources {
                query: "serde".to_owned(),
                sources: vec![Source {
                    title: "Docs".to_owned(),
                    url: "https://serde.rs/".to_owned(),
                }],
            },
            json!({ "kind": "sources", "query": "serde", "sources": [{ "title": "Docs", "url": "https://serde.rs/" }] }),
        ),
        (
            ToolDetail::Fetch {
                url: "https://example.com/".to_owned(),
                code: Some(200),
                bytes: Some(10),
            },
            json!({ "kind": "fetch", "url": "https://example.com/", "code": 200, "bytes": 10 }),
        ),
        (
            ToolDetail::Image {
                media_type: ImageType::Webp,
                data: None,
                bytes: Some(5),
            },
            json!({ "kind": "image", "mediaType": "image/webp", "bytes": 5 }),
        ),
        (
            ToolDetail::Agent {
                model: "claude-opus-5-5".to_owned(),
                effort: Some("xhigh".to_owned()),
            },
            json!({ "kind": "agent", "model": "claude-opus-5-5", "effort": "xhigh" }),
        ),
        (
            ToolDetail::Agent {
                model: "claude-haiku-5-5".to_owned(),
                effort: None,
            },
            json!({ "kind": "agent", "model": "claude-haiku-5-5" }),
        ),
    ];
    for (detail, json) in details {
        pins(
            &item(ItemBody::Tool(Box::new(call(Some(detail))))),
            call_json(json),
        );
    }
}

#[test]
fn pins_every_word_of_the_small_enums() {
    for (category, text) in [
        (ToolCategory::Read, "read"),
        (ToolCategory::Edit, "edit"),
        (ToolCategory::Create, "create"),
        (ToolCategory::Command, "command"),
        (ToolCategory::Search, "search"),
        (ToolCategory::Web, "web"),
        (ToolCategory::Agent, "agent"),
        (ToolCategory::Other, "other"),
    ] {
        pins(&category, json!(text));
    }
    for (state, text) in [
        (ToolState::Running, "running"),
        (ToolState::Done, "done"),
        (ToolState::Error, "error"),
        (ToolState::Stopped, "stopped"),
    ] {
        pins(&state, json!(text));
    }
    for (reason, text) in [
        (TurnEndReason::Done, "done"),
        (TurnEndReason::Error, "error"),
        (TurnEndReason::Stopped, "stopped"),
    ] {
        pins(&reason, json!(text));
    }
    for (change, text) in [
        (WorktreeChange::Created, "created"),
        (WorktreeChange::Opened, "opened"),
        (WorktreeChange::Entered, "entered"),
        (WorktreeChange::Left, "left"),
    ] {
        pins(&change, json!(text));
    }
    for (end, text) in [
        (TaskEnd::Done, "done"),
        (TaskEnd::Failed, "failed"),
        (TaskEnd::Stopped, "stopped"),
    ] {
        pins(&end, json!(text));
    }
    for (kind, text) in [
        (ImageType::Png, "image/png"),
        (ImageType::Jpeg, "image/jpeg"),
        (ImageType::Gif, "image/gif"),
        (ImageType::Webp, "image/webp"),
    ] {
        pins(&kind, json!(text));
    }
}
