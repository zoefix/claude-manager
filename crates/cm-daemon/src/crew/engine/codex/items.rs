//! The app server's items as transcript items: turned into what `codex exec --json` prints for
//! the same thing, which `team::live::codex` reads.

use cm_proto::{TeamJobItem, TeamTodo, TeamTodoStatus};
use serde_json::{Value, json};

use crate::team::live::bound;
use crate::team::live::claude::{field, id_of};
use crate::team::live::codex;

const MAX_TODOS: usize = 100;

#[derive(Debug, Default)]
pub(super) struct Items {
    reader: codex::Items,
}

impl Items {
    /// An item that began (`item/started`) or ended (`item/completed`).
    pub(super) fn read(&mut self, item: &Value, is_done: bool) -> Vec<TeamJobItem> {
        match field(item, "type") {
            Some("collabAgentToolCall") => return helper(item, is_done),
            Some("contextCompaction") if is_done => {
                return vec![TeamJobItem::Notice {
                    text: "Codex made its context shorter.".into(),
                    is_error: false,
                }];
            }
            _ => {}
        }
        let Some(item) = as_exec(item) else {
            return Vec::new();
        };
        let kind = if is_done {
            "item.completed"
        } else {
            "item.started"
        };
        self.reader.read(&json!({"type": kind, "item": item}))
    }
}

/// An app server's item as `codex exec --json` prints it.
fn as_exec(item: &Value) -> Option<Value> {
    let id = item.get("id").cloned().unwrap_or(Value::Null);
    let get = |key: &str| item.get(key).cloned().unwrap_or(Value::Null);
    let status = match field(item, "status") {
        Some("failed" | "declined") => "failed",
        Some("completed") => "completed",
        _ => "in_progress",
    };
    let exec = match field(item, "type")? {
        "agentMessage" => json!({"type": "agent_message", "text": get("text")}),
        "reasoning" => {
            let texts = |key: &str| -> Vec<String> {
                item.get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            };
            let mut said = texts("summary");
            if said.is_empty() {
                said = texts("content");
            }
            json!({"type": "reasoning", "text": said.join("\n\n")})
        }
        "commandExecution" => json!({
            "type": "command_execution",
            "command": get("command"),
            "aggregated_output": get("aggregatedOutput"),
            "exit_code": get("exitCode"),
            "status": status,
        }),
        "fileChange" => {
            let changes: Vec<Value> = item
                .get("changes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|change| {
                    let kind = change.get("kind");
                    json!({
                        "path": change.get("path"),
                        "kind": kind.and_then(|kind| kind.get("type")).or(kind),
                    })
                })
                .collect();
            json!({"type": "file_change", "changes": changes, "status": status})
        }
        "mcpToolCall" => json!({
            "type": "mcp_tool_call",
            "server": get("server"),
            "tool": get("tool"),
            "arguments": get("arguments"),
            "result": get("result"),
            "error": get("error"),
            "status": status,
        }),
        "webSearch" => json!({"type": "web_search", "query": get("query")}),
        _ => return None,
    };
    let mut exec = exec;
    exec["id"] = id;
    Some(exec)
}

/// A helper Codex started itself.
fn helper(item: &Value, is_done: bool) -> Vec<TeamJobItem> {
    let Some(id) = id_of(item.get("id")) else {
        return Vec::new();
    };
    if is_done {
        return vec![TeamJobItem::ToolResult {
            id,
            output: String::new(),
            is_error: field(item, "status") == Some("failed"),
            images: 0,
        }];
    }
    let description = field(item, "prompt").unwrap_or_default();
    // Which collab call it is: only a spawn starts a helper (`crew::run::agents`).
    let tool = field(item, "tool");
    vec![TeamJobItem::Tool {
        id,
        name: "Agent".into(),
        input: bound::value(&json!({ "description": description, "tool": tool })),
        parent: None,
    }]
}

/// `turn/plan/updated`: its task list as it now stands.
pub(super) fn plan(params: &Value) -> Option<TeamJobItem> {
    let items = params
        .get("plan")?
        .as_array()?
        .iter()
        .take(MAX_TODOS)
        .filter_map(|step| {
            Some(TeamTodo {
                content: bound::text(field(step, "step")?, 500),
                status: match field(step, "status") {
                    Some("inProgress") => TeamTodoStatus::InProgress,
                    Some("completed") => TeamTodoStatus::Completed,
                    _ => TeamTodoStatus::Pending,
                },
                active_form: None,
            })
        })
        .collect();
    Some(TeamJobItem::Todos { items })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Codex 0.163.0's app server prints them.
    #[test]
    fn reads_commands_edits_calls_and_words() {
        let mut items = Items::default();
        let command = json!({"type": "commandExecution", "id": "c2", "command": "/bin/zsh -lc 'cargo test'",
            "cwd": "/r", "status": "inProgress", "aggregatedOutput": null, "exitCode": null});
        let began = items.read(&command, false);
        assert!(
            matches!(&began[..], [TeamJobItem::Tool { name, input, .. }]
            if name == "Bash" && input["command"] == "cargo test"),
            "{began:?}"
        );
        let done = json!({"type": "commandExecution", "id": "c2", "command": "/bin/zsh -lc 'cargo test'",
            "status": "completed", "aggregatedOutput": "ok\n", "exitCode": 1});
        assert!(
            matches!(&items.read(&done, true)[..], [TeamJobItem::ToolResult { output, is_error: true, .. }]
            if output == "ok\n")
        );
        let edit = json!({"type": "fileChange", "id": "f1", "status": "completed",
            "changes": [{"path": "/r/a.rs", "kind": {"type": "update", "move_path": null}, "diff": "@@"}]});
        let edited = items.read(&edit, true);
        assert!(
            matches!(&edited[0], TeamJobItem::Tool { name, input, .. }
            if name == "Edit" && input["changes"][0]["kind"] == "update"),
            "{edited:?}"
        );
        let call = json!({"type": "mcpToolCall", "id": "m1", "server": "task", "tool": "report",
            "status": "completed", "arguments": {"a": 1}, "result": {"content": [{"type": "text", "text": "kept"}]}, "error": null});
        let called = items.read(&call, true);
        assert!(
            matches!(&called[0], TeamJobItem::Tool { name, .. } if name == "mcp__task__report")
        );
        assert!(matches!(&called[1], TeamJobItem::ToolResult { output, .. } if output == "kept"));
        let said = json!({"type": "agentMessage", "id": "a1", "text": "Done.", "phase": null, "questions": null});
        assert!(items.read(&said, false).is_empty());
        assert!(
            matches!(&items.read(&said, true)[..], [TeamJobItem::Text { text, .. }] if text == "Done.")
        );
        assert!(
            items
                .read(&json!({"type": "userMessage", "id": "u"}), true)
                .is_empty()
        );
    }

    #[test]
    fn its_plan_is_a_task_list() {
        let Some(TeamJobItem::Todos { items }) = plan(
            &json!({"plan": [{"step": "Read", "status": "completed"}, {"step": "Fix", "status": "inProgress"}]}),
        ) else {
            panic!("todos");
        };
        assert_eq!(items[0].status, TeamTodoStatus::Completed);
        assert_eq!(items[1].status, TeamTodoStatus::InProgress);
    }
}
