//! Tool calls, turns, notices and endings into contract items, where the event alone decides.

mod common;

use cm_chat::translate::{self, started_call, tool_category};
use cm_chat::wire::BridgeEvent;
use cm_chat_proto::{
    AttentionReason, CardState, ChatEndReason, ChatEventBody, ChatNeed, FileChange, ItemBody,
    ToolCategory, ToolDetail, ToolState, TurnEndReason, TurnTokens, limits, notice,
};
use common::message;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn event(raw: Value) -> BridgeEvent {
    common::bridge_event(raw)
}

#[test]
fn starts_and_ends_a_main_loop_call() {
    let start = event(
        json!({ "kind": "tool_start", "id": "c1", "tool": "Edit", "input": { "file_path": "/w/src/auth.rs", "old_string": "x".repeat(20_000) } }),
    );
    let mut call = started_call(&start).expect("a main-loop call");
    assert_eq!(
        (call.category, call.state, call.group.as_str()),
        (ToolCategory::Edit, ToolState::Running, "c1")
    );
    assert_eq!(call.target.as_deref(), Some("auth.rs"));
    let kept = call
        .input
        .as_ref()
        .and_then(|input| input["old_string"].as_str())
        .map(str::len);
    assert_eq!(kept, Some(limits::MAX_TOOL_STRING_BYTES));
    let subagent =
        event(json!({ "kind": "tool_start", "id": "c2", "tool": "Read", "agent": "a1" }));
    assert_eq!(started_call(&subagent), None);

    let end = event(json!({
        "kind": "tool_end", "id": "c1", "text": "y".repeat(20_000),
        "detail": { "kind": "patch", "path": "/w/src/auth.rs", "created": true, "hunks": [
            { "oldStart": 1, "oldLines": 2, "newStart": 1, "newLines": 3, "lines": [" a", "-b", "+c", "+d"] },
        ] },
    }));
    let outcome = translate::ended_call(&end).expect("a main-loop end");
    assert_eq!(
        outcome.file_change,
        Some(FileChange {
            path: "/w/src/auth.rs".to_owned(),
            added: 2,
            removed: 1,
            is_created: true
        })
    );
    assert_eq!(outcome.output_total, Some(20_000));
    outcome.apply_to(&mut call);
    assert_eq!(call.state, ToolState::Done);
    assert!(
        call.output
            .as_ref()
            .is_some_and(|output| output.len() <= limits::MAX_TOOL_OUTPUT_BYTES)
    );
    assert!(matches!(
        call.detail,
        Some(ToolDetail::Patch {
            is_new_file: true,
            ..
        })
    ));

    let refused = event(
        json!({ "kind": "tool_end", "id": "c3", "isError": true, "text": "Edit of /x is in a different worktree" }),
    );
    let refused = translate::ended_call(&refused).expect("an end");
    assert!(refused.is_blocked && refused.state == ToolState::Error);
    assert_eq!(
        translate::ended_call(&event(
            json!({ "kind": "tool_end", "id": "c4", "agent": "a1" })
        )),
        None
    );
}

#[test]
fn names_each_tools_category_and_target() {
    for (tool, category) in [
        ("Bash", ToolCategory::Command),
        ("Read", ToolCategory::Read),
        ("Write", ToolCategory::Create),
        ("MultiEdit", ToolCategory::Edit),
        ("Glob", ToolCategory::Search),
        ("WebSearch", ToolCategory::Web),
        ("Task", ToolCategory::Agent),
        ("mcp__github__search", ToolCategory::Other),
    ] {
        assert_eq!(tool_category(tool), category, "{tool}");
    }
    let host = translate::tool_target(&json!({ "url": "https://user@docs.rs:443/serde?x" }))
        .expect("a target");
    assert_eq!(host.short, "docs.rs:443");
    assert_eq!(translate::tool_target(&json!({ "other": 1 })), None);
}

