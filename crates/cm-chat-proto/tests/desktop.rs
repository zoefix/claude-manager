//! The desktop's extension: its state's wire shape, read leniently, and its commands, parsed
//! strictly and only from a viewer given the desktop's capabilities.

mod common;

use cm_chat_proto::desktop::{
    AppRequestDecision, AppRequestKind, ChatAppRequest, ChatDesktop, ChatDesktopCommand,
    DesktopAction, DesktopAnnouncements, DesktopAttention, DesktopContext, DesktopContextCategory,
    DesktopMcpServer, DesktopMcpSource, DesktopMcpStatus, DesktopModes, DesktopOrg,
    DesktopPlanItem, DesktopPlanStatus, DesktopPluginTier, DesktopRateLimit, DesktopRefresh,
    DesktopRunningTask, DesktopSlashCommand, DesktopTask, DesktopTaskKind, DesktopTaskState,
    DesktopTaskStep, DesktopUltracode, DesktopUltracodeReply, DesktopUsage, DesktopWorktreeBase,
};
use cm_chat_proto::{
    AttentionReason, Capability, RequestError, ToolState, ViewerRequest, limits, parse_request,
};
use common::{AT, at, chat, chat_json, pins};
use serde_json::{Map, Value, json};

fn task() -> DesktopTask {
    DesktopTask {
        id: "toolu_1".to_owned(),
        kind: DesktopTaskKind::Agent,
        title: "Read the auth module".to_owned(),
        detail: "Explore".to_owned(),
        command: String::new(),
        state: DesktopTaskState::Running,
        is_background: true,
        started_at: Some(at()),
        ended_at: None,
        cli_id: Some("a1".to_owned()),
        steps: vec![DesktopTaskStep {
            id: "toolu_2".to_owned(),
            tool: "Read".to_owned(),
            input: Some(json!({ "file_path": "src/auth.rs" })),
            state: ToolState::Done,
            output: "fn login()".to_owned(),
            started_at: at(),
            is_blocked: false,
            is_refused: false,
            ended_at: None,
        }],
        step_count: 1,
        summary: String::new(),
        result: String::new(),
        result_total: None,
        is_handed_back: false,
        model: Some("claude-haiku-5".to_owned()),
        effort: None,
        branch: None,
        parent: None,
        is_stopping: false,
    }
}

fn desktop() -> ChatDesktop {
    ChatDesktop {
        engine: None,
        account_dialog: None,
        lacks_tools: false,
        chat: chat(),
        org: DesktopOrg {
            marketplace: None,
            uses_plugin_dir: true,
            plugin_version: Some("1.4.0".to_owned()),
            tier: Some(DesktopPluginTier::User),
            is_managed: Some(false),
            has_skipped_prompt: false,
        },
        base_ref: Some(DesktopWorktreeBase::Head),
        usage: Some(DesktopUsage {
            context_tokens: Some(52_000.0),
            context_window: Some(200_000.0),
            context_percent: Some(26.0),
            rate_limits: vec![DesktopRateLimit {
                kind: "five_hour".to_owned(),
                percent_used: 12.5,
                resets_at: None,
            }],
            cost_usd: None,
        }),
        context: Some(DesktopContext {
            total: 52_000.0,
            max: 200_000.0,
            percent: 26.0,
            categories: vec![DesktopContextCategory {
                name: "Messages".to_owned(),
                tokens: 40_000.0,
                kind: "messages".to_owned(),
            }],
        }),
        mcp_servers: Some(vec![DesktopMcpServer {
            name: "github".to_owned(),
            status: DesktopMcpStatus::NeedsAuth,
            source: Some(DesktopMcpSource::Claudeai),
            tools: None,
            error: String::new(),
        }]),
        plan: vec![DesktopPlanItem {
            content: "Write the test".to_owned(),
            status: DesktopPlanStatus::InProgress,
        }],
        commands: vec![DesktopSlashCommand {
            name: "review".to_owned(),
            description: "Review the diff".to_owned(),
            is_skill: false,
        }],
        suggestion: Some("run the tests".to_owned()),
        session_cwd: Some("/Users/me/app".to_owned()),
        modes: DesktopModes {
            is_fast: Some(false),
            output_style: None,
            output_styles: vec!["default".to_owned()],
            ..DesktopModes::default()
        },
        ultracode: DesktopUltracode {
            is_on: false,
            is_switching: true,
            unanswered: 1,
            reply: Some(DesktopUltracodeReply {
                serial: 2,
                is_on: Some(true),
                text: "Ultracode on".to_owned(),
                is_awaited: true,
            }),
        },
        announcements: Some(DesktopAnnouncements {
            texts: vec!["Welcome".to_owned()],
            is_from_organization: true,
        }),
        attention: Some(DesktopAttention {
            reason: AttentionReason::Elicitation,
            message: "github wants a token".to_owned(),
            is_expired: false,
        }),
        stream_chars: 120,
        tasks: vec![task()],
        cli: None,
        outcomes: Vec::new(),
        cards: Vec::new(),
        is_clearing: false,
        compacting_since: None,
        usage_limit: None,
    }
}

