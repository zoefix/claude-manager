//! `cm ssh`: letting this computer's own `ssh` reach accounts, as in `ssh claude1`.

use cm_proto::catalog::describe;
use cm_proto::method;
use cm_proto::{ApiError, ErrorCode, InstanceTarget, InstanceView, SshAccess, SshAccessState};

use super::accounts;
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::{SshCommand, Targets};
use crate::i18n::Texts;
use crate::labels;
use crate::output::{BAD, BOLD, DIM, GOOD, Table, print_error};

pub(crate) async fn run(app: &mut App, command: SshCommand) -> Result<i32, Failure> {
    match command {
        SshCommand::List { json } => list(app, json).await,
        SshCommand::Enable(targets) => switch(app, &targets, true).await,
        SshCommand::Disable(targets) => switch(app, &targets, false).await,
        SshCommand::Test { account } => test(app, &account).await,
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let accesses = app.call::<method::SshList>(()).await?;
    if json {
        let text = serde_json::to_string_pretty(&accesses)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
        return Ok(0);
    }
    if accesses.is_empty() {
        println!("{}", app.texts().get("list.empty"));
        return Ok(0);
    }
    let instances = app.call::<method::InstanceList>(()).await?;
    let texts = app.texts();
    let table = access_table(texts, &accesses, |access| name_of(&instances, access));
    anstream::print!("{}", table.render());
    let manager = app.manager_command().await;
    let texts = app.texts();
    for hint in hints(texts, &accesses, &manager) {
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
    Ok(0)
}

fn name_of(instances: &[InstanceView], access: &SshAccess) -> String {
    instances
        .iter()
        .find(|view| view.instance.id == access.instance_id)
        .map_or_else(
            || access.alias.clone(),
            |view| view.instance.name.to_string(),
        )
}

fn access_table(
    texts: Texts,
    accesses: &[SshAccess],
    name_of: impl Fn(&SshAccess) -> String,
) -> Table {
    let headers = ["list.account", "ssh.host", "ssh.connect", "list.status"]
        .iter()
        .map(|key| texts.get(key).to_owned())
        .collect();
    let mut table = Table::new(headers);
    for access in accesses {
        table.push(vec![
            name_of(access),
            access.alias.clone(),
            if access.enabled {
                access.command.clone()
            } else {
                "—".to_owned()
            },
            labels::ssh_state(texts, access),
        ]);
    }
    table
}

/// What to do next, one line each: how to fix each problem, then how to turn access on or
/// start a stopped account.
fn hints(texts: Texts, accesses: &[SshAccess], manager: &str) -> Vec<String> {
    let mut hints: Vec<String> = Vec::new();
    for problem in accesses.iter().filter_map(|access| access.problem.as_ref()) {
        let hint = describe(problem, texts.language()).hint;
        if !hint.is_empty() && !hints.contains(&hint) {
            hints.push(hint);
        }
    }
    if accesses.iter().all(|access| !access.enabled) {
        hints.push(texts.format("ssh.hint.enable", &[("manager", &manager)]));
    }
    if accesses
        .iter()
        .any(|access| access.state == SshAccessState::Stopped)
    {
        hints.push(texts.format("ssh.hint.start", &[("manager", &manager)]));
    }
    hints
}

/// Turns access on or off for the targets. With `--all`, one account's failure does not stop
/// the rest; a count follows at the end.
async fn switch(app: &mut App, targets: &Targets, enable: bool) -> Result<i32, Failure> {
    let accounts = accounts::targets_of(app, targets).await?;
    if accounts.is_empty() {
        println!("{}", app.texts().get("list.empty"));
        return Ok(0);
    }
    let mut done = 0;
    for view in &accounts {
        match switch_one(app, view, enable).await {
            Ok(access) => {
                done += 1;
                print_switched(app, view, &access, enable).await;
            }
            // Without the background service every further account fails the same way.
            Err(Failure::Api(error)) if targets.all && error.code != ErrorCode::Disconnected => {
                anstream::eprintln!("{BOLD}{}{BOLD:#}", view.instance.name);
                print_error(app.texts(), &error);
            }
            Err(failure) => return Err(failure),
        }
    }
    if targets.all {
        let key = if enable {
            "ssh.enabled_count"
        } else {
            "ssh.disabled_count"
        };
        println!(
            "{}",
            app.texts()
                .format(key, &[("done", &done), ("total", &accounts.len())])
        );
    }
    if done == accounts.len() {
        Ok(0)
    } else {
        Err(Failure::Exit(MANAGER_ERROR))
    }
}

/// Access that was turned on but cannot work counts as a failure, with its reason.
async fn switch_one(
    app: &mut App,
    view: &InstanceView,
    enable: bool,
) -> Result<SshAccess, Failure> {
    let target = InstanceTarget {
        instance: view.instance.id.to_string(),
    };
    let access = if enable {
        app.call::<method::SshEnable>(target).await?
    } else {
        app.call::<method::SshDisable>(target).await?
    };
    match access.problem {
        Some(problem) if enable && access.state == SshAccessState::Error => {
            Err(Failure::Api(problem))
        }
        _ => Ok(access),
    }
}

async fn print_switched(app: &mut App, view: &InstanceView, access: &SshAccess, enable: bool) {
    let key = if enable {
        "ssh.enabled"
    } else {
        "ssh.disabled"
    };
    println!(
        "{}",
        app.texts().format(
            key,
            &[("name", &view.instance.name), ("command", &access.command)]
        )
    );
    if enable && access.state == SshAccessState::Stopped {
        let manager = app.manager_command().await;
        let hint = app.texts().format(
            "ssh.start_first",
            &[
                ("name", &view.instance.name),
                ("manager", &manager),
                ("command", &view.instance.command()),
            ],
        );
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
}

/// Exit status 0 when `ssh` signed in, 1 when it could not.
async fn test(app: &mut App, account: &str) -> Result<i32, Failure> {
    let view = accounts::get(app, account).await?;
    let result = app
        .call::<method::SshTest>(InstanceTarget {
            instance: view.instance.id.to_string(),
        })
        .await?;
    let texts = app.texts();
    let name = &view.instance.name;
    if result.is_reachable {
        let text = texts.format("ssh.test.ok", &[("name", name)]);
        anstream::println!("{GOOD}✓{GOOD:#} {text}");
        return Ok(0);
    }
    let detail = result.detail.as_deref().map(printable).unwrap_or_default();
    let text = if detail.is_empty() {
        texts.format("ssh.test.failed", &[("name", name)])
    } else {
        texts.format(
            "ssh.test.failed_because",
            &[("name", name), ("detail", &detail)],
        )
    };
    anstream::println!("{BAD}✗{BAD:#} {text}");
    Ok(1)
}

/// What `ssh` printed, which the account's Linux can influence, without anything a terminal
/// would act on.
fn printable(detail: &str) -> String {
    detail
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    const WORK: &str = "01920000-0000-7000-8000-000000000001";
    const PLAY: &str = "01920000-0000-7000-8000-000000000002";

    fn access(id: &str, alias: &str, state: SshAccessState) -> SshAccess {
        SshAccess {
            instance_id: id.parse().unwrap(),
            alias: alias.to_owned(),
            command: format!("ssh {alias}"),
            user: "claude".to_owned(),
            enabled: state != SshAccessState::Disabled,
            state,
            problem: None,
        }
    }

    fn conflict(id: &str, alias: &str) -> SshAccess {
        SshAccess {
            problem: Some(
                ApiError::new(ErrorCode::SshAliasConflict, "taken").with_param("alias", alias),
            ),
            ..access(id, alias, SshAccessState::Error)
        }
    }

    fn rendered(texts: Texts, accesses: &[SshAccess]) -> Vec<String> {
        let table = access_table(texts, accesses, |access| {
            if access.alias == "claude1" {
                "Work".to_owned()
            } else {
                "Play".to_owned()
            }
        });
        anstream::adapter::strip_str(&table.render())
            .to_string()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_table_shows_each_state_and_a_command_only_when_access_is_on() {
        let texts = Texts::new(Language::En);
        let lines = rendered(
            texts,
            &[
                access(WORK, "claude1", SshAccessState::Ready),
                access(PLAY, "claude2", SshAccessState::Disabled),
            ],
        );
        assert_eq!(lines[0], "ACCOUNT  SSH HOST  CONNECT WITH  STATUS");
        assert_eq!(lines[1], "Work     claude1   ssh claude1   Ready");
        assert_eq!(lines[2], "Play     claude2   —             Off");

        let lines = rendered(
            texts,
            &[
                access(WORK, "claude1", SshAccessState::Stopped),
                conflict(PLAY, "claude2"),
            ],
        );
        assert_eq!(lines[1], "Work     claude1   ssh claude1   Account stopped");
        assert_eq!(
            lines[2],
            "Play     claude2   ssh claude2   Problem: Your SSH settings already have a host named claude2"
        );
    }

    #[test]
    fn the_table_speaks_chinese_too() {
        let lines = rendered(
            Texts::new(Language::ZhTw),
            &[
                access(WORK, "claude1", SshAccessState::Ready),
                access(PLAY, "claude2", SshAccessState::Disabled),
            ],
        );
        assert_eq!(lines[0], "帳號  SSH 主機  連線指令     狀態");
        assert_eq!(lines[1], "Work  claude1   ssh claude1  可連線");
        assert_eq!(lines[2], "Play  claude2   —            未開啟");
    }

    #[test]
    fn hints_say_what_to_do_next() {
        let texts = Texts::new(Language::En);
        let all_off = [access(WORK, "claude1", SshAccessState::Disabled)];
        assert_eq!(
            hints(texts, &all_off, "cm"),
            ["Turn it on for an account with `cm ssh enable <account>`."]
        );

        let ready = [access(WORK, "claude1", SshAccessState::Ready)];
        assert!(hints(texts, &ready, "cm").is_empty());

        let stopped = [access(WORK, "claude1", SshAccessState::Stopped)];
        let lines = hints(texts, &stopped, "claude-manager");
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].contains("claude-manager start <account>"),
            "{lines:?}"
        );

        // The same problem is explained once, however many accounts have it.
        let broken = [conflict(WORK, "claude1"), conflict(PLAY, "claude1")];
        let lines = hints(texts, &broken, "cm");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("Host claude1"), "{lines:?}");
    }

    #[test]
    fn what_ssh_printed_cannot_drive_the_terminal() {
        assert_eq!(
            printable("  Permission denied (publickey).\r\n"),
            "Permission denied (publickey)."
        );
        assert_eq!(printable("\u{1b}[2Jgone\u{7}"), "[2Jgone");
        assert_eq!(printable("\n\t"), "");
    }
}