#[test]
fn ends_a_turn_with_its_numbers_and_says_what_becomes_of_what_it_left_open() {
    let stopped = translate::turn_ended(&event(
        json!({ "kind": "turn_end", "turn": "t", "reason": "aborted", "durationMs": 5000 }),
    ))
    .expect("an end");
    assert_eq!(stopped.reason, TurnEndReason::Stopped);
    assert_eq!(
        stopped.notice,
        Some(ItemBody::Notice {
            code: notice::TURN_STOPPED.to_owned(),
            params: Default::default()
        })
    );
    assert_eq!(
        (stopped.open_calls, stopped.open_cards),
        (ToolState::Stopped, CardState::Cancelled)
    );
    let failed = translate::turn_ended(&event(json!({
        "kind": "turn_end", "turn": "t", "reason": "error", "detail": "overloaded",
        "usage": { "input": 1, "output": 2, "cacheRead": 3, "cacheWrite": 4 },
    })))
    .expect("an end");
    let Some(ItemBody::Notice { code, params }) = failed.notice else {
        panic!("a notice")
    };
    assert_eq!(
        (
            code.as_str(),
            params.get(notice::DETAIL).map(String::as_str)
        ),
        (notice::TURN_ERROR, Some("overloaded"))
    );
    assert_eq!(failed.open_calls, ToolState::Error);
    assert_eq!(
        failed.end,
        ItemBody::TurnEnd {
            reason: TurnEndReason::Error,
            files: Vec::new(),
            duration_ms: None,
            tokens: Some(TurnTokens {
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4
            }),
            cost_usd: None,
        }
    );
    let done = translate::turn_ended(&event(
        json!({ "kind": "turn_end", "turn": "t", "reason": "answer" }),
    ))
    .expect("an end");
    assert_eq!((done.reason, done.notice), (TurnEndReason::Done, None));
}

#[test]
fn turns_notices_commands_attention_and_failure_into_contract_values() {
    let submit = translate::notice_of(&event(
        json!({ "kind": "notice", "code": "submit_failed", "detail": "no box" }),
    ));
    assert!(matches!(submit, Some(ItemBody::Notice { code, .. }) if code == notice::SUBMIT_FAILED));
    assert_eq!(
        translate::notice_of(&event(
            json!({ "kind": "notice", "code": "made_up", "detail": "" })
        )),
        None
    );
    let lost = translate::notice_of(&event(json!({ "kind": "gap", "lost": 3 })));
    assert!(
        matches!(lost, Some(ItemBody::Notice { params, .. }) if params.get(notice::LOST).map(String::as_str) == Some("3"))
    );

    let cost = translate::command_item(&event(
        json!({ "kind": "command_output", "name": "cost", "text": "$1" }),
    ));
    assert_eq!(
        cost,
        Some(ItemBody::Command {
            name: "cost".to_owned(),
            text: "$1".to_owned()
        })
    );
    for name in ["clear", "model", "effort"] {
        assert_eq!(
            translate::command_item(&event(json!({ "kind": "command_output", "name": name }))),
            None
        );
    }
    assert_eq!(
        translate::attention_need(&event(
            json!({ "kind": "attention", "reason": "elicitation" })
        )),
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Elicitation,
            is_expired: false,
            prompt: None,
        })
    );
    assert_eq!(
        translate::ending_of(&message(json!({ "type": "failed", "reason": "x" }))),
        Some(ChatEventBody::Ended {
            reason: ChatEndReason::Failed
        })
    );
    assert_eq!(
        translate::block_item_id(&event(
            json!({ "kind": "thinking", "turn": "t1", "block": "0.1", "text": "x" })
        ))
        .as_deref(),
        Some("think-t1-0.1")
    );
    let user = translate::user_body("[Image #1] look", Vec::new(), true);
    assert_eq!(
        user,
        ItemBody::User {
            text: "[Image #1] look".to_owned(),
            text_total: None,
            images: Vec::new(),
            from_queue: true,
            is_automatic: false,
            is_report: false,
            reference: None,
        }
    );
}
