//! The built-in MCP server `cm-feedback`, answered by the daemon over the connection an
//! account's hub handed over: one tool, `submit_feedback`. The caller is the hub's account.

use std::sync::Arc;

use async_trait::async_trait;
use cm_model::InstanceId;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::ClaudeReports;
use super::limits::{ACCOUNT_PER_DAY, ACCOUNT_PER_HOUR, ALL_PER_DAY, ALL_PER_HOUR};
use super::request::{MAX_DETAILS, MAX_EXPECTED, MAX_SCREENSHOTS, MAX_STEPS, MAX_SUMMARY};
use crate::mcp::builtin_rpc::{self, Settings};
use crate::mcp::{GuestPipe, Launcher};

pub(crate) const SERVER_ID: &str = "builtin:feedback";
/// The name Claude Code knows it by: its tool is `mcp__cm-feedback__submit_feedback`.
pub(crate) const SERVER_NAME: &str = "cm-feedback";
pub(crate) const ALLOW_RULE: &str = "mcp__cm-feedback";
const TOOL: &str = "submit_feedback";

const INSTRUCTIONS: &str = "Sends bug reports and feature suggestions about Claude Manager \
    itself (the app that runs this Linux for the user) to the Claude Manager team. Only for \
    Claude Manager's own problems and ideas, never for the user's project or other software.";

const SETTINGS: Settings = Settings {
    name: SERVER_NAME,
    instructions: INSTRUCTIONS,
    // The text fields are about 14,000 characters, which JSON may spell six times as long.
    max_line: 256 * 1024,
    max_calls: 2,
    busy: "a report is being sent already; wait for it to finish",
};

/// Who connected, and through what.
pub(crate) struct Caller {
    pub(crate) reports: Arc<ClaudeReports>,
    pub(crate) instance: InstanceId,
    /// The session's working folder in Linux, for relative paths.
    pub(crate) cwd: String,
    pub(crate) launcher: Arc<dyn Launcher>,
    pub(crate) pipe: GuestPipe,
    pub(crate) cancel: CancellationToken,
}

/// Serves one connection until it ends.
pub(crate) async fn serve(caller: Caller) {
    let Caller {
        reports,
        instance,
        cwd,
        launcher,
        pipe,
        cancel,
    } = caller;
    tracing::debug!(%instance, "feedback MCP connection opened");
    let session = Arc::new(Session {
        reports,
        instance,
        cwd,
        launcher,
    });
    builtin_rpc::serve(&SETTINGS, session, pipe, cancel).await;
    tracing::debug!(%instance, "feedback MCP connection closed");
}

pub(crate) struct Session {
    pub(crate) reports: Arc<ClaudeReports>,
    pub(crate) instance: InstanceId,
    pub(crate) cwd: String,
    pub(crate) launcher: Arc<dyn Launcher>,
}

#[async_trait]
impl builtin_rpc::Tools for Session {
    fn definitions(&self) -> Value {
        definitions()
    }

    async fn call(&self, name: String, arguments: Value, _: builtin_rpc::Progress) -> Value {
        if name != TOOL {
            return builtin_rpc::answer(Err(format!(
                "there is no tool named {}; the only tool is {TOOL}",
                super::request::shown(&name)
            )));
        }
        builtin_rpc::answer(
            self.reports
                .submit(
                    self.instance,
                    &self.cwd,
                    Arc::clone(&self.launcher),
                    arguments,
                )
                .await,
        )
    }
}

