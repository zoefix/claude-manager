//! Syntax of `cm ssh`: letting this computer's own `ssh` reach accounts.

use clap::Subcommand;

use super::Targets;

#[derive(Debug, Subcommand)]
pub(crate) enum SshCommand {
    /// List each account's SSH host name and whether ssh can connect.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Turn SSH access on: the account is added to your SSH settings, so `ssh claude1` connects.
    Enable(Targets),
    /// Turn SSH access off: the account leaves your SSH settings and its connections end.
    Disable(Targets),
    /// Check that this computer's ssh can sign in to an account. Never starts it.
    Test {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
    },
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use clap::error::ErrorKind;
    use cm_model::Language;

    use super::*;
    use crate::cli::{Cli, Command, command, parse};

    fn parsed(args: &[&str]) -> Result<Cli, clap::Error> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args, Language::En)
    }

    fn ssh(args: &[&str]) -> SshCommand {
        match parsed(args).unwrap().command {
            Some(Command::Ssh(command)) => command,
            other => panic!("expected an ssh command, got {other:?}"),
        }
    }

    #[test]
    fn lists_as_a_table_or_as_json() {
        assert!(matches!(
            ssh(&["cm", "ssh", "list"]),
            SshCommand::List { json: false }
        ));
        assert!(matches!(
            ssh(&["cm", "ssh", "list", "--json"]),
            SshCommand::List { json: true }
        ));
    }

    #[test]
    fn turns_access_on_and_off_for_one_account_or_all() {
        let SshCommand::Enable(targets) = ssh(&["cm", "ssh", "enable", "Work"]) else {
            panic!("expected enable");
        };
        assert_eq!(targets.account.as_deref(), Some("Work"));
        assert!(!targets.all);

        let SshCommand::Enable(targets) = ssh(&["cm", "ssh", "enable", "--all"]) else {
            panic!("expected enable");
        };
        assert_eq!(targets.account, None);
        assert!(targets.all);

        let SshCommand::Disable(targets) = ssh(&["cm", "ssh", "disable", "claude2"]) else {
            panic!("expected disable");
        };
        assert_eq!(targets.account.as_deref(), Some("claude2"));

        let SshCommand::Disable(targets) = ssh(&["cm", "ssh", "disable", "--all"]) else {
            panic!("expected disable");
        };
        assert!(targets.all);
    }

    #[test]
    fn switching_needs_exactly_one_target() {
        for verb in ["enable", "disable"] {
            let missing = parsed(&["cm", "ssh", verb]).unwrap_err();
            assert_eq!(missing.kind(), ErrorKind::MissingRequiredArgument, "{verb}");
            let both = parsed(&["cm", "ssh", verb, "Work", "--all"]).unwrap_err();
            assert_eq!(both.kind(), ErrorKind::ArgumentConflict, "{verb}");
        }
    }

    #[test]
    fn tests_one_account() {
        let SshCommand::Test { account } = ssh(&["cm", "ssh", "test", "2"]) else {
            panic!("expected test");
        };
        assert_eq!(account, "2");
        assert!(parsed(&["cm", "ssh", "test"]).is_err());
        assert!(parsed(&["cm", "ssh", "test", "--all"]).is_err());
    }

    #[test]
    fn the_proxy_takes_an_account_and_stays_out_of_help() {
        let id = "01920000-0000-7000-8000-000000000001";
        let Some(Command::SshProxy { account }) = parsed(&["cm", "ssh-proxy", id]).unwrap().command
        else {
            panic!("expected the proxy");
        };
        assert_eq!(account, id);
        assert!(parsed(&["cm", "ssh-proxy"]).is_err());
        assert!(parsed(&["cm", "ssh-proxy", id, "extra"]).is_err());

        for &language in Language::ALL {
            let help = command(language, "cm").render_long_help().to_string();
            assert!(help.contains("  ssh "), "{help}");
            assert!(!help.contains("ssh-proxy"), "{help}");
        }
    }
}
