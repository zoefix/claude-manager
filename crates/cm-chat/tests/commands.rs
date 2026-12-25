//! Every command the view sends the bridge, written as `JSON.stringify` wrote it.

use std::collections::BTreeMap;

use cm_chat::wire::{BridgeCommand, CopyMode, Decision, FillMode, View, encode_source};
use pretty_assertions::assert_eq;
use secrecy::SecretString;
use serde_json::{Map, Value, json};

fn line(command: &BridgeCommand) -> Value {
    let text = command.encode().expect("encodes");
    assert!(
        text.ends_with('\n') && !text[..text.len() - 1].contains('\n'),
        "one line: {text}"
    );
    serde_json::from_str(&text).expect("valid JSON")
}

fn id() -> String {
    "m-1".to_owned()
}

#[test]
fn writes_init_with_its_token_and_keeps_the_token_out_of_debug() {
    let init = BridgeCommand::Init {
        token: SecretString::from("0123456789abcdef"),
        session: "a".repeat(32),
        files: BTreeMap::from([("plugin.json".to_owned(), "{}".to_owned())]),
        claim: Some("33333333-2222-4333-8444-555555555555".to_owned()),
        account_plugins: Vec::new(),
    };
    assert_eq!(
        line(&init),
        json!({
            "type": "init",
            "token": "0123456789abcdef",
            "session": "a".repeat(32),
            "files": { "plugin.json": "{}" },
            "claim": "33333333-2222-4333-8444-555555555555",
        })
    );
    assert!(!format!("{init:?}").contains("0123456789abcdef"));
}

#[test]
fn writes_init_with_the_files_of_account_plugins() {
    let init = BridgeCommand::Init {
        token: SecretString::from("0123456789abcdef"),
        session: "a".repeat(32),
        files: BTreeMap::new(),
        claim: None,
        account_plugins: vec![BTreeMap::from([(
            "commands/coach.md".to_owned(),
            "Coach.\n".to_owned(),
        )])],
    };
    assert_eq!(
        line(&init)["accountPlugins"],
        json!([{ "commands/coach.md": "Coach.\n" }])
    );
}

#[test]
fn writes_the_program_as_one_json_string() {
    let source = "import sys\nprint(\"hi\")\n";
    let written = encode_source(source).expect("encodes");
    assert_eq!(written, "\"import sys\\nprint(\\\"hi\\\")\\n\"\n");
}