#[test]
fn pins_the_desktop_state() {
    pins(
        &desktop(),
        json!({
            "chat": chat_json(),
            "org": {
                "usesPluginDir": true,
                "pluginVersion": "1.4.0",
                "tier": "user",
                "isManaged": false,
                "hasSkippedPrompt": false,
            },
            "baseRef": "head",
            "usage": {
                "contextTokens": 52_000.0,
                "contextWindow": 200_000.0,
                "contextPercent": 26.0,
                "rateLimits": [{ "kind": "five_hour", "percentUsed": 12.5 }],
            },
            "context": {
                "total": 52_000.0,
                "max": 200_000.0,
                "percent": 26.0,
                "categories": [{ "name": "Messages", "tokens": 40_000.0, "kind": "messages" }],
            },
            "mcpServers": [{ "name": "github", "status": "needsAuth", "source": "claudeai", "error": "" }],
            "plan": [{ "content": "Write the test", "status": "inProgress" }],
            "commands": [{ "name": "review", "description": "Review the diff" }],
            "suggestion": "run the tests",
            "sessionCwd": "/Users/me/app",
            "modes": {
                "isFast": false,
                "isSwitchingFast": false,
                "outputStyles": ["default"],
                "isStyleListComplete": false,
                "isStyleLocked": false,
                "isSwitchingStyle": false,
            },
            "ultracode": {
                "isOn": false,
                "isSwitching": true,
                "unanswered": 1,
                "reply": { "serial": 2, "isOn": true, "text": "Ultracode on", "isAwaited": true },
            },
            "announcements": { "texts": ["Welcome"], "isFromOrganization": true },
            "attention": { "reason": "elicitation", "message": "github wants a token" },
            "streamChars": 120,
            "tasks": [{
                "id": "toolu_1",
                "kind": "agent",
                "title": "Read the auth module",
                "detail": "Explore",
                "command": "",
                "state": "running",
                "isBackground": true,
                "startedAt": AT,
                "cliId": "a1",
                "steps": [{
                    "id": "toolu_2",
                    "tool": "Read",
                    "input": { "file_path": "src/auth.rs" },
                    "state": "done",
                    "output": "fn login()",
                    "startedAt": AT,
                    "isBlocked": false,
                }],
                "stepCount": 1,
                "summary": "",
                "result": "",
                "isHandedBack": false,
                "model": "claude-haiku-5",
            }],
        }),
    );
}

#[test]
fn reads_desktop_state_from_a_newer_daemon() {
    let mut wire = serde_json::to_value(desktop()).expect("serializes");
    wire["holograms"] = json!(true);
    wire["mcpServers"][0]["status"] = json!("sleeping");
    wire["mcpServers"][0]["source"] = json!("satellite");
    wire["plan"][0]["status"] = json!("blocked");
    wire["tasks"][0]["kind"] = json!("cron");
    wire["tasks"][0]["state"] = json!("paused");
    wire["org"]["tier"] = json!("enterprise");
    let read: ChatDesktop = serde_json::from_value(wire).expect("reads");
    let servers = read.mcp_servers.expect("servers");
    assert_eq!(servers[0].status, DesktopMcpStatus::Unknown);
    assert_eq!(servers[0].source, Some(DesktopMcpSource::Unknown));
    assert_eq!(read.plan[0].status, DesktopPlanStatus::Unknown);
    assert_eq!(read.tasks[0].kind, DesktopTaskKind::Unknown);
    assert_eq!(read.tasks[0].state, DesktopTaskState::Unknown);
    assert_eq!(read.org.tier, Some(DesktopPluginTier::Unknown));
}

