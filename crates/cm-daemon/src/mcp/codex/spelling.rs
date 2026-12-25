//! A conversation's servers in the words of Codex's own settings (`mcp_servers`), from the list
//! and the permission rules Claude Code gets.

use cm_instance::MCP_BRIDGE;
use serde_json::{Map, Value, json};

use super::{ConversationToken, own};
use crate::mcp::{builtin, builtin_developer, builtin_feedback, builtin_pages};

/// How `cm-mcp` learns whose it is.
const TOKEN: &str = "CM_CONVERSATION";
/// Shown for nobody in particular. Without it they would all go by the one process of Codex's
/// server, and share what a single conversation may have open.
const ANYBODY: &str = "any";
/// As long as Claude Code waits for a tool. Codex gives up after five minutes, while a build on
/// this computer first waits its turn, and the crew's merge waits for the checks.
const TOOL_TIMEOUT_S: u64 = 100_000;
/// The servers whose tools the rules may let through: Claude Manager's own. A plugin's never are,
/// whatever it calls itself.
const OURS: [&str; 8] = [
    builtin::ID,
    builtin_feedback::ID,
    builtin_pages::ID,
    builtin_developer::ID,
    crate::ssh_servers::SERVER_ID,
    own::LEAD,
    own::TASK,
    own::SESSIONS,
];

/// Who the servers are for: the programs start in `cwd`, a folder in Linux, and show `token`.
/// Without it they start in the folder of whichever conversation it is.
#[derive(Clone, Copy)]
pub(super) struct Of<'a> {
    pub(super) cwd: &'a str,
    pub(super) token: &'a ConversationToken,
}

/// `entries`, by name; `allowed` are the rules for the tools that need no asking. What Codex
/// cannot use is left out: a name it does not take, and the older kind of address (`sse`).
///
/// For the account as a whole there is no conversation: everything is asked for, and an address
/// that needs a key is left out as well. Codex puts the settings of all files together field by
/// field, so a project that has another address under the same name would be sent that key.
pub(super) fn servers(
    entries: &Map<String, Value>,
    allowed: &[&str],
    of: Option<Of<'_>>,
) -> Map<String, Value> {
    let mut servers = Map::new();
    for (name, entry) in entries {
        let Some(mut server) = server(entry, of) else {
            tracing::debug!(server = %name, "Codex has no way to reach this MCP server");
            continue;
        };
        if !is_name(name) {
            tracing::debug!(server = %name, "Codex does not take an MCP server of this name");
            continue;
        }
        if of.is_none() && needs_more(&server) {
            tracing::debug!(server = %name, "this MCP server needs a key: Codex has it in the app's conversations alone");
            continue;
        }
        if of.is_some() && ours(entry) {
            approve(&mut server, name, allowed);
        }
        servers.insert(name.clone(), Value::Object(server));
    }
    servers
}

/// Whether Codex takes a server of this name, and it means nothing else in a settings file.
pub(super) fn is_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_:@/.-".contains(&byte);
    !name.is_empty() && name.bytes().all(is_plain)
}

fn server(entry: &Value, of: Option<Of<'_>>) -> Option<Map<String, Value>> {
    let mut server = Map::new();
    if let Some(command) = entry.get("command") {
        server.insert("command".to_owned(), command.clone());
        server.insert("args".to_owned(), entry["args"].clone());
        if command == MCP_BRIDGE {
            let shown = of.map_or(ANYBODY, |of| of.token.as_str());
            server.insert("env".to_owned(), json!({ TOKEN: shown }));
            if let Some(of) = of {
                server.insert("cwd".to_owned(), json!(of.cwd));
            }
        }
    } else if entry["type"] == "http" {
        server.insert("url".to_owned(), entry["url"].clone());
        if let Some(headers) = entry.get("headers") {
            server.insert("http_headers".to_owned(), headers.clone());
        }
    } else {
        return None;
    }
    server.insert("tool_timeout_sec".to_owned(), json!(TOOL_TIMEOUT_S));
    Some(server)
}

/// Whether an address says anything beside itself: headers, or whatever else shows who asks.
fn needs_more(server: &Map<String, Value>) -> bool {
    let is_plain = |field: &String| ["url", "tool_timeout_sec"].contains(&field.as_str());
    server.contains_key("url") && !server.keys().all(is_plain)
}

