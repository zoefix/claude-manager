"""A made-up release and a made-up app for the tests."""

import copy

import protocol


def text(**more):
    return {"type": "string", **more}


def ref(name):
    return {"$ref": f"#/definitions/v2/{name}"}


def fields(needed, **properties):
    return {"type": "object", "properties": properties, "required": needed}


def kind(name, needed=(), **properties):
    return fields(["type", *needed], type=text(enum=[name]), **properties)


def method(name, said):
    return fields(["method"], method=text(enum=[name]), params=said)


SCHEMA = {
    "definitions": {
        "ClientRequest": {"oneOf": [
            method("thread/start", ref("ThreadStartParams")),
            method("account/logout", {"type": "null"}),
            method("thread/goal/set", ref("ThreadGoalSetParams")),
        ]},
        "ClientNotification": {"oneOf": [method("initialized", {"type": "null"})]},
        "ServerRequest": {"oneOf": [method("item/tool/call", {"$ref": "#/definitions/ToolCallParams"})]},
        "ServerNotification": {"oneOf": [method("turn/completed", ref("TurnCompletedNotification"))]},
        "JSONRPCMessage": text(),
        "ToolCallParams": fields(["tool"], tool=text()),
        "ToolCallResponse": fields(["success"], success={"type": "boolean"}),
        "v2": {
            "ThreadStartParams": fields([], cwd={"type": ["string", "null"]}, personality=text()),
            "ThreadStartResponse": fields(["threadId"], threadId=text()),
            "ThreadGoalSetParams": fields(["goal"], goal=text()),
            "ThreadGoalSetResponse": fields([]),
            "LogoutAccountResponse": fields([]),
            "TurnCompletedNotification": fields(["turn"], turn=ref("Turn")),
            "Turn": fields(
                ["items", "status"],
                items={"type": "array", "items": ref("ThreadItem")},
                status=ref("TurnStatus"),
                completedAt={"type": ["integer", "null"]},
                usage=ref("Usage"),
            ),
            "TurnStatus": text(enum=["completed", "failed", "inProgress"]),
            "Usage": fields([], total={"type": "integer"}),
            "ThreadItem": {"oneOf": [
                kind("agentMessage", ["text"], text=text()),
                kind("imageView", ["path"], path=text()),
            ]},
        },
    },
}
SETTINGS = {
    "definitions": {
        "Server": fields([], command=text(), url=text()),
        "Profile": fields([], features=fields([], quiet={"type": "boolean"})),
    },
    "properties": {
        "mcp_servers": {"type": "object", "additionalProperties": {"$ref": "#/definitions/Server"}},
        "model": text(),
    },
}
HELPS = {
    "codex": """Codex CLI

Usage: codex [OPTIONS] [PROMPT]

Commands:
  exec        Run without anybody [aliases: e]
  app-server  Run the server
  help        Print this message

Options:
  -C, --cd <DIR>
          Work in this folder
      --no-daemon
          Run without the server
""",
    "codex app-server": "Options:\n      --listen <URL>\n          Where\n",
}
FEATURES = "WARNING: none of this\nquiet   under development  false\nloud    stable             true\n"

APP = {
    "crates/cm-chat/src/codex/wire.rs": '''
//! Never says "personality", nor imageView.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    completed_at: Option<i64>,
    items: Vec<Value>,
    status: Status,
}
enum Status {
    Completed,
    InProgress,
}
const START: &str = "thread/start";
fn heard(method: &str, params: &Value) {
    match method {
        "turn/completed" => turn(params.pointer("/turn/id")),
        "item/tool/call" => answer(json!({ "success": true })),
        _ => {}
    }
    let _ = (params["threadId"], json!({ "cwd": "/" }), "agentMessage", "text");
    let is_gone = why.contains("no rollout found for {id}"); // "or so they say"
}
#[cfg(test)]
mod tests {
    const GOAL: &str = "thread/goal/set";
}
''',
    "crates/cm-chat/src/codex/wire_tests.rs": 'const GOAL: &str = "thread/goal/set";\n',
    "crates/cm-daemon/src/team/quota.rs": 'const LOGOUT: &str = "account/logout";\n',
    "crates/cm-daemon/src/team/other.rs": 'const TOTAL: &str = "usage";\n',
    "crates/cm-instance/src/codex/settings.rs":
        'const SERVERS: &str = r#"[mcp_servers.a]\ncommand = "b"\n"#;\n',
    "crates/cm-instance/src/codex/codex-serve":
        "# --cd is not for us, nor is exec\nexec codex app-server --listen unix://\n",
}


def record(version="1.0.0", change=lambda definitions: None):
    schema = copy.deepcopy(SCHEMA)
    change(schema["definitions"])
    return protocol.record(version, schema, SETTINGS, HELPS, FEATURES)


def write_app(repo, files=None):
    for name, content in (files or APP).items():
        path = repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