pub(crate) fn definitions() -> Value {
    let description = format!(
        "Sends a bug report or a feature suggestion about Claude Manager to the Claude Manager team. \
Claude Manager is the app on the user's computer that runs this Linux for their Claude account: \
the app and its windows, this account's Linux, shared folders, the proxy and network this Linux uses, \
signing in to Claude Manager, its updates, and its built-in tools (the account browser cm-chrome-devtools, \
ssh, team for handing tasks to other accounts, host, and this tool).\n\n\
Use it ONLY for Claude Manager itself: never for bugs in the user's own project or code, in other \
software or websites, or in Claude Code, unless Claude Manager clearly causes them.\n\n\
Use it when the user asks you to report a Claude Manager problem or suggest a feature for it, or when \
you hit a clear Claude Manager malfunction that is not caused by your own command or the user's project \
(for example a built-in tool failing with an internal error, this Linux losing its network although the \
proxy should work, a shared folder missing). Do not use it for ordinary errors you can fix yourself.\n\n\
Write in the user's language. Make it actionable: a specific summary; in details what happened, the \
exact error text, what you tried, and the versions and tool names you know; steps the team can follow; \
and what should have happened. Never include passwords, tokens, keys, private conversations or personal \
data: Claude Manager masks what it recognizes, but not everything.\n\n\
It is sent at once, without asking the user. Bug reports also carry Claude Manager's cleaned logs from \
the user's computer, the same ones its own report form would attach for this account; the user is \
notified and can see exactly what was sent. At most {ACCOUNT_PER_HOUR} reports an hour and \
{ACCOUNT_PER_DAY} a day from this account, {ALL_PER_HOUR} an hour and {ALL_PER_DAY} a day from all the \
user's accounts together, and the same summary once a day; each answer says how many are left. A refused \
report does not count: when refused, do not retry before the time it gives; tell the user instead. With \
many things to report, put related ones in one report. After sending, tell the user it was sent and give the report number."
    );
    json!([{
        "name": TOOL,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "kind": {
                    "type": "string",
                    "enum": ["bug", "suggestion"],
                    "description": "bug: something in Claude Manager does not work as it should. suggestion: an idea to improve Claude Manager."
                },
                "summary": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_SUMMARY,
                    "description": "One specific line, in the user's language, such as \"The account browser tool fails with ECONNRESET after the proxy changes\"."
                },
                "details": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_DETAILS,
                    "description": "What happened or what you suggest and why: exact error messages, what you tried, versions (Claude Code, Claude Manager if known), the built-in tool and call involved."
                },
                "steps": {
                    "type": "string",
                    "maxLength": MAX_STEPS,
                    "description": "Numbered steps that make the problem happen."
                },
                "expected": {
                    "type": "string",
                    "maxLength": MAX_EXPECTED,
                    "description": "What should have happened instead."
                },
                "screenshots": {
                    "type": "array",
                    "maxItems": MAX_SCREENSHOTS,
                    "items": {"type": "string"},
                    "description": "Paths in this Linux (absolute, or relative to your working folder) of PNG, JPEG, WebP or GIF pictures that show the problem, at most 12 MB each, such as a screenshot you took with the browser tool. They are sent as they look: never attach ones showing secrets."
                },
                "include_logs": {
                    "type": "boolean",
                    "description": "Attach Claude Manager's cleaned logs and diagnostics from the user's computer, as its report form would for this account. Defaults to true for bugs and false for suggestions."
                }
            },
            "required": ["kind", "summary", "details"],
            "additionalProperties": false
        }
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_tool_says_when_to_use_it() {
        let tools = definitions();
        let tool = &tools[0];
        assert_eq!(tools.as_array().unwrap().len(), 1);
        assert_eq!(tool["name"], TOOL);
        let description = tool["description"].as_str().unwrap();
        for words in [
            "ONLY for Claude Manager itself",
            "never for bugs in the user's own project",
            "Write in the user's language",
            "without asking the user",
            "3 reports an hour and 6 a day from this account",
            "6 an hour and 8 a day from all the user's accounts together",
            "says how many are left",
            "A refused report does not count",
            "do not retry",
            "give the report number",
        ] {
            assert!(description.contains(words), "{words}");
        }
        let schema = &tool["inputSchema"];
        assert_eq!(schema["required"], json!(["kind", "summary", "details"]));
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["summary"]["maxLength"], 120);
        assert_eq!(schema["properties"]["details"]["maxLength"], 8000);
        assert_eq!(schema["properties"]["screenshots"]["maxItems"], 6);
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            json!(["bug", "suggestion"])
        );
    }
}
