//! The plan the model keeps and the MCP servers it has, as the desktop's panel lists them.

use cm_chat_proto::desktop::{
    DesktopMcpServer, DesktopMcpSource, DesktopMcpStatus, DesktopPlanItem, DesktopPlanStatus,
};
use cm_chat_proto::limits::{cut_chars, one_line};
use serde_json::{Map, Value};

use crate::codex::wire::{list, text};

const MAX_STEPS: usize = 200;
/// Of one step, or of what a server's failure says.
const MAX_WORDS: usize = 2000;

/// `turn/plan/updated`.
pub(crate) fn plan_of(params: &Value) -> Vec<DesktopPlanItem> {
    list(params, "plan")
        .iter()
        .filter_map(step_of)
        .take(MAX_STEPS)
        .collect()
}

fn step_of(step: &Value) -> Option<DesktopPlanItem> {
    Some(DesktopPlanItem {
        content: cut_chars(text(step, "step")?, MAX_WORDS).to_owned(),
        status: match text(step, "status") {
            Some("pending") => DesktopPlanStatus::Pending,
            Some("inProgress") => DesktopPlanStatus::InProgress,
            Some("completed") => DesktopPlanStatus::Completed,
            _ => DesktopPlanStatus::Unknown,
        },
    })
}

/// `mcpServer/startupStatus/updated`.
pub(crate) fn mcp_server_of(params: &Value) -> Option<DesktopMcpServer> {
    let name = server_name(params)?;
    let has_to_sign_in = text(params, "failureReason") == Some("reauthenticationRequired");
    let status = match text(params, "status") {
        Some("starting") => DesktopMcpStatus::Pending,
        Some("ready") => DesktopMcpStatus::Connected,
        Some("failed") if has_to_sign_in => DesktopMcpStatus::NeedsAuth,
        Some("failed" | "cancelled") => DesktopMcpStatus::Failed,
        _ => DesktopMcpStatus::Unknown,
    };
    let error = text(params, "error").unwrap_or_default();
    Some(DesktopMcpServer {
        name,
        status,
        source: None,
        tools: None,
        error: cut_chars(error, MAX_WORDS).to_owned(),
    })
}

/// An entry of `mcpServerStatus/list`: how a server stands in the conversation it was asked for.
/// `None` where that is not said: the settings alone have it by now.
pub(crate) fn listed_server(entry: &Value) -> Option<DesktopMcpServer> {
    let status = match text(entry, "runtimeStatus")? {
        "notStarted" => return None,
        "starting" => DesktopMcpStatus::Pending,
        "connected" => DesktopMcpStatus::Connected,
        "authenticationRequired" => DesktopMcpStatus::NeedsAuth,
        "failed" | "cancelled" => DesktopMcpStatus::Failed,
        "disabled" => DesktopMcpStatus::Disabled,
        _ => DesktopMcpStatus::Unknown,
    };
    let tools = entry.get("tools").and_then(Value::as_object).map(Map::len);
    let tools = tools.and_then(|count| u32::try_from(count).ok());
    // Where somebody has to sign in, these words are the insides of the program.
    let error = text(entry, "toolsError").filter(|_| status == DesktopMcpStatus::Failed);
    Some(DesktopMcpServer {
        name: server_name(entry)?,
        status,
        // Of where one is set, the official server says only this.
        source: text(entry, "pluginId").map(|_| DesktopMcpSource::Plugin),
        tools: tools.filter(|_| status == DesktopMcpStatus::Connected),
        error: cut_chars(error.unwrap_or_default(), MAX_WORDS).to_owned(),
    })
}