#[test]
fn writes_every_command_in_the_shape_the_bridge_reads() {
    let answers = Map::from_iter([("Which database?".to_owned(), json!("Postgres, Redis"))]);
    let cases = [
        (
            BridgeCommand::SessionAgents {
                agents: vec!["claude".to_owned(), "codex".to_owned()],
                about: "This account has Claude and Codex.".to_owned(),
            },
            json!({ "type": "session_agents", "agents": ["claude", "codex"],
                "about": "This account has Claude and Codex." }),
        ),
        (
            BridgeCommand::View {
                view: View::Terminal,
            },
            json!({ "type": "view", "view": "terminal" }),
        ),
        (
            BridgeCommand::Abort { note: None },
            json!({ "type": "abort" }),
        ),
        (
            BridgeCommand::Abort {
                note: Some("Answer first.".to_owned()),
            },
            json!({ "type": "abort", "note": "Answer first." }),
        ),
        (
            BridgeCommand::Answer {
                id: "7".to_owned(),
                decision: Decision::AllowSession,
                answers: None,
                message: None,
                suggestion: None,
                label: None,
            },
            json!({ "type": "answer", "id": "7", "decision": "allow_session" }),
        ),
        (
            BridgeCommand::Answer {
                id: "8".to_owned(),
                decision: Decision::Allow,
                answers: Some(answers),
                message: Some("why".to_owned()),
                suggestion: Some(1),
                label: Some("Postgres, Redis".to_owned()),
            },
            json!({ "type": "answer", "id": "8", "decision": "allow", "answers": { "Which database?": "Postgres, Redis" }, "message": "why", "suggestion": 1, "label": "Postgres, Redis" }),
        ),
        (
            BridgeCommand::SwitchEffort {
                request_id: id(),
                level: "high".to_owned(),
            },
            json!({ "type": "switch_effort", "requestId": "m-1", "level": "high" }),
        ),
        (
            BridgeCommand::SwitchModel {
                request_id: id(),
                model: "opus".to_owned(),
            },
            json!({ "type": "switch_model", "requestId": "m-1", "model": "opus" }),
        ),
        (
            BridgeCommand::SetUltracode { is_on: true },
            json!({ "type": "set_ultracode", "isOn": true }),
        ),
        (BridgeCommand::Usage, json!({ "type": "usage" })),
        (BridgeCommand::Context, json!({ "type": "context" })),
        (
            BridgeCommand::ListCommands,
            json!({ "type": "list_commands" }),
        ),
        (BridgeCommand::ListModels, json!({ "type": "list_models" })),
        (
            BridgeCommand::ListSessions { request_id: id() },
            json!({ "type": "list_sessions", "requestId": "m-1" }),
        ),
        (
            BridgeCommand::ReadSession {
                request_id: id(),
                id: "s".to_owned(),
            },
            json!({ "type": "read_session", "requestId": "m-1", "id": "s" }),
        ),
        (
            BridgeCommand::ReadTitle {
                request_id: id(),
                id: "s".to_owned(),
            },
            json!({ "type": "read_title", "requestId": "m-1", "id": "s" }),
        ),
        (
            BridgeCommand::ReadImage {
                request_id: id(),
                id: "s".to_owned(),
                reference: "r".to_owned(),
                index: 2,
            },
            json!({ "type": "read_image", "requestId": "m-1", "id": "s", "ref": "r", "index": 2 }),
        ),
        (
            BridgeCommand::ReadTaskOutput {
                task: "t".to_owned(),
            },
            json!({ "type": "read_task_output", "task": "t" }),
        ),
        (
            BridgeCommand::CopySession {
                request_id: id(),
                id: "s".to_owned(),
                at: None,
                mode: CopyMode::All,
            },
            json!({ "type": "copy_session", "requestId": "m-1", "id": "s", "at": null, "mode": "all" }),
        ),
        (
            BridgeCommand::Image {
                id: "i".to_owned(),
                ext: "png".to_owned(),
                data: "iVBO".to_owned(),
            },
            json!({ "type": "image", "id": "i", "ext": "png", "data": "iVBO" }),
        ),
        (
            BridgeCommand::RepoInfo { request_id: id() },
            json!({ "type": "repo_info", "requestId": "m-1" }),
        ),
        (
            BridgeCommand::ListWorktrees {
                request_id: id(),
                detail: true,
            },
            json!({ "type": "list_worktrees", "requestId": "m-1", "detail": true }),
        ),
        (
            BridgeCommand::WorktreeStatus {
                request_id: id(),
                path: "/w".to_owned(),
                detail: false,
            },
            json!({ "type": "worktree_status", "requestId": "m-1", "path": "/w", "detail": false }),
        ),
        (
            BridgeCommand::WorktreeRemove {
                request_id: id(),
                path: "/w".to_owned(),
                force: true,
                wait: false,
            },
            json!({ "type": "worktree_remove", "requestId": "m-1", "path": "/w", "force": true, "wait": false }),
        ),
        (
            BridgeCommand::WorktreeIgnore { request_id: id() },
            json!({ "type": "worktree_ignore", "requestId": "m-1" }),
        ),
        (
            BridgeCommand::WorktreeRelease {
                request_id: id(),
                path: "/w".to_owned(),
                wait: true,
            },
            json!({ "type": "worktree_release", "requestId": "m-1", "path": "/w", "wait": true }),
        ),
        (
            BridgeCommand::ListFiles {
                request_id: id(),
                query: "auth".to_owned(),
                root: None,
                limit: 24,
            },
            json!({ "type": "list_files", "requestId": "m-1", "query": "auth", "limit": 24 }),
        ),
        (
            BridgeCommand::NotesFolder {
                request_id: id(),
                group: "g".to_owned(),
            },
            json!({ "type": "notes_folder", "requestId": "m-1", "group": "g" }),
        ),
        (
            BridgeCommand::NotesMember {
                group: "g".to_owned(),
                session: "s".to_owned(),
            },
            json!({ "type": "notes_member", "group": "g", "session": "s" }),
        ),
        (
            BridgeCommand::FillPrompt {
                request_id: id(),
                text: "line 1\nline 2".to_owned(),
                mode: FillMode::Replace,
                over: None,
            },
            json!({ "type": "fill_prompt", "requestId": "m-1", "text": "line 1\nline 2", "mode": "replace" }),
        ),
        (
            BridgeCommand::StopTask {
                request_id: id(),
                task: "bash_1".to_owned(),
            },
            json!({ "type": "stop_task", "requestId": "m-1", "task": "bash_1" }),
        ),
        (
            BridgeCommand::SetFast {
                request_id: id(),
                is_on: false,
            },
            json!({ "type": "set_fast", "requestId": "m-1", "isOn": false }),
        ),
        (
            BridgeCommand::SetOutputStyle {
                request_id: id(),
                name: "Concise".to_owned(),
            },
            json!({ "type": "set_output_style", "requestId": "m-1", "name": "Concise" }),
        ),
        (BridgeCommand::ReadModes, json!({ "type": "read_modes" })),
        (BridgeCommand::ReadMcp, json!({ "type": "read_mcp" })),
        (
            BridgeCommand::ReconnectMcp {
                request_id: id(),
                server: "all".to_owned(),
            },
            json!({ "type": "reconnect_mcp", "requestId": "m-1", "server": "all" }),
        ),
    ];
    for (command, expected) in cases {
        assert_eq!(line(&command), expected);
    }
    let root = BridgeCommand::ListFiles {
        request_id: id(),
        query: String::new(),
        root: Some("/w".to_owned()),
        limit: 1,
    };
    assert_eq!(line(&root)["root"], "/w");
    let before = BridgeCommand::CopySession {
        request_id: id(),
        id: "s".to_owned(),
        at: Some("p".to_owned()),
        mode: CopyMode::Before,
    };
    assert_eq!(line(&before)["mode"], "before");
    let append = BridgeCommand::FillPrompt {
        request_id: id(),
        text: "x".to_owned(),
        mode: FillMode::Append,
        over: None,
    };
    assert_eq!(line(&append)["mode"], "append");
    for (decision, word) in [
        (Decision::Allow, "allow"),
        (Decision::Deny, "deny"),
        (Decision::Terminal, "terminal"),
    ] {
        let answer = BridgeCommand::Answer {
            id: "1".to_owned(),
            decision,
            answers: None,
            message: None,
            suggestion: None,
            label: None,
        };
        assert_eq!(line(&answer)["decision"], word);
    }
    assert_eq!(
        line(&BridgeCommand::View { view: View::Chat })["view"],
        "chat"
    );
}
