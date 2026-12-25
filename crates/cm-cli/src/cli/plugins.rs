//! Syntax of `cm plugins`: plugins from the plugin store on this computer.

use clap::Subcommand;
use cm_proto::MAX_PLUGIN_LOG_LINES;

#[derive(Debug, Subcommand)]
pub(crate) enum PluginsCommand {
    /// List the plugins installed on this computer and those removed in the last 7 days.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show what a plugin from the store will do, then install it.
    Install {
        /// The plugin's slug, its short name in the store, such as weather-helper.
        slug: String,
        /// Account to install it in, for a plugin that works in accounts (name, number, claudeN or
        /// codexN command, or id); repeat for more.
        #[arg(long = "account", value_name = "ACCOUNT")]
        accounts: Vec<String>,
        /// Install without asking first.
        #[arg(short, long)]
        yes: bool,
    },
    /// Stop and remove a plugin. Its data is kept for 7 days.
    Uninstall {
        /// The plugin's slug or id.
        plugin: String,
    },
    /// Serve the developer tools for plugins in development to Claude Code over standard input
    /// and output: claude mcp add cm-plugins -- cm plugins mcp
    Mcp,
    /// Show a plugin's newest log lines.
    Logs {
        /// The plugin's slug or id.
        plugin: String,
        /// How many recent lines to show, up to 1000; 200 when left out.
        #[arg(short = 'n', long, value_parser = log_lines)]
        lines: Option<u32>,
    },
}

/// A number of lines `plugin.logs` answers: 1 to [`MAX_PLUGIN_LOG_LINES`].
fn log_lines(text: &str) -> Result<u32, String> {
    text.parse::<u32>()
        .ok()
        .filter(|lines| (1..=MAX_PLUGIN_LOG_LINES).contains(lines))
        .ok_or_else(|| format!("expected 1 to {MAX_PLUGIN_LOG_LINES}"))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use clap::error::ErrorKind;
    use cm_model::Language;

    use super::*;
    use crate::cli::{Command, parse};

    fn plugins(args: &[&str]) -> Result<PluginsCommand, ErrorKind> {
        let args: Vec<OsString> = ["cm", "plugins"]
            .iter()
            .chain(args)
            .map(OsString::from)
            .collect();
        match parse(&args, Language::En) {
            Ok(cli) => match cli.command {
                Some(Command::Plugins(command)) => Ok(command),
                other => panic!("parsed {other:?}"),
            },
            Err(error) => Err(error.kind()),
        }
    }

    #[test]
    fn lists_as_a_table_or_as_json() {
        assert!(matches!(
            plugins(&["list"]),
            Ok(PluginsCommand::List { json: false })
        ));
        assert!(matches!(
            plugins(&["list", "--json"]),
            Ok(PluginsCommand::List { json: true })
        ));
    }

    #[test]
    fn installs_in_every_account_named() {
        let Ok(PluginsCommand::Install {
            slug,
            accounts,
            yes,
        }) = plugins(&[
            "install",
            "weather-helper",
            "--account",
            "Work",
            "--account=claude2",
            "-y",
        ])
        else {
            panic!("expected install");
        };
        assert_eq!(slug, "weather-helper");
        assert_eq!(accounts, ["Work", "claude2"]);
        assert!(yes);

        let Ok(PluginsCommand::Install { accounts, yes, .. }) =
            plugins(&["install", "weather-helper"])
        else {
            panic!("expected install");
        };
        assert!(accounts.is_empty());
        assert!(!yes);
        assert_eq!(
            plugins(&["install"]).err(),
            Some(ErrorKind::MissingRequiredArgument)
        );
    }

    #[test]
    fn uninstalls_one_plugin() {
        let Ok(PluginsCommand::Uninstall { plugin }) = plugins(&["uninstall", "weather-helper"])
        else {
            panic!("expected uninstall");
        };
        assert_eq!(plugin, "weather-helper");
        assert_eq!(
            plugins(&["uninstall"]).err(),
            Some(ErrorKind::MissingRequiredArgument)
        );
    }

    #[test]
    fn serves_the_developer_tools() {
        assert!(matches!(plugins(&["mcp"]), Ok(PluginsCommand::Mcp)));
        assert_eq!(
            plugins(&["mcp", "extra"]).err(),
            Some(ErrorKind::UnknownArgument)
        );
    }

    fn logs(args: &[&str]) -> Result<(String, Option<u32>), ErrorKind> {
        let mut argv = vec!["logs"];
        argv.extend_from_slice(args);
        match plugins(&argv)? {
            PluginsCommand::Logs { plugin, lines } => Ok((plugin, lines)),
            _ => panic!("expected logs"),
        }
    }

    #[test]
    fn reads_up_to_a_thousand_log_lines() {
        let plugin = || "weather-helper".to_owned();
        assert_eq!(logs(&["weather-helper"]), Ok((plugin(), None)));
        assert_eq!(
            logs(&["weather-helper", "--lines", "1000"]),
            Ok((plugin(), Some(1000)))
        );
        assert_eq!(
            logs(&["weather-helper", "-n", "1"]),
            Ok((plugin(), Some(1)))
        );
        for bad in ["0", "1001", "many", ""] {
            assert_eq!(
                logs(&["weather-helper", "--lines", bad]),
                Err(ErrorKind::ValueValidation),
                "{bad}"
            );
        }
        assert_eq!(logs(&[]), Err(ErrorKind::MissingRequiredArgument));
    }
}
