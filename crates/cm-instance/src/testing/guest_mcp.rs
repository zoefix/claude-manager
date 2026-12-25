//! Our own MCP programs as the fake guest runs them, in a Linux with no MCP servers of its own.

use serde_json::json;

use crate::{MCP_ACCOUNT, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION};

#[derive(Debug)]
pub(super) enum McpProgram {
    /// `cm-mcp hub`: up until its input ends. It hands over no connection and listens for none.
    Hub,
    /// Says this once its input ended, whatever that was.
    Answer(String),
}

impl McpProgram {
    /// The one that `argv` runs, as `user`.
    pub(super) fn start(argv: &[String], user: &str) -> Option<Self> {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        let answer = match words.as_slice() {
            [MCP_BRIDGE, "hub"] => return Some(Self::Hub),
            [MCP_BRIDGE, "write-config", name] => {
                format!("/home/{user}/.cache/cm-mcp/configs/{name}.json\n")
            }
            [MCP_REGISTRATION] => json!({"registered": 0, "conflicts": 0}).to_string(),
            [MCP_ACCOUNT] => {
                json!({"version": 1, "ok": true, "servers": [], "complete": true}).to_string()
            }
            // One line for each file it looks at: none is there.
            [MCP_FILES] => "-\n".repeat(5),
            _ => return None,
        };
        Some(Self::Answer(answer))
    }

    /// What it says as it starts.
    pub(super) fn greeting(&self) -> &'static [u8] {
        match self {
            Self::Hub => b"{\"ready\":1}\n",
            Self::Answer(_) => b"",
        }
    }

    /// What it writes back for `data`, the next bytes on its input.
    pub(super) fn hear(&self, data: &[u8]) -> Vec<u8> {
        match self {
            // With no connection to refuse, every line it is sent names servers to listen for.
            Self::Hub => {
                let lines = data.iter().filter(|byte| **byte == b'\n').count();
                b"{\"listening\":{}}\n".repeat(lines)
            }
            Self::Answer(_) => Vec::new(),
        }
    }

    /// What it says last, its input having ended.
    pub(super) fn end(self) -> String {
        match self {
            Self::Hub => String::new(),
            Self::Answer(answer) => answer,
        }
    }
}
