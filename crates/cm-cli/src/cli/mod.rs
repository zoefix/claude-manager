//! Command line syntax. Help text is English here and translated in [`localize`].

mod guard;
mod localize;
mod mcp;
mod plugins;
mod ports;
mod ssh;

use std::ffi::OsString;
use std::path::PathBuf;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, FromArgMatches, Parser, Subcommand, ValueEnum};
use cm_model::{Language, Provider};

pub(crate) use guard::GuardCommand;
pub(crate) use localize::command;
pub(crate) use mcp::{McpChoice, McpCommand};
pub(crate) use plugins::PluginsCommand;
pub(crate) use ports::PortCommand;
pub(crate) use ssh::SshCommand;

/// `auto`, or a number the user can set (`cm_model::is_task_limit`).
fn task_limit(text: &str) -> Result<cm_proto::TaskLimitChange, String> {
    if text.eq_ignore_ascii_case("auto") {
        return Ok(cm_proto::TaskLimitChange::Auto);
    }
    text.parse::<u32>()
        .ok()
        .filter(|limit| cm_model::is_task_limit(*limit))
        .map(cm_proto::TaskLimitChange::Set)
        .ok_or_else(|| format!("expected auto or 1 to {}", cm_model::MAX_TASK_LIMIT))
}

/// One of the agents an account can have, by its name: `claude` or `codex`.
fn provider() -> impl TypedValueParser<Value = Provider> {
    PossibleValuesParser::new(Provider::ALL.map(Provider::as_str))
        .try_map(|name| name.parse::<Provider>())
}

