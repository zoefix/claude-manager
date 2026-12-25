//! The shell commands run in: the user's login shell on macOS, PowerShell on Windows.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

use tokio::process::{Child, Command};

/// How the scheduler treats a command and everything it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Priority {
    Normal,
    /// Builds, test suites and package installs, so they do not crowd out the user's own work.
    Low,
}

#[cfg(not(windows))]
const NICE: &str = "/usr/bin/nice";
/// How much lower `nice` puts low-priority commands.
#[cfg(not(windows))]
const NICENESS: &str = "10";

/// The program and arguments that run `script`; start it with [`spawn_shell`].
pub(crate) fn shell_command(script: &str, priority: Priority) -> Command {
    let (program, arguments) = invocation(script);
    let arguments = arguments.into_iter().map(Into::into).collect();
    at_priority(program, arguments, priority)
}

/// `program`, niced when it is to run at low priority (Windows lowers it once started).
pub(super) fn at_priority(
    program: PathBuf,
    arguments: Vec<OsString>,
    priority: Priority,
) -> Command {
    #[cfg(not(windows))]
    if priority == Priority::Low {
        if std::path::Path::new(NICE).is_file() {
            // `nice` execs the shell: the process, its group and its pid stay the same.
            let mut command = Command::new(NICE);
            command.args(["-n", NICENESS]).arg(program).args(arguments);
            return command;
        }
        tracing::warn!("{NICE} is missing; a build runs at normal priority");
    }
    #[cfg(windows)]
    let _ = priority;
    let mut command = Command::new(program);
    command.args(arguments);
    command
}

/// Starts a command from [`shell_command`] with only its standard streams. On Windows a
/// low-priority one goes below normal priority at once, long before PowerShell has started
/// anything, which then inherits it.
pub(crate) fn spawn_shell(command: &mut Command, priority: Priority) -> io::Result<Child> {
    let child = cm_platform::spawn_child(command)?;
    #[cfg(windows)]
    if priority == Priority::Low
        && let Err(error) = crate::platform::lower_priority(&child)
    {
        tracing::warn!(%error, "a build runs at normal priority");
    }
    #[cfg(not(windows))]
    let _ = priority;
    Ok(child)
}

/// How commands run here, for the tool descriptions.
pub(crate) fn shell_name() -> String {
    let (program, _) = invocation("");
    let name = program
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if cfg!(windows) {
        format!("PowerShell ({name})")
    } else {
        name
    }
}

#[cfg(not(windows))]
fn invocation(script: &str) -> (PathBuf, Vec<String>) {
    // The daemon already gives us the login shell's environment, so no `-l`: it would only
    // add start-up time to every command.
    let shell = cm_platform::login_shell().unwrap_or_else(|| PathBuf::from("/bin/zsh"));
    (shell, vec!["-c".to_owned(), script.to_owned()])
}

/// UTF-8 output whatever the console code page, and no progress records on stdout.
#[cfg(windows)]
pub(super) const POWERSHELL_PRELUDE: &str = "$ProgressPreference='SilentlyContinue';\
    [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false);\
    $OutputEncoding=[Console]::OutputEncoding;";

#[cfg(windows)]
fn invocation(script: &str) -> (PathBuf, Vec<String>) {
    use base64::Engine;

    let utf16: Vec<u8> = format!("{POWERSHELL_PRELUDE}\n{script}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let arguments = [
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
    ]
    .iter()
    .map(|argument| (*argument).to_owned())
    .chain(std::iter::once(encoded))
    .collect();
    (powershell(), arguments)
}

/// PowerShell 7 when installed, else Windows PowerShell, which every Windows has.
#[cfg(windows)]
fn powershell() -> PathBuf {
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|folder| folder.join("pwsh.exe"))
            .find(|candidate| candidate.is_file())
    });
    on_path.unwrap_or_else(|| {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
    })
}

/// Stops a process started in its own group (Unix) and everything it started.
pub(crate) fn kill_tree(pid: u32, is_forceful: bool) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;

        let Ok(group) = i32::try_from(pid) else {
            return;
        };
        let signal = if is_forceful {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        };
        let _ = killpg(Pid::from_raw(group), signal);
    }
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new(system_tool("taskkill.exe"));
        command.args(["/T", "/PID", &pid.to_string()]);
        if is_forceful {
            command.arg("/F");
        }
        let _ = cm_platform::std_child_output(&mut command);
    }
}

/// Interrupts a process group as Ctrl+C would (Unix). Windows has no equivalent for a process
/// without our console, so it gets a polite stop instead.
pub(crate) fn interrupt_tree(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;

        if let Ok(group) = i32::try_from(pid) {
            let _ = killpg(Pid::from_raw(group), Signal::SIGINT);
        }
    }
    #[cfg(windows)]
    kill_tree(pid, false);
}

/// Whether the group `pid` led still has members after it ended (Unix; on Windows the
/// connection's job object ends what is left).
pub(crate) fn group_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        cm_platform::group_exists(pid)
    }
    #[cfg(windows)]
    {
        let _ = pid;
        false
    }
}

/// Whether a process still exists.
pub(crate) fn is_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        use nix::sys::signal::kill;
        use nix::unistd::Pid;

        i32::try_from(pid).is_ok_and(|pid| kill(Pid::from_raw(pid), None).is_ok())
    }
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new(system_tool("tasklist.exe"));
        command.args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]);
        cm_platform::std_child_output(&mut command)
            .map(|output| String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\"")))
            .unwrap_or(false)
    }
}

#[cfg(windows)]
fn system_tool(name: &str) -> PathBuf {
    cm_platform::command_prompt()
        .ok()
        .and_then(|cmd| cmd.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_scripts_in_the_login_shell() {
        let output = spawn_shell(
            shell_command("printf '%s' \"$((6 * 7))\"", Priority::Normal)
                .stdout(std::process::Stdio::piped())
                .stdin(std::process::Stdio::null()),
            Priority::Normal,
        )
        .unwrap()
        .wait_with_output()
        .await
        .unwrap();
        assert_eq!(output.stdout, b"42");
        assert!(!shell_name().is_empty());
    }
}