/// Which server a notification or an entry is about.
pub(crate) fn server_name(about: &Value) -> Option<String> {
    let name = text(about, "name").map(one_line)?;
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn plan(steps: &Value) -> Vec<(String, DesktopPlanStatus)> {
        let params = json!({
            "threadId": "th",
            "turnId": "t",
            "explanation": "Starting",
            "plan": steps,
        });
        let steps = plan_of(&params).into_iter();
        steps.map(|step| (step.content, step.status)).collect()
    }

    #[test]
    fn lists_the_steps_of_a_plan_as_they_stand() {
        let steps = json!([
            { "step": "Read it back", "status": "completed" },
            { "step": "Write hello.txt", "status": "inProgress" },
            { "step": "Tidy up", "status": "pending" },
            { "step": "Later on", "status": "a new word" },
            { "status": "pending" },
        ]);
        assert_eq!(
            plan(&steps),
            [
                ("Read it back".to_owned(), DesktopPlanStatus::Completed),
                ("Write hello.txt".to_owned(), DesktopPlanStatus::InProgress),
                ("Tidy up".to_owned(), DesktopPlanStatus::Pending),
                ("Later on".to_owned(), DesktopPlanStatus::Unknown),
            ]
        );
        for odd in [json!([]), json!("text"), Value::Null] {
            assert_eq!(plan(&odd), []);
        }
    }

    #[test]
    fn keeps_a_plan_within_its_bounds() {
        let step = json!({ "step": "字".repeat(MAX_WORDS + 1), "status": "pending" });
        let steps = plan(&json!(vec![step; MAX_STEPS + 1]));
        assert_eq!(steps.len(), MAX_STEPS);
        for (words, _) in steps {
            assert_eq!(words.chars().count(), MAX_WORDS);
        }
    }

    fn server(status: &str, error: Option<&str>, reason: Option<&str>) -> DesktopMcpServer {
        let params = json!({
            "threadId": "th",
            "name": "notes",
            "environmentId": null,
            "status": status,
            "durationMs": null,
            "error": error,
            "failureReason": reason,
        });
        mcp_server_of(&params).unwrap()
    }

    #[test]
    fn says_how_a_server_of_tools_stands() {
        for (status, reason, expected) in [
            ("starting", None, DesktopMcpStatus::Pending),
            ("ready", None, DesktopMcpStatus::Connected),
            ("failed", None, DesktopMcpStatus::Failed),
            (
                "failed",
                Some("reauthenticationRequired"),
                DesktopMcpStatus::NeedsAuth,
            ),
            ("cancelled", None, DesktopMcpStatus::Failed),
            ("a new word", None, DesktopMcpStatus::Unknown),
        ] {
            let server = server(status, None, reason);
            assert_eq!((server.name.as_str(), server.status), ("notes", expected));
            assert_eq!(server.error, "");
            assert_eq!((server.source, server.tools), (None, None));
        }
    }

    #[test]
    fn gives_a_failure_in_the_servers_words() {
        let why = "MCP client for `notes` failed to start: MCP startup failed: No such file or directory (os error 2)";
        assert_eq!(server("failed", Some(why), None).error, why);
        let long = "字".repeat(MAX_WORDS + 1);
        let cut = server("failed", Some(&long), None).error;
        assert_eq!(cut.chars().count(), MAX_WORDS);
    }

    fn listed(
        status: Value,
        plugin: Option<&str>,
        error: Option<&str>,
    ) -> Option<DesktopMcpServer> {
        let tool = |name: &str| json!({ "name": name, "inputSchema": { "type": "object" } });
        listed_server(&json!({
            "name": "notes",
            "environmentId": null,
            "runtimeStatus": status,
            "pluginId": plugin,
            "tools": { "who": tool("who"), "nap": tool("nap") },
            "toolsError": error,
            "authStatus": "unsupported",
        }))
    }

    #[test]
    fn says_how_a_listed_server_stands() {
        for (status, expected, tools, error) in [
            ("starting", DesktopMcpStatus::Pending, None, ""),
            ("connected", DesktopMcpStatus::Connected, Some(2), ""),
            (
                "authenticationRequired",
                DesktopMcpStatus::NeedsAuth,
                None,
                "",
            ),
            ("failed", DesktopMcpStatus::Failed, None, "why"),
            ("cancelled", DesktopMcpStatus::Failed, None, "why"),
            ("disabled", DesktopMcpStatus::Disabled, None, ""),
            ("a new word", DesktopMcpStatus::Unknown, None, ""),
        ] {
            let server = listed(json!(status), None, Some("why")).unwrap();
            assert_eq!((server.name.as_str(), server.status), ("notes", expected));
            assert_eq!((server.tools, server.error.as_str()), (tools, error));
            assert_eq!(server.source, None);
        }
        let of_a_plugin = listed(json!("connected"), Some("notes@shop"), None).unwrap();
        assert_eq!(of_a_plugin.source, Some(DesktopMcpSource::Plugin));
    }

    #[test]
    fn a_listed_server_that_is_only_set_says_nothing_of_how_it_stands() {
        for status in [json!("notStarted"), Value::Null, json!(3)] {
            assert_eq!(listed(status, None, None), None);
        }
        assert_eq!(
            listed_server(&json!({ "runtimeStatus": "connected" })),
            None
        );
        assert_eq!(listed_server(&Value::Null), None);
    }

    #[test]
    fn knows_no_server_without_a_name() {
        for odd in [
            json!({ "status": "ready" }),
            json!({ "name": "\n", "status": "ready" }),
            json!({ "name": 3, "status": "ready" }),
            Value::Null,
        ] {
            assert_eq!(mcp_server_of(&odd), None, "{odd}");
        }
    }
}