#[test]
fn tells_servers_not_yet_heard_of_from_none() {
    let mut wire = serde_json::to_value(desktop()).expect("serializes");
    wire.as_object_mut()
        .map(|fields| fields.remove("mcpServers"));
    let unheard: ChatDesktop = serde_json::from_value(wire.clone()).expect("reads");
    assert_eq!(unheard.mcp_servers, None);
    wire["mcpServers"] = json!([]);
    let none: ChatDesktop = serde_json::from_value(wire).expect("reads");
    assert_eq!(none.mcp_servers, Some(Vec::new()));
}

#[test]
fn pins_the_requests_claude_makes_of_the_app() {
    pins(
        &ChatAppRequest {
            id: "p-9".to_owned(),
            kind: AppRequestKind::StartSession,
            input: Some(json!({ "title": "Fix CI" })),
            is_withdrawn: false,
        },
        json!({ "id": "p-9", "kind": "startSession", "input": { "title": "Fix CI" }, "isWithdrawn": false }),
    );
    for (kind, word) in [
        (AppRequestKind::Sessions, "sessions"),
        (AppRequestKind::SessionMessage, "sessionMessage"),
        (AppRequestKind::SessionModel, "sessionModel"),
    ] {
        pins(&kind, json!(word));
    }
    let newer: ChatAppRequest =
        serde_json::from_value(json!({ "id": "p", "kind": "teleport" })).expect("reads");
    assert_eq!(newer.kind, AppRequestKind::Unknown);
    assert!(!newer.is_withdrawn);
}

fn command(action: Value) -> Value {
    json!({ "chat": chat_json(), "key": "d-1", "action": action })
}

fn parse(value: &Value) -> Result<ChatDesktopCommand, RequestError> {
    parse_request(&value.to_string())
}

#[test]
fn pins_every_desktop_action() {
    let cases = [
        (
            DesktopAction::SetUltracode { is_on: true },
            json!({ "kind": "setUltracode", "isOn": true }),
        ),
        (
            DesktopAction::SetFast { is_on: false },
            json!({ "kind": "setFast", "isOn": false }),
        ),
        (
            DesktopAction::SetTier {
                tier: "priority".to_owned(),
            },
            json!({ "kind": "setTier", "tier": "priority" }),
        ),
        (
            DesktopAction::SetOutputStyle {
                name: "Explanatory".to_owned(),
            },
            json!({ "kind": "setOutputStyle", "name": "Explanatory" }),
        ),
        (
            DesktopAction::StopTask {
                task: "toolu_1".to_owned(),
            },
            json!({ "kind": "stopTask", "task": "toolu_1" }),
        ),
        (DesktopAction::TellNow, json!({ "kind": "tellNow" })),
        (
            DesktopAction::ReconnectMcp {
                server: "all".to_owned(),
            },
            json!({ "kind": "reconnectMcp", "server": "all" }),
        ),
        (DesktopAction::CloseMenu, json!({ "kind": "closeMenu" })),
        (
            DesktopAction::Refresh {
                what: DesktopRefresh::Context,
            },
            json!({ "kind": "refresh", "what": "context" }),
        ),
        (
            DesktopAction::AnswerAppRequest {
                request: "p-9".to_owned(),
                decision: AppRequestDecision::Deny,
                answers: Map::new(),
                message: Some("Sub-sessions cannot be nested any deeper.".to_owned()),
            },
            json!({
                "kind": "answerAppRequest",
                "request": "p-9",
                "decision": "deny",
                "answers": {},
                "message": "Sub-sessions cannot be nested any deeper.",
            }),
        ),
    ];
    for (action, wire) in cases {
        let given = ChatDesktopCommand {
            chat: chat(),
            key: "d-1".to_owned(),
            action,
        };
        pins(&given, command(wire.clone()));
        assert!(parse(&command(wire.clone())).is_ok(), "{wire}");
    }
}

