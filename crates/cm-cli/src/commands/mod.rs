//! One module per group of commands. Each returns the process exit status.

mod account_archive;
mod accounts;
mod auth;
mod backup;
mod backup_report;
mod completions;
mod components;
mod config;
mod daemon;
mod doctor;
mod folders;
mod guard;
mod launch_options;
mod logs;
mod mcp;
mod plugin_install;
mod plugin_mcp;
mod plugin_panel;
mod plugins;
mod ports;
mod providers;
mod proxies;
mod proxy_link;
mod session;
mod sharing;
mod shortcuts;
mod ssh;
mod ssh_proxy;
mod status;
mod team_task;
mod web_sign_in;

use crate::app::{App, Failure};
use crate::cli::{Command, TerminalChoice};

pub(crate) use session::run_shortcut;

pub(crate) async fn run(app: &mut App, command: Option<Command>) -> Result<i32, Failure> {
    let Some(command) = command else {
        return status::overview(app, true).await;
    };
    match command {
        Command::Status => status::overview(app, false).await,
        Command::List { json } => accounts::list(app, json).await,
        Command::Create {
            name,
            proxy,
            with,
            settings,
        } => accounts::create(app, name, &proxy, &with, &settings).await,
        Command::Edit {
            account,
            name,
            proxy,
            add,
            remove,
            confirm,
            settings,
            lan_access,
            launch_options,
            task_limit,
        } => {
            let removal = remove.map(|provider| providers::Change::Remove { provider, confirm });
            let changes = accounts::Changes {
                name,
                proxy,
                provider: add.map(providers::Change::Add).or(removal),
                lan_access,
                launch_options,
                task_limit,
            };
            accounts::edit(app, &account, &settings, changes).await
        }
        Command::Delete {
            account,
            confirm,
            delete_proxy,
        } => accounts::delete(app, &account, confirm, delete_proxy).await,
        Command::Start(targets) => accounts::start(app, &targets).await,
        Command::Stop { targets, force } => accounts::stop(app, &targets, force).await,
        Command::Restart(targets) => accounts::restart(app, &targets).await,
        Command::Shell {
            account,
            terminal,
            command,
        } => {
            let argv = (!command.is_empty()).then_some(command);
            session::shell(app, &account, argv, terminal_override(&terminal)).await
        }
        Command::Claude {
            account,
            terminal,
            args,
        } => session::claude(app, &account, args, terminal_override(&terminal)).await,
        Command::Codex {
            account,
            terminal,
            args,
        } => session::codex(app, &account, args, terminal_override(&terminal)).await,
        Command::Proxy(command) => proxies::run(app, command).await,
        Command::Folder(command) => folders::run(app, command).await,
        Command::Config(command) => config::run(app, command).await,
        Command::Logs { follow, lines } => logs::run(app, lines, follow).await,
        Command::Daemon(command) => daemon::run(app, command).await,
        Command::Shortcuts(command) => shortcuts::run(app, command).await,
        Command::AccountArchive(command) => account_archive::run(app, command).await,
        Command::Backup(command) => backup::run(app, command).await,
        Command::Components(command) => components::run(app, command).await,
        Command::Guard(command) => guard::run(app, command).await,
        Command::Mcp(command) => mcp::run(app, command).await,
        Command::Port(command) => ports::run(app, command).await,
        Command::Ssh(command) => ssh::run(app, command).await,
        Command::Plugins(command) => plugins::run(app, command).await,
        Command::SshProxy { account } => ssh_proxy::run(app, &account).await,
        Command::TeamTask { job, token } => team_task::run(app, &job, &token).await,
        Command::Auth(command) => auth::run(app, command).await,
        Command::Doctor { json } => doctor::run(app, json).await,
        Command::Completions { shell } => completions::run(shell).await,
    }
}

fn terminal_override(choice: &TerminalChoice) -> Option<bool> {
    if choice.tty {
        Some(true)
    } else if choice.no_tty {
        Some(false)
    } else {
        None
    }
}
