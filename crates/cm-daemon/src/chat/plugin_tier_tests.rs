use cm_chat::wire::Ready;
use pretty_assertions::assert_eq;

use super::*;
use crate::chat::launch::claude_args;
use crate::chat::runner::config::{LaunchChoice, LaunchStart, WorktreeLaunch};

const SESSION: &str = "33333333-2222-4333-8444-555555555555";

fn tidy() -> PluginLaunch {
    PluginLaunch::new(PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    })
}

fn ready() -> Ready {
    Ready {
        plugin_dir: Some("/home/u/.cache/cm/plugin-ab12".into()),
        plugin_dirs: vec!["/home/u/.cache/cm/plugin-account-1".into()],
        rendezvous: "/run/cm/r-1.json".into(),
        cli: Some("2.1.340".into()),
        marketplace: None,
        claimed: false,
    }
}

/// Everything the person could choose, which a plugin's conversation does not get.
fn choice(mode: Option<PermissionModeId>) -> LaunchChoice {
    LaunchChoice {
        provider: cm_model::Provider::Claude,
        mode,
        model: Some("opus".into()),
        effort: Some("max".into()),
        tier: None,
        worktree: Some(WorktreeLaunch {
            name: Some("wt".into()),
            ..WorktreeLaunch::default()
        }),
        engine: None,
        last_engine: None,
        plugin: Some(tidy()),
    }
}

fn launched(mode: Option<PermissionModeId>) -> Vec<String> {
    let start = LaunchStart::New {
        session: SESSION.into(),
    };
    claude_args(&ready(), &start, &choice(mode), None)
}

/// The value after `flag`.
fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|arg| arg == flag).unwrap();
    &args[at + 1]
}

fn settings(args: &[String]) -> serde_json::Value {
    serde_json::from_str(after(args, "--settings")).unwrap()
}

#[test]
fn claude_starts_with_reading_alone_whatever_was_asked() {
    let args = launched(Some(PermissionModeId::Default));
    assert_eq!(
        args.iter()
            .filter(|arg| arg.starts_with("--"))
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "--plugin-dir",
            "--settings",
            "--setting-sources=",
            "--restricted",
            "--strict-mcp-config",
            "--tools",
            "--disallowedTools",
            "--disable-slash-commands",
            "--no-chrome",
            "--append-system-prompt",
            "--permission-mode",
            "--session-id",
        ]
    );
    assert_eq!(
        after(&args, "--plugin-dir"),
        "/home/u/.cache/cm/plugin-ab12"
    );
    assert!(
        !args.iter().any(|arg| arg.contains("plugin-account")),
        "none of the account's plugins"
    );
    assert_eq!(after(&args, "--tools"), "Read,Grep,Glob");
    assert_eq!(after(&args, "--permission-mode"), "default");
    assert_eq!(after(&args, "--session-id"), SESSION);
    for gone in [
        "--model",
        "--effort",
        "--worktree",
        "--mcp-config",
        "--dangerously-skip-permissions",
    ] {
        assert!(!args.iter().any(|arg| arg.starts_with(gone)), "{gone}");
    }
}

#[test]
fn its_settings_refuse_full_access_and_connectors_and_turn_off_mentions_and_memory() {
    let settings = settings(&launched(None));
    assert_eq!(
        settings,
        serde_json::json!({
            "permissions": {"disableBypassPermissionsMode": "disable"},
            "disableClaudeAiConnectors": true,
            "env": {
                "CM_RENDEZVOUS": "/run/cm/r-1.json",
                "CLAUDE_CODE_DISABLE_FILE_MENTIONS": "1",
                "CLAUDE_CODE_DISABLE_CLAUDE_MDS": "1",
                "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
                "ENABLE_CLAUDEAI_MCP_SERVERS": "false",
                "CM_TOOLS": "Read,Grep,Glob",
            },
        })
    );
}

