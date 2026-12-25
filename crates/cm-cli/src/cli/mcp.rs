//! Syntax of `cm mcp`: host and account-owned MCP servers.

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
pub(crate) enum McpCommand {
    /// List the MCP servers the accounts get and how each is reached.
    List {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Turn a server on for an account.
    Enable(McpChoice),
    /// Turn a server off for an account.
    Disable(McpChoice),
    /// Add a server in Claude Manager: a command to run on this computer, or a URL.
    Add {
        /// The name conversations know it by.
        name: String,
        /// The server's URL, instead of a command.
        #[arg(long, conflicts_with = "command")]
        url: Option<String>,
        /// The URL uses SSE rather than streamable HTTP.
        #[arg(long, requires = "url")]
        sse: bool,
        /// A header for the URL, "Name: value", or only the name to type the value unseen.
        /// Repeat for more.
        #[arg(long = "header", value_name = "HEADER", requires = "url")]
        headers: Vec<String>,
        /// An environment variable for the command, NAME=value, or only the name to type the
        /// value unseen. Repeat for more.
        #[arg(long = "env", value_name = "VARIABLE", conflicts_with = "url")]
        env: Vec<String>,
        /// The command and its arguments.
        #[arg(last = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Remove a server added in Claude Manager or in its source account's sandbox.
    Remove {
        /// The server's id or name.
        server: String,
    },
    /// End every account's control of this computer through the built-in `host` server.
    Stop,
}

#[derive(Debug, Args)]
pub(crate) struct McpChoice {
    /// The server's id, or its name when no other server has it.
    pub(crate) server: String,
    /// Account name, number, claudeN or codexN command, or id.
    #[arg(long)]
    pub(crate) account: String,
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use cm_model::Language;

    use crate::cli::{Command, parse};

    use super::*;

    fn mcp(args: &[&str]) -> Result<McpCommand, clap::Error> {
        let args: Vec<OsString> = ["cm", "mcp"]
            .iter()
            .chain(args)
            .map(OsString::from)
            .collect();
        match parse(&args, Language::En)?.command {
            Some(Command::Mcp(command)) => Ok(command),
            other => panic!("parsed {other:?}"),
        }
    }

    #[test]
    fn a_command_goes_after_two_dashes_and_a_url_goes_alone() {
        let Ok(McpCommand::Add {
            name,
            env,
            command,
            url,
            ..
        }) = mcp(&[
            "add",
            "unity",
            "--env",
            "KEY",
            "--",
            "npx",
            "-y",
            "unity-mcp",
        ])
        else {
            panic!("expected add");
        };
        assert_eq!(
            (name.as_str(), env, command, url),
            (
                "unity",
                vec!["KEY".to_owned()],
                vec!["npx".to_owned(), "-y".to_owned(), "unity-mcp".to_owned()],
                None
            )
        );
        let Ok(McpCommand::Add {
            url, sse, headers, ..
        }) = mcp(&[
            "add",
            "figma",
            "--url",
            "http://127.0.0.1:3845/sse",
            "--sse",
            "--header",
            "X-Key: v",
        ])
        else {
            panic!("expected add");
        };
        assert_eq!(url.as_deref(), Some("http://127.0.0.1:3845/sse"));
        assert!(sse);
        assert_eq!(headers, ["X-Key: v"]);
        assert!(mcp(&["add", "x", "--url", "http://h/", "--", "npx"]).is_err());
        assert!(mcp(&["add", "x", "--url", "http://h/", "--env", "A=1"]).is_err());
        assert!(
            mcp(&["disable", "user:chrome"]).is_err(),
            "needs an account"
        );
        assert!(matches!(
            mcp(&["disable", "user:chrome", "--account", "claude2"]),
            Ok(McpCommand::Disable(McpChoice { .. }))
        ));
    }
}