#[derive(Debug, Parser)]
#[command(
    name = "cm",
    version,
    about = "Run several Claude Code and Codex accounts side by side, each in its own sandbox behind its own proxy.",
    after_help = "Each account also has commands of its own, such as claude1 and codex1"
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Show the background service and accounts at a glance.
    Status,
    /// List accounts.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Create an account.
    Create {
        /// Name for the account, such as Work.
        name: String,
        /// Proxy server for all of the account's traffic (name or id).
        #[arg(long)]
        proxy: String,
        /// What the account is to have: Claude, Codex, or both by giving this twice. Only Claude if it isn't given.
        #[arg(long, value_name = "PROVIDER", value_parser = provider())]
        with: Vec<Provider>,
        #[command(flatten)]
        settings: AccountSettings,
    },
    /// Change an account's settings.
    Edit {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
        /// New name.
        #[arg(long)]
        name: Option<String>,
        /// Proxy server (name or id).
        #[arg(long)]
        proxy: Option<String>,
        /// Add Claude or Codex to the account.
        #[arg(long, value_name = "PROVIDER", value_parser = provider())]
        add: Option<Provider>,
        /// Remove Claude or Codex from the account, after asking. Its conversations, sign-in, settings, and skills stay in the account; to delete them too, remove it in the app.
        #[arg(long, value_name = "PROVIDER", value_parser = provider(), conflicts_with = "add")]
        remove: Option<Provider>,
        /// With --remove: the command that goes with it, such as claude2 or codex2, to skip the prompt.
        #[arg(long, value_name = "COMMAND", requires = "remove")]
        confirm: Option<String>,
        #[command(flatten)]
        settings: AccountSettings,
        /// Let the sandbox and the account browser reach private (LAN) addresses directly from this computer.
        #[arg(long, value_enum)]
        lan_access: Option<Switch>,
        /// Turn a Claude Code launch option on or off for sessions opened from now on, such as chrome=on (adds --chrome), skip-permissions=on (adds --dangerously-skip-permissions) or code-mode=on (sets CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 for interactive sessions); fullscreen=off keeps claudeN in a terminal on Claude Code's classic interface. Repeatable.
        #[arg(long = "launch-option", value_name = "ID=on|off")]
        launch_options: Vec<String>,
        /// How many sub-sessions that conversations open themselves, and delegated tasks, run at once in the account: 1 to 1024, or auto for no limit of its own. Conversations you open yourself do not count.
        #[arg(long, value_name = "auto|N", value_parser = task_limit)]
        task_limit: Option<cm_proto::TaskLimitChange>,
    },
    /// Delete an account and its sandbox files.
    Delete {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
        /// The account's command, such as claude2 or codex2, to skip the prompt.
        #[arg(long, value_name = "COMMAND")]
        confirm: Option<String>,
        /// Also delete its proxy server when no other account uses it.
        #[arg(long)]
        delete_proxy: bool,
    },
    /// Start an account.
    Start(Targets),
    /// Stop an account.
    Stop {
        #[command(flatten)]
        targets: Targets,
        /// Skip the graceful shutdown.
        #[arg(long)]
        force: bool,
    },
    /// Restart an account.
    Restart(Targets),
    /// Open a shell in an account, or run a command there.
    Shell {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
        #[command(flatten)]
        terminal: TerminalChoice,
        /// Command to run instead of an interactive shell.
        #[arg(last = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Run Claude Code in an account, in the current folder.
    Claude {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
        #[command(flatten)]
        terminal: TerminalChoice,
        /// Arguments for Claude Code.
        #[arg(last = true, value_name = "ARGS")]
        args: Vec<String>,
    },
    /// Run Codex in an account, in the current folder.
    Codex {
        /// Account name, number, claudeN or codexN command, or id.
        account: String,
        #[command(flatten)]
        terminal: TerminalChoice,
        /// Arguments for Codex.
        #[arg(last = true, value_name = "ARGS")]
        args: Vec<String>,
    },
    /// Manage proxy servers.
    #[command(subcommand)]
    Proxy(ProxyCommand),
    /// Manage shared folders.
    #[command(subcommand, alias = "project")]
    Folder(FolderCommand),
    /// Show or change settings.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Show the background service's log.
    Logs {
        /// Keep printing new lines.
        #[arg(short, long)]
        follow: bool,
        /// How many recent lines to show.
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: u32,
    },
    /// Control the background service.
    #[command(subcommand)]
    Daemon(DaemonCommand),
    /// Install or check the terminal commands: cm, claude1, codex1, …
    #[command(subcommand)]
    Shortcuts(ShortcutsCommand),
    /// Save, inspect, or restore an encrypted backup of the settings.
    #[command(subcommand)]
    Backup(BackupCommand),
    /// Move a stopped account environment, excluding conversations, on the same OS and architecture.
    #[command(subcommand, name = "account-archive", alias = "archive")]
    AccountArchive(AccountArchiveCommand),
    /// Manage downloads accounts need: the sandbox base image.
    #[command(subcommand)]
    Components(ComponentsCommand),
    /// See or put back what Claude Manager took out of shared git repositories.
    #[command(subcommand)]
    Guard(GuardCommand),
    /// This computer's MCP servers that every account gets.
    #[command(subcommand)]
    Mcp(McpCommand),
    /// Forward local or LAN TCP ports to services inside the sandbox.
    #[command(subcommand)]
    Port(PortCommand),
    /// Let this computer's own ssh reach accounts, as in `ssh claude1`.
    #[command(subcommand)]
    Ssh(SshCommand),
    /// Manage plugins from the plugin store.
    #[command(subcommand)]
    Plugins(PluginsCommand),
    /// Carry one SSH connection to an account. ssh runs this itself, as the ProxyCommand of
    /// the hosts that `cm ssh enable` adds.
    #[command(hide = true)]
    SshProxy {
        /// The account's id or name.
        account: String,
    },
    /// Carry the MCP connection of a task's agent on this computer to Claude Manager. The agent's
    /// own MCP settings run this; Claude Manager writes them.
    #[command(hide = true)]
    TeamTask {
        /// The task's id.
        job: String,
        /// The run's token.
        token: String,
    },
    /// Who is signed in to Claude Manager.
    #[command(subcommand)]
    Auth(AuthCommand),
    /// Check everything accounts need and suggest fixes.
    Doctor {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Print a completion script for your shell.
    Completions {
        /// The shell the script is for.
        shell: CompletionShell,
    },
}

#[derive(Debug, Args)]
pub(crate) struct AccountSettings {
    /// Number of virtual CPUs.
    #[arg(long)]
    pub(crate) cpus: Option<u32>,
    /// Memory limit, such as 4G or 4096M.
    #[arg(long)]
    pub(crate) memory: Option<String>,
    /// Disk size, such as 64G. Disks can only grow.
    #[arg(long)]
    pub(crate) disk: Option<String>,
    /// Time zone, such as Asia/Taipei.
    #[arg(long)]
    pub(crate) timezone: Option<String>,
    /// Locale, such as en_US.UTF-8.
    #[arg(long)]
    pub(crate) locale: Option<String>,
    /// blue, purple, pink, orange, yellow, green, teal, or graphite.
    #[arg(long)]
    pub(crate) color: Option<String>,
    /// Conversation sync: this account's conversations in its shared folders are shared with the other accounts and this computer. On unless turned off.
    #[arg(
        long = "conversation-sync",
        visible_alias = "sync-host-sessions",
        value_enum
    )]
    pub(crate) sync_host_sessions: Option<Switch>,
    /// The Claude Code version to hold the account to, such as 2.1.325 (2.1.325 or newer): it is installed exactly and does not update itself. latest follows the newest release and lets Claude Code update itself (the default). A change applies the next time the account starts.
    #[arg(long, value_name = "VERSION|latest")]
    pub(crate) claude_version: Option<String>,
}