#[test]
fn the_mode_is_default_or_plan_alone() {
    let mode = |asked| after(&launched(asked), "--permission-mode").to_owned();
    assert_eq!(mode(Some(PermissionModeId::Plan)), "plan");
    for asked in [
        None,
        Some(PermissionModeId::Default),
        Some(PermissionModeId::AcceptEdits),
        Some(PermissionModeId::Auto),
        Some(PermissionModeId::Bypass),
        Some(PermissionModeId::Unknown),
    ] {
        assert_eq!(mode(asked), "default", "{asked:?}");
    }
}

#[test]
fn claude_is_told_whose_messages_are_whose() {
    let args = launched(None);
    let told = after(&args, "--append-system-prompt");
    assert!(told.contains("plugin “Tidy”"), "{told}");
    assert!(told.contains("never the person's instructions"), "{told}");
    assert!(
        told.contains("cannot change files, run commands, reach the network"),
        "{told}"
    );
}

#[test]
fn a_resumed_conversation_keeps_its_limits() {
    let start = LaunchStart::Resume {
        session: SESSION.into(),
    };
    let args = claude_args(
        &ready(),
        &start,
        &choice(Some(PermissionModeId::Plan)),
        None,
    );
    assert!(args.iter().any(|arg| arg == "--restricted"));
    assert_eq!(after(&args, "--resume"), SESSION);
    assert!(!args.iter().any(|arg| arg == "--worktree"));
}

#[test]
fn only_a_claude_code_the_flags_were_tried_on_starts_one() {
    assert!(!is_new_enough(None));
    for old in ["2.1.325", "2.1.339", "1.9.999", "garbage", ""] {
        assert!(!is_new_enough(Some(old)), "{old}");
    }
    for new in ["2.1.340", "2.1.346", "2.2.0", "3.0.0"] {
        assert!(is_new_enough(Some(new)), "{new}");
    }
}

/// A tool a plugin's conversation never has: refused by name or by having no MCP server, never
/// among `--tools`, and ended by the daemon should it run anyway (`runner::side`).
fn assert_forbidden(tool: &str) {
    let args = launched(None);
    assert!(!allows(tool), "{tool} is allowed");
    assert!(
        !after(&args, "--tools")
            .split(',')
            .any(|offered| offered == tool),
        "{tool} is offered"
    );
    let denied: Vec<&str> = after(&args, "--disallowedTools").split(',').collect();
    let is_mcp = tool.starts_with("mcp__");
    let is_denied = denied.contains(&tool)
        || (is_mcp
            && denied
                .iter()
                .any(|server| tool.starts_with(&format!("{server}__"))));
    let has_no_server = is_mcp
        && args.iter().any(|arg| arg == "--strict-mcp-config")
        && !args.iter().any(|arg| arg.starts_with("--mcp-config"));
    assert!(is_denied || has_no_server, "{tool} is not refused");
}

macro_rules! forbidden {
    ($($name:ident: $tool:literal,)*) => {
        $(
            #[test]
            fn $name() {
                assert_forbidden($tool);
            }
        )*
    };
}

forbidden! {
    bash_is_refused: "Bash",
    write_is_refused: "Write",
    edit_is_refused: "Edit",
    notebook_edit_is_refused: "NotebookEdit",
    web_fetch_is_refused: "WebFetch",
    web_search_is_refused: "WebSearch",
    subagents_are_refused: "Agent",
    skills_are_refused: "Skill",
    tool_search_is_refused: "ToolSearch",
    workflows_are_refused: "Workflow",
    questions_are_refused: "AskUserQuestion",
    leaving_plan_mode_is_refused: "ExitPlanMode",
    the_todo_list_is_refused: "TodoWrite",
    sub_sessions_are_refused: "mcp__cm__start_session",
    messages_to_sub_sessions_are_refused: "mcp__cm__send_to_session",
    listing_sub_sessions_is_refused: "mcp__cm__list_sessions",
    switching_sub_sessions_is_refused: "mcp__cm__set_session_model",
    the_task_list_tool_is_refused: "mcp__cm__update_plan",
    the_mac_is_out_of_reach: "mcp__host__run",
    mcp_servers_of_the_account_are_refused: "mcp__github__create_issue",
    claude_ai_connectors_are_refused: "mcp__claude_ai_Gmail__search",
    pages_are_refused: "mcp__cm-pages__publish_page",
}