#[test]
fn refuses_anything_unknown_in_a_desktop_command() {
    let mut top = command(json!({ "kind": "setFast", "isOn": true }));
    top["force"] = json!(true);
    let mut in_chat = command(json!({ "kind": "setFast", "isOn": true }));
    in_chat["chat"]["computer"] = json!("c");
    for value in [
        top,
        in_chat,
        command(json!({ "kind": "setFast", "isOn": true, "now": true })),
        command(json!({ "kind": "launchRocket" })),
        command(json!({ "kind": "setTier" })),
        command(json!({ "kind": "refresh", "what": "everything" })),
        command(json!({ "kind": "answerAppRequest", "request": "p", "decision": "maybe" })),
    ] {
        assert!(
            matches!(parse(&value), Err(RequestError::Malformed(_))),
            "{value}"
        );
    }
    let bad_task = command(json!({ "kind": "stopTask", "task": "a\u{1b}b" }));
    assert!(matches!(
        parse(&bad_task),
        Err(RequestError::ControlCharacter("task"))
    ));
    let long_tier = command(json!({ "kind": "setTier", "tier": "t".repeat(33) }));
    assert!(matches!(
        parse(&long_tier),
        Err(RequestError::TooLong { field: "tier", .. })
    ));
    let big = "x".repeat(limits::MAX_APP_ANSWER_BYTES);
    let huge = command(
        json!({ "kind": "answerAppRequest", "request": "p", "decision": "allow", "answers": { "sessions": big } }),
    );
    assert!(matches!(
        parse(&huge),
        Err(RequestError::TooLong {
            field: "answers",
            ..
        })
    ));
}

#[test]
fn takes_desktop_commands_only_from_the_desktop() {
    let phone = Capability::V1;
    let desktop: Vec<Capability> = [Capability::V1, Capability::DESKTOP].concat();
    for action in [
        json!({ "kind": "setUltracode", "isOn": true }),
        json!({ "kind": "stopTask", "task": "t" }),
        json!({ "kind": "answerAppRequest", "request": "p", "decision": "allow" }),
    ] {
        let parsed = parse(&command(action.clone())).expect("sound");
        assert!(
            matches!(
                parsed.check_rights(phone),
                Err(RequestError::Unsupported("desktop"))
            ),
            "{action}"
        );
        assert!(parsed.check_rights(&desktop).is_ok(), "{action}");
    }
    assert!(ChatDesktopCommand::check_shape(&json!({})).is_ok());
}

#[test]
fn pins_a_running_task_as_the_sidebar_gets_it() {
    let task = DesktopRunningTask {
        id: "toolu_1".to_owned(),
        kind: DesktopTaskKind::Agent,
        title: "Read the parser".to_owned(),
        detail: "Explore".to_owned(),
        is_background: false,
        started_at: Some(at()),
        cli_id: Some("a2".to_owned()),
        parent: Some("a1".to_owned()),
        model: Some("claude-haiku-5".to_owned()),
        effort: None,
        latest_step: Some(DesktopTaskStep {
            id: "toolu_2".to_owned(),
            tool: "Read".to_owned(),
            input: Some(json!({ "file_path": "src/parse.rs" })),
            state: ToolState::Running,
            output: String::new(),
            started_at: at(),
            is_blocked: false,
            is_refused: false,
            ended_at: None,
        }),
    };
    pins(
        &task,
        json!({
            "id": "toolu_1",
            "kind": "agent",
            "title": "Read the parser",
            "detail": "Explore",
            "isBackground": false,
            "startedAt": AT,
            "cliId": "a2",
            "parent": "a1",
            "model": "claude-haiku-5",
            "latestStep": {
                "id": "toolu_2",
                "tool": "Read",
                "input": { "file_path": "src/parse.rs" },
                "state": "running",
                "output": "",
                "startedAt": AT,
                "isBlocked": false,
            },
        }),
    );
}