/// A setting that is on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Switch {
    On,
    Off,
}

impl Switch {
    pub(crate) fn is_on(self) -> bool {
        self == Self::On
    }
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub(crate) struct Targets {
    /// Account name, number, claudeN or codexN command, or id.
    pub(crate) account: Option<String>,
    /// Every account.
    #[arg(long)]
    pub(crate) all: bool,
}

#[derive(Debug, Args)]
pub(crate) struct TerminalChoice {
    /// Use a terminal even when input or output is redirected.
    #[arg(short = 't', conflicts_with = "no_tty")]
    pub(crate) tty: bool,
    /// Never use a terminal.
    #[arg(short = 'T')]
    pub(crate) no_tty: bool,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ProxyCommand {
    /// List proxy servers.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Add a proxy server: host:port for SOCKS5, or --link with a share link or Xray outbound JSON.
    Add {
        /// Name for the proxy server.
        name: String,
        /// SOCKS5 server as host:port, such as proxy.example.com:1080 or [2001:db8::1]:1080.
        #[arg(required_unless_present = "link")]
        address: Option<String>,
        /// SOCKS5 user name; the password is asked for without showing it.
        #[arg(long)]
        user: Option<String>,
        /// Share link, such as vless://… or ss://…, or Xray outbound JSON. With - it is read from stdin or asked for without showing it, so it stays out of shell history.
        #[arg(long, value_name = "LINK", conflicts_with_all = ["address", "user"])]
        link: Option<String>,
        /// Proxy server to go through first (name or id).
        #[arg(long, value_name = "PROXY")]
        front: Option<String>,
    },
    /// Remove a proxy server that no account uses.
    Remove {
        /// The proxy server's name or id.
        name: String,
    },
    /// Look up the exit address, country, and latency through a proxy server.
    Test {
        /// The proxy server's name or id.
        name: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ComponentsCommand {
    /// List components and what is installed.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Download and install the newest version; Ctrl-C stops, and the next install resumes.
    Install {
        /// The component.
        #[arg(value_enum, default_value_t = ComponentName::Linux)]
        component: ComponentName,
    },
    /// Remove a component. Accounts keep their data.
    Remove {
        /// The component.
        #[arg(value_enum, default_value_t = ComponentName::Linux)]
        component: ComponentName,
    },
}

/// Components that can be downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ComponentName {
    Linux,
}

#[derive(Debug, Subcommand)]
pub(crate) enum FolderCommand {
    /// List shared folders.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Share a folder with accounts (all accounts when none are named).
    Add {
        /// The folder to share.
        path: PathBuf,
        /// Account to share with; repeat for more.
        #[arg(long = "account", value_name = "ACCOUNT")]
        accounts: Vec<String>,
        /// Replace shared folders inside this one; their accounts get the whole folder.
        #[arg(long)]
        replace: bool,
    },
    /// Stop sharing a folder.
    Remove {
        /// The shared folder.
        path: PathBuf,
    },
    /// Let an account only read a shared folder; every account it is shared with may change it
    /// otherwise.
    ReadOnly {
        /// The shared folder.
        path: PathBuf,
        /// The account (name, number, claudeN or codexN command, or id).
        account: String,
        /// Let the account change the folder again.
        #[arg(long)]
        off: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum AuthCommand {
    /// Show who is signed in, and whether the server can be reached.
    Status {
        /// Print JSON instead of a summary.
        #[arg(long)]
        json: bool,
    },
    /// Sign in in the browser with GitHub, Google or a passkey; without one of them, explain
    /// how to sign in.
    Login {
        /// Sign in with GitHub.
        #[arg(long, conflicts_with_all = ["google", "passkey"])]
        github: bool,
        /// Sign in with Google.
        #[arg(long, conflicts_with_all = ["github", "passkey"])]
        google: bool,
        /// Sign in with a passkey.
        #[arg(long, conflicts_with_all = ["github", "google"])]
        passkey: bool,
        /// Print the address without opening the browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Sign out of Claude Manager on this computer; running accounts stop.
    Logout,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Show every setting.
    List {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Show one setting.
    Get {
        /// The setting's name; `cm config list` shows them all.
        key: String,
    },
    /// Change one setting.
    Set {
        /// The setting's name; `cm config list` shows them all.
        key: String,
        /// The new value.
        value: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum DaemonCommand {
    /// Show details about the background service.
    Status,
    /// Stop the background service.
    Stop {
        /// Stop running accounts too.
        #[arg(long)]
        force: bool,
    },
    /// Run the background service in this terminal.
    Run {
        /// Required: the service always runs in the foreground here.
        #[arg(long, required = true)]
        foreground: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ShortcutsCommand {
    /// Show where the commands are and what a new terminal runs for each name.
    Status {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Link the commands into a folder. Files that Claude Manager didn't make are never replaced.
    Install {
        /// Folder for the commands, instead of ~/.local/bin.
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Also add the folder to PATH in your shell's startup file.
        #[arg(long)]
        add_to_path: bool,
    },
    /// Remove the commands and the PATH line that Claude Manager added.
    Uninstall,
}

#[derive(Debug, Subcommand)]
pub(crate) enum BackupCommand {
    /// Save accounts, proxy servers with their passwords, shared folders, and settings to a
    /// file encrypted with a password.
    Create {
        /// The file to write, such as settings.cmbackup.
        file: PathBuf,
        /// Replace the file if it already exists.
        #[arg(long)]
        overwrite: bool,
    },
    /// Show what a backup holds.
    Inspect {
        /// The backup file.
        file: PathBuf,
    },
    /// Restore the settings in a backup. Its accounts and proxy servers replace the same ones
    /// here; nothing else is removed.
    Restore {
        /// The backup file.
        file: PathBuf,
        /// Restore without asking first.
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum AccountArchiveCommand {
    /// Export the account's sandbox data, excluding conversations and the sign-in to Codex.
    Export {
        /// Account name, number, command, or id.
        account: String,
        /// Encrypted account file to create.
        file: PathBuf,
        /// Replace an existing archive file.
        #[arg(long)]
        overwrite: bool,
        /// Export even if worktrees of Codex stay behind.
        #[arg(long)]
        without_worktrees: bool,
    },
    /// Authenticate and inspect the complete archive without importing it.
    Inspect {
        /// Encrypted account file.
        file: PathBuf,
    },
    /// Import as a new account; an existing account UUID is never overwritten.
    Import {
        /// Encrypted account file.
        file: PathBuf,
        /// Import without asking for confirmation.
        #[arg(short, long)]
        yes: bool,
    },
}

/// Shells that completion scripts can be printed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum CompletionShell {
    Bash,
    Zsh,
    Fish,
}

impl From<CompletionShell> for clap_complete::Shell {
    fn from(shell: CompletionShell) -> Self {
        match shell {
            CompletionShell::Bash => Self::Bash,
            CompletionShell::Zsh => Self::Zsh,
            CompletionShell::Fish => Self::Fish,
        }
    }
}

/// Parses `args` with help text in `language`.
pub(crate) fn parse(args: &[OsString], language: Language) -> Result<Cli, clap::Error> {
    let bin_name = args
        .first()
        .and_then(|program| std::path::Path::new(program).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("cm");
    let matches = command(language, bin_name).try_get_matches_from(args)?;
    Cli::from_arg_matches(&matches)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn trailing_arguments_go_to_the_program() {
        let args: Vec<OsString> = ["cm", "shell", "Work", "--", "sh", "-c", "exit 7"]
            .iter()
            .map(OsString::from)
            .collect();
        let cli = parse(&args, Language::ZhTw).unwrap();
        let Some(Command::Shell {
            account, command, ..
        }) = cli.command
        else {
            panic!("expected a shell command");
        };
        assert_eq!(account, "Work");
        assert_eq!(command, ["sh", "-c", "exit 7"]);
    }

    fn parsed(args: &[&str]) -> Result<Cli, clap::Error> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args, Language::En)
    }

    fn edited_launch_options(args: &[&str]) -> Vec<String> {
        let Ok(Cli {
            command: Some(Command::Edit { launch_options, .. }),
        }) = parsed(args)
        else {
            panic!("expected an edit command");
        };
        launch_options
    }

    #[test]
    fn launch_options_are_changed_one_by_one_when_editing_an_account() {
        assert_eq!(
            edited_launch_options(&[
                "cm",
                "edit",
                "Work",
                "--launch-option",
                "chrome=on",
                "--launch-option=skip-permissions=off",
            ]),
            ["chrome=on", "skip-permissions=off"]
        );
        assert!(edited_launch_options(&["cm", "edit", "Work"]).is_empty());
        let create = parsed(&[
            "cm",
            "create",
            "Work",
            "--proxy",
            "p",
            "--launch-option",
            "chrome=on",
        ]);
        assert_eq!(
            create.unwrap_err().kind(),
            clap::error::ErrorKind::UnknownArgument
        );
    }

    #[test]
    fn creating_and_editing_take_a_claude_code_version() {
        let Ok(Cli {
            command: Some(Command::Create { settings, .. }),
        }) = parsed(&[
            "cm",
            "create",
            "Work",
            "--proxy",
            "p",
            "--claude-version",
            "2.1.325",
        ])
        else {
            panic!("expected a create command");
        };
        assert_eq!(settings.claude_version.as_deref(), Some("2.1.325"));
        let Ok(Cli {
            command: Some(Command::Edit { settings, .. }),
        }) = parsed(&["cm", "edit", "Work", "--claude-version", "latest"])
        else {
            panic!("expected an edit command");
        };
        assert_eq!(settings.claude_version.as_deref(), Some("latest"));
        let Ok(Cli {
            command: Some(Command::Edit { settings, .. }),
        }) = parsed(&["cm", "edit", "Work"])
        else {
            panic!("expected an edit command");
        };
        assert_eq!(settings.claude_version, None);
    }

    #[test]
    fn claude_and_codex_are_named_when_creating_and_one_at_a_time_when_editing() {
        use clap::error::ErrorKind;
        let made_with = |args: &[&str]| -> Result<Vec<Provider>, ErrorKind> {
            let args = [&["cm", "create", "Work", "--proxy", "p"][..], args].concat();
            match parsed(&args).map_err(|error| error.kind())?.command {
                Some(Command::Create { with, .. }) => Ok(with),
                other => panic!("expected a create command, got {other:?}"),
            }
        };
        assert_eq!(made_with(&[]), Ok(Vec::new()));
        assert_eq!(
            made_with(&["--with", "claude", "--with", "codex"]),
            Ok(Provider::ALL.to_vec())
        );
        assert_eq!(
            made_with(&["--with", "Codex"]),
            Err(ErrorKind::InvalidValue)
        );

        type Edited = (Option<Provider>, Option<Provider>, Option<String>);
        let edited = |args: &[&str]| -> Result<Edited, ErrorKind> {
            let args = [&["cm", "edit", "Work"][..], args].concat();
            match parsed(&args).map_err(|error| error.kind())?.command {
                Some(Command::Edit {
                    add,
                    remove,
                    confirm,
                    ..
                }) => Ok((add, remove, confirm)),
                other => panic!("expected an edit command, got {other:?}"),
            }
        };
        let (claude, codex) = (Some(Provider::Claude), Some(Provider::Codex));
        assert_eq!(edited(&[]), Ok((None, None, None)));
        assert_eq!(edited(&["--add", "codex"]), Ok((codex, None, None)));
        assert_eq!(
            edited(&["--remove", "claude", "--confirm", "claude2"]),
            Ok((None, claude, Some("claude2".into())))
        );
        for (args, problem) in [
            (
                &["--add", "codex", "--remove", "claude"][..],
                ErrorKind::ArgumentConflict,
            ),
            (&["--confirm", "codex2"], ErrorKind::MissingRequiredArgument),
            (&["--add", "other"], ErrorKind::InvalidValue),
        ] {
            assert_eq!(edited(args), Err(problem), "{args:?}");
        }
    }

    fn edited_task_limit(args: &[&str]) -> Option<cm_proto::TaskLimitChange> {
        let Ok(Cli {
            command: Some(Command::Edit { task_limit, .. }),
        }) = parsed(args)
        else {
            panic!("expected an edit command");
        };
        task_limit
    }

    #[test]
    fn the_task_limit_is_automatic_or_a_number_up_to_1024() {
        use cm_proto::TaskLimitChange;
        assert_eq!(
            edited_task_limit(&["cm", "edit", "Work", "--task-limit", "1024"]),
            Some(TaskLimitChange::Set(1024))
        );
        assert_eq!(
            edited_task_limit(&["cm", "edit", "Work", "--task-limit", "3"]),
            Some(TaskLimitChange::Set(3))
        );
        assert_eq!(
            edited_task_limit(&["cm", "edit", "Work", "--task-limit", "auto"]),
            Some(TaskLimitChange::Auto)
        );
        assert_eq!(edited_task_limit(&["cm", "edit", "Work"]), None);
        for bad in ["0", "1025", "many", ""] {
            let refused = parsed(&["cm", "edit", "Work", "--task-limit", bad]).unwrap_err();
            assert_eq!(
                refused.kind(),
                clap::error::ErrorKind::ValueValidation,
                "{bad}"
            );
        }
    }

    fn edited_lan_access(args: &[&str]) -> Option<Switch> {
        let Ok(Cli {
            command: Some(Command::Edit { lan_access, .. }),
        }) = parsed(args)
        else {
            panic!("expected an edit command");
        };
        lan_access
    }

    #[test]
    fn lan_access_is_switched_on_and_off_by_editing_an_account() {
        assert_eq!(
            edited_lan_access(&["cm", "edit", "Work", "--lan-access", "on"]),
            Some(Switch::On)
        );
        assert_eq!(
            edited_lan_access(&["cm", "edit", "Work", "--lan-access", "off"]),
            Some(Switch::Off)
        );
        assert_eq!(edited_lan_access(&["cm", "edit", "Work"]), None);
        let unknown = parsed(&["cm", "edit", "Work", "--lan-access", "yes"]).unwrap_err();
        assert_eq!(unknown.kind(), clap::error::ErrorKind::InvalidValue);
        // New accounts never start with it.
        let create = parsed(&["cm", "create", "Work", "--proxy", "p", "--lan-access", "on"]);
        assert_eq!(
            create.unwrap_err().kind(),
            clap::error::ErrorKind::UnknownArgument
        );
    }

    /// Name, address, user, and link of a parsed `cm proxy add`.
    type ProxyAdd = (String, Option<String>, Option<String>, Option<String>);

    fn proxy_add(args: &[&str]) -> Result<ProxyAdd, clap::error::ErrorKind> {
        let mut argv = vec!["cm", "proxy", "add"];
        argv.extend_from_slice(args);
        match parsed(&argv) {
            Ok(Cli {
                command:
                    Some(Command::Proxy(ProxyCommand::Add {
                        name,
                        address,
                        user,
                        link,
                        ..
                    })),
            }) => Ok((name, address, user, link)),
            Ok(other) => panic!("expected proxy add, got {other:?}"),
            Err(error) => Err(error.kind()),
        }
    }

    #[test]
    fn a_proxy_is_added_from_an_address_or_from_a_link() {
        assert_eq!(
            proxy_add(&["home", "192.0.2.1:1080", "--user", "alice"]),
            Ok((
                "home".into(),
                Some("192.0.2.1:1080".into()),
                Some("alice".into()),
                None
            ))
        );
        assert_eq!(
            proxy_add(&["tokyo", "--link", "-"]),
            Ok(("tokyo".into(), None, None, Some("-".into())))
        );
        assert_eq!(
            proxy_add(&["tokyo", "--link", "vless://id@example.com:443"]),
            Ok((
                "tokyo".into(),
                None,
                None,
                Some("vless://id@example.com:443".into())
            ))
        );
    }

    #[test]
    fn a_link_stands_alone() {
        use clap::error::ErrorKind;
        assert_eq!(
            proxy_add(&["tokyo"]),
            Err(ErrorKind::MissingRequiredArgument)
        );
        assert_eq!(
            proxy_add(&["tokyo", "--user", "alice"]),
            Err(ErrorKind::MissingRequiredArgument)
        );
        assert_eq!(
            proxy_add(&["tokyo", "192.0.2.1:1080", "--link", "-"]),
            Err(ErrorKind::ArgumentConflict)
        );
        assert_eq!(
            proxy_add(&["tokyo", "--link", "-", "--user", "alice"]),
            Err(ErrorKind::ArgumentConflict)
        );
    }

    #[test]
    fn a_proxy_goes_through_another_one_only_when_asked() {
        for (args, expected) in [
            (&["exit", "192.0.2.1:1080"][..], None),
            (
                &["exit", "192.0.2.1:1080", "--front", "Tokyo"],
                Some("Tokyo"),
            ),
            (&["exit", "--link", "-"], None),
            (&["exit", "--link", "-", "--front", "Tokyo"], Some("Tokyo")),
        ] {
            let mut argv = vec!["cm", "proxy", "add"];
            argv.extend_from_slice(args);
            let Ok(Cli {
                command: Some(Command::Proxy(ProxyCommand::Add { front, .. })),
            }) = parsed(&argv)
            else {
                panic!("expected proxy add");
            };
            assert_eq!(front.as_deref(), expected, "{args:?}");
        }
    }
}
