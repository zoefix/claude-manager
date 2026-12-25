//! The cm command line tool and the claudeN and codexN shortcuts.
//!
//! Exit status: a session's own status passes through (a signal becomes 128 + its number);
//! 125 means Claude Manager itself failed, 126 that the program cannot run, and 127 that it
//! was not found.

mod app;
mod cli;
mod clipboard;
mod commands;
mod i18n;
mod labels;
mod output;
mod relay;
mod signals;
mod terminal;
mod units;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use cm_model::{Provider, Slot, parse_command};

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::Cli;
use crate::output::{print_error, print_problem};

fn main() -> ExitCode {
    #[cfg(windows)]
    std::hint::black_box(cm_platform::COMMAND_MARKER);
    // From an elevated terminal, what cm and the daemon it starts create would belong to the
    // Administrators group; the daemon accepts only the person's own. Failing here, the daemon
    // still sets its own, so cm goes on.
    #[cfg(windows)]
    let _ = cm_platform::own_new_files();
    terminal::restore_terminal_on_panic();
    let args: Vec<OsString> = std::env::args_os().collect();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("cm: {error}");
            return ExitCode::from(MANAGER_ERROR as u8);
        }
    };
    let status = runtime.block_on(run(args));
    // Do not wait for a thread still blocked reading the terminal.
    runtime.shutdown_background();
    ExitCode::from(u8::try_from(status).unwrap_or(u8::MAX))
}

async fn run(args: Vec<OsString>) -> i32 {
    let shortcut = program_name(&args).and_then(|program| shortcut_of(&program));
    let command = match shortcut {
        Some(_) => None,
        None => match parse(&args).await {
            Ok(cli) => Some(cli.command),
            Err(status) => return status,
        },
    };
    let mut app = match App::new() {
        Ok(app) => app,
        Err(failure) => return report(&i18n::Texts::new(i18n::system_language()), failure),
    };
    let result = match (shortcut, command) {
        (Some((provider, slot)), _) => {
            let rest = args
                .iter()
                .skip(1)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            commands::run_shortcut(&mut app, provider, slot, rest).await
        }
        (None, command) => commands::run(&mut app, command.flatten()).await,
    };
    match result {
        Ok(status) => status,
        Err(failure) => report(&app.texts(), failure),
    }
}

/// Parses the command line in the Mac's language. Help and usage errors switch to the
/// language the user picked when a running daemon can say which.
async fn parse(args: &[OsString]) -> Result<Cli, i32> {
    let system = i18n::system_language();
    let error = match cli::parse(args, system) {
        Ok(cli) => return Ok(cli),
        Err(error) => error,
    };
    let preferred = i18n::preferred_language().await.unwrap_or(system);
    let error = if preferred == system {
        error
    } else {
        cli::parse(args, preferred).err().unwrap_or(error)
    };
    let _ = error.print();
    Err(error.exit_code())
}

/// The name cm was started under: argv[0], which for `claude2` is the symlink's name.
#[cfg(unix)]
fn program_name(args: &[OsString]) -> Option<OsString> {
    args.first().cloned()
}

/// The name cm was started under. On Windows `claude2` is a copy of cm named `claude2.exe`, so
/// the program's own file says which; argv[0] is only what the caller chose to pass.
#[cfg(windows)]
fn program_name(args: &[OsString]) -> Option<OsString> {
    let program = std::env::current_exe()
        .ok()
        .map(std::path::PathBuf::into_os_string)
        .or_else(|| args.first().cloned())?;
    Some(command_name(program.to_str()?).into())
}

/// The command a Windows program file stands for: `claude2` for `C:\bin\CLAUDE2.EXE`.
#[cfg(any(windows, test))]
fn command_name(program: &str) -> String {
    let file = program.rsplit(['\\', '/', ':']).next().unwrap_or(program);
    let file = file.to_ascii_lowercase();
    match file.strip_suffix(".exe") {
        Some(name) => name.to_owned(),
        None => file,
    }
}

/// `claude2` (as a symlink to cm) means `cm claude 2`, and `codex2` means `cm codex 2`.
fn shortcut_of(program: &OsString) -> Option<(Provider, Slot)> {
    let name = Path::new(program).file_name()?.to_str()?;
    parse_command(name).filter(|(provider, _)| name.starts_with(provider.as_str()))
}

fn report(texts: &i18n::Texts, failure: Failure) -> i32 {
    match failure {
        Failure::Api(error) => {
            print_error(*texts, &error);
            MANAGER_ERROR
        }
        Failure::Message(message) => {
            print_problem(*texts, &message);
            MANAGER_ERROR
        }
        Failure::Exit(status) => status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_shortcut_names() {
        let opened = |name: &str| shortcut_of(&OsString::from(name));
        let slot = |name: &str| opened(name).map(|(_, slot)| slot.get());
        assert_eq!(slot("claude2"), Some(2));
        assert_eq!(slot("/Users/me/.local/bin/claude12"), Some(12));
        assert_eq!(slot("cm"), None);
        assert_eq!(slot("claude"), None);
        assert_eq!(slot("claude0"), None);
        assert_eq!(slot("Claude2"), None);
        assert_eq!(slot("claude2x"), None);

        let second = Slot::new(2);
        for provider in Provider::ALL {
            let name = format!("/Users/me/.local/bin/{provider}2");
            assert_eq!(opened(&name), second.map(|slot| (provider, slot)));
        }
        for other in ["codex", "codex0", "Codex2", "codex2x"] {
            assert_eq!(opened(other), None, "{other}");
        }
    }

    #[test]
    fn windows_program_files_name_their_command() {
        let opened = |program: &str| shortcut_of(&command_name(program).into());
        let slot = |program: &str| opened(program).map(|(_, slot)| slot.get());
        assert_eq!(
            command_name(r"C:\Users\me\.local\bin\CLAUDE2.EXE"),
            "claude2"
        );
        assert_eq!(command_name("claude2.exe"), "claude2");
        assert_eq!(command_name("C:/tools/Cm.Exe"), "cm");
        assert_eq!(command_name(r"C:claude3.exe"), "claude3");
        assert_eq!(command_name("claude4"), "claude4");
        assert_eq!(slot(r"C:\x\claude12.exe"), Some(12));
        assert_eq!(slot("CLAUDE2.EXE"), Some(2));
        assert_eq!(slot(r"C:\x\cm.exe"), None);
        assert_eq!(slot(r"C:\x\claude.exe"), None);
        assert_eq!(slot(r"C:\x\claude2.exe.bak"), None);
        assert_eq!(slot(r"C:\x\claude2x.exe"), None);
        let codex = opened(r"C:\Users\me\.local\bin\CODEX2.EXE");
        assert_eq!(codex, Slot::new(2).map(|slot| (Provider::Codex, slot)));
    }
}