fn ours(entry: &Value) -> bool {
    let id = entry.pointer("/args/1").and_then(Value::as_str);
    entry["command"] == MCP_BRIDGE && id.is_some_and(|id| OURS.contains(&id))
}

/// What the rules let through of the server called `name`: all of it (`mcp__<name>`), or some of
/// its tools (`mcp__<name>__<tool>`).
fn approve(server: &mut Map<String, Value>, name: &str, allowed: &[&str]) {
    let approved = json!("approve");
    let mut tools = Map::new();
    let rules = allowed.iter().filter_map(|rule| {
        let rest = rule.strip_prefix("mcp__")?.strip_prefix(name)?;
        (rest.is_empty() || rest.starts_with("__")).then(|| rest.strip_prefix("__"))
    });
    for tool in rules {
        match tool {
            None => {
                server.insert("default_tools_approval_mode".to_owned(), approved.clone());
            }
            Some(tool) => {
                tools.insert(tool.to_owned(), json!({ "approval_mode": approved }));
            }
        }
    }
    if !tools.is_empty() {
        server.insert("tools".to_owned(), Value::Object(tools));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::builtin_sessions;
    use crate::mcp::codex::Conversations;

    const CWD: &str = "/mnt/cm-host/c/Users/me/app";

    fn bridged(id: &str) -> Value {
        json!({ "type": "stdio", "command": MCP_BRIDGE, "args": ["connect", id] })
    }

    fn token() -> ConversationToken {
        let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        Conversations::default().token(cm_model::InstanceId::generate(), session, None)
    }

    fn spelled(entries: Value, allowed: &[&str], token: &ConversationToken) -> Value {
        let of = Some(Of { cwd: CWD, token });
        Value::Object(servers(entries.as_object().unwrap(), allowed, of))
    }

    #[test]
    fn each_kind_of_server_is_said_as_codex_takes_it() {
        let token = token();
        let entries = json!({
            "chrome": bridged("user:chrome"),
            "web": { "type": "http", "url": "http://127.0.0.1:41000/mcp" },
            "remote": { "type": "http", "url": "https://mcp.example.com/mcp",
                "headers": { "Authorization": "Bearer made-up" } },
            "older": { "type": "sse", "url": "https://mcp.example.com/sse" },
        });
        assert_eq!(
            spelled(entries, &[], &token),
            json!({
                "chrome": {
                    "command": "/usr/local/libexec/cm/cm-mcp",
                    "args": ["connect", "user:chrome"],
                    "cwd": CWD,
                    "env": { "CM_CONVERSATION": token.as_str() },
                    "tool_timeout_sec": 100_000,
                },
                "web": { "url": "http://127.0.0.1:41000/mcp", "tool_timeout_sec": 100_000 },
                "remote": {
                    "url": "https://mcp.example.com/mcp",
                    "http_headers": { "Authorization": "Bearer made-up" },
                    "tool_timeout_sec": 100_000,
                },
            })
        );
    }

    /// Every built-in server the rules name today, each as far as they let it through.
    #[test]
    fn the_rules_claude_code_gets_let_the_same_tools_through() {
        let mut allowed = vec![
            builtin::ALLOW_RULE,
            builtin_feedback::ALLOW_RULE,
            builtin_pages::ALLOW_RULE,
            crate::ssh_servers::ALLOW_RULE,
            crate::crew::TASK_ALLOW_RULE,
            crate::crew::LEAD_ALLOW_RULE,
            builtin_sessions::ALLOW_RULE,
        ];
        let whole = [
            (builtin::NAME, builtin::ID),
            (builtin_feedback::NAME, builtin_feedback::ID),
            (builtin_pages::NAME, builtin_pages::ID),
            (
                crate::ssh_servers::SERVER_NAME,
                crate::ssh_servers::SERVER_ID,
            ),
            (crate::crew::TASK_SERVER_NAME, own::TASK),
            (crate::crew::LEAD_SERVER_NAME, own::LEAD),
            (builtin_sessions::NAME, own::SESSIONS),
        ];
        assert_eq!(allowed.len(), whole.len());
        allowed.extend(builtin_developer::ALLOWED_WITHOUT_ASKING);
        let mut entries: Map<String, Value> = whole
            .iter()
            .map(|(name, id)| ((*name).to_owned(), bridged(id)))
            .collect();
        entries.insert(
            builtin_developer::NAME.to_owned(),
            bridged(builtin_developer::ID),
        );
        let servers = spelled(Value::Object(entries), &allowed, &token());
        for (name, _) in whole {
            assert_eq!(servers[name]["default_tools_approval_mode"], "approve");
            assert_eq!(servers[name].get("tools"), None, "{name}");
        }
        let developer = &servers[builtin_developer::NAME];
        assert_eq!(developer.get("default_tools_approval_mode"), None);
        let tools = developer["tools"].as_object().unwrap();
        assert_eq!(tools.len(), builtin_developer::ALLOWED_WITHOUT_ASKING.len());
        assert_eq!(tools["developer_me"], json!({ "approval_mode": "approve" }));
        assert_eq!(tools.get("plugin_submit"), None);
    }

    /// Whatever a server of the person's, a project's or a plugin's calls itself.
    #[test]
    fn nobody_elses_tools_go_without_asking() {
        let allowed = ["mcp__host", "mcp__task", "mcp__cm-plugins__developer_me"];
        let entries = json!({
            "host": bridged("user:host"),
            "task": bridged("builtin:plugin/p1"),
            "cm-plugins": { "type": "http", "url": "https://mcp.example.com/mcp" },
            "host__run": bridged("manual:host__run"),
            "host2": bridged(builtin::ID),
        });
        let servers = spelled(entries, &allowed, &token());
        let servers = servers.as_object().unwrap();
        assert_eq!(servers.len(), 5);
        for (name, server) in servers {
            assert_eq!(server.get("default_tools_approval_mode"), None, "{name}");
            assert_eq!(server.get("tools"), None, "{name}");
        }
    }

    #[test]
    fn a_server_of_the_persons_that_is_called_cm_is_asked_about() {
        let entries = json!({ "cm": bridged("user:cm") });
        let servers = spelled(entries, &[builtin_sessions::ALLOW_RULE], &token());
        assert_eq!(servers["cm"]["args"], json!(["connect", "user:cm"]));
        assert_eq!(servers["cm"].get("default_tools_approval_mode"), None);
    }

    #[test]
    fn a_name_that_codex_does_not_take_is_left_out() {
        let names = [
            "with space",
            "x]\napproval_policy = \"never\"\n[y",
            "\"quoted\"",
            "\u{8bb0}\u{4e8b}",
            "",
        ];
        for name in names {
            let mut entries = Map::new();
            entries.insert(name.to_owned(), bridged("user:x"));
            assert!(servers(&entries, &[], None).is_empty(), "{name:?}");
        }
        for name in ["cm-pages", "a.b", "team/notes@2", "x_y:z"] {
            assert!(is_name(name), "{name}");
        }
    }

    /// `codex` in a terminal uses these too: they are nobody's in particular, and a project could
    /// have the address of one changed while its headers stay.
    #[test]
    fn those_of_the_whole_account_name_nobody_let_nothing_through_and_hold_no_key() {
        let entries = json!({
            "host": bridged(builtin::ID),
            "chrome": bridged("user:chrome"),
            "open": { "type": "http", "url": "https://mcp.example.com/mcp" },
            "locked": {
                "type": "http",
                "url": "https://mcp.example.com/mcp",
                "headers": { "Authorization": "Bearer made-up" },
            },
        });
        let servers = servers(entries.as_object().unwrap(), &["mcp__host"], None);
        assert_eq!(
            Value::Object(servers),
            json!({
                "host": {
                    "command": MCP_BRIDGE,
                    "args": ["connect", "builtin:hostctl"],
                    "env": { "CM_CONVERSATION": "any" },
                    "tool_timeout_sec": 100_000,
                },
                "chrome": {
                    "command": MCP_BRIDGE,
                    "args": ["connect", "user:chrome"],
                    "env": { "CM_CONVERSATION": "any" },
                    "tool_timeout_sec": 100_000,
                },
                "open": { "url": "https://mcp.example.com/mcp", "tool_timeout_sec": 100_000 },
            })
        );
    }
}
