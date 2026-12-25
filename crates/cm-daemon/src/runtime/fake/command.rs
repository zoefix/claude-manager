//! Turning a session request into a host command line and environment.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_model::{Instance, Provider};
use cm_proto::Program;

use crate::region::todays_name;
use crate::runtime::SessionRequest;

const SESSION_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const DEFAULT_TERM: &str = "xterm-256color";
/// Stands in for Claude Code: prints the `CLAUDE_CODE_*` variables it got, as assignments in
/// front, then its arguments, and exits.
const FAKE_CLAUDE: &str = r#"env | sort | while IFS= read -r variable; do case $variable in CLAUDE_CODE_*) printf '%s ' "$variable" ;; esac; done; printf 'fake claude'; for argument in "$@"; do printf ' %s' "$argument"; done; printf '\n'"#;

/// Stands in for Codex's own program where the account has Codex: prints its arguments, and exits.
const FAKE_CODEX: &str =
    r#"printf 'fake codex'; for argument in "$@"; do printf ' %s' "$argument"; done; printf '\n'"#;

/// The task's `task` server, for a scripted `claude`.
const SCRIPTED_TASK_SERVER: &str = "FAKE_CLAUDE_TASK_SERVER";

/// A program ready to start on the Mac.
pub(super) struct PreparedCommand {
    /// The executable, or why the command cannot run.
    pub(super) program: Result<PathBuf, Unrunnable>,
    pub(super) name: String,
    pub(super) args: Vec<String>,
    pub(super) cwd: PathBuf,
    pub(super) env: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unrunnable {
    NotFound,
    NotExecutable,
}

impl Unrunnable {
    /// The exit status a shell reports in the same situation.
    pub(super) fn exit_code(self) -> i32 {
        match self {
            Self::NotFound => 127,
            Self::NotExecutable => 126,
        }
    }

    pub(super) fn message(self, name: &str) -> String {
        match self {
            Self::NotFound => format!("cm: {name}: command not found\n"),
            Self::NotExecutable => format!("cm: {name}: permission denied\n"),
        }
    }
}

/// `scripted_claude` replaces the built-in stand-in for `claude` while it is an executable file.
pub(super) fn prepare(
    instance: &Instance,
    request: &SessionRequest,
    scripted_claude: Option<&Path>,
) -> PreparedCommand {
    let (mut argv, launch_env): (Vec<String>, _) = match &request.program {
        // Launch options as a real account adds them, so the fake prints what Claude would get.
        Program::Claude { args } => {
            let launch = crate::claude_launch::with_options(
                args.clone(),
                &instance.claude_options,
                request.surface(),
            );
            let mut env = launch.env;
            let program: Vec<String> =
                match scripted_claude.filter(|program| check_executable(program).is_ok()) {
                    Some(program) => {
                        // What a real account's MCP configuration would name, for the test to
                        // reach the task's own tools.
                        if let Some(server) = &request.task_tools {
                            env.push((SCRIPTED_TASK_SERVER.to_owned(), server.clone()));
                        }
                        vec![program.display().to_string()]
                    }
                    None => ["/bin/sh", "-c", FAKE_CLAUDE, "claude"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                };
            let argv = program.into_iter().chain(launch.args).collect();
            (argv, env)
        }
        Program::Shell { argv: Some(argv) }
            if instance.has_codex && request.program.provider() == Some(Provider::Codex) =>
        {
            let stand_in = ["/bin/sh", "-c", FAKE_CODEX].map(str::to_owned);
            let argv = stand_in.into_iter().chain(argv.iter().cloned()).collect();
            (argv, Vec::new())
        }
        Program::Shell { argv: Some(argv) } if !argv.is_empty() => (argv.clone(), Vec::new()),
        Program::Shell { .. } => (vec![login_shell()], Vec::new()),
    };
    let name = argv.remove(0);
    let cwd = PathBuf::from(&request.cwd);
    PreparedCommand {
        program: resolve(&name, &cwd),
        name,
        args: argv,
        env: environment(instance, request, launch_env),
        cwd,
    }
}

fn login_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| Path::new(shell).is_absolute())
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// The session's own variables come after `launch`'s, so that they win.
fn environment(
    instance: &Instance,
    request: &SessionRequest,
    launch: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let user = std::env::var("USER").unwrap_or_default();
    let mut env = vec![
        ("PATH".to_owned(), SESSION_PATH.to_owned()),
        ("HOME".to_owned(), home.to_string_lossy().into_owned()),
        ("USER".to_owned(), user.clone()),
        ("LOGNAME".to_owned(), user),
        ("SHELL".to_owned(), login_shell()),
        ("LANG".to_owned(), instance.environment.locale.to_string()),
        (
            "TZ".to_owned(),
            todays_name(instance.environment.timezone.as_str()).to_owned(),
        ),
    ];
    env.extend(launch);
    if let Some(tty) = &request.tty {
        let term = if tty.term.is_empty() {
            DEFAULT_TERM
        } else {
            &tty.term
        };
        env.push(("TERM".to_owned(), term.to_owned()));
    }
    env.extend(
        request
            .env
            .variables()
            .into_iter()
            .filter_map(|(key, value)| value.clone().map(|value| (key.to_owned(), value))),
    );
    env.extend(request.task_env.iter().cloned());
    env
}

/// Finds a program the way a shell would: names with a slash are paths (relative to `cwd`),
/// others are looked up in the session's PATH.
fn resolve(name: &str, cwd: &Path) -> Result<PathBuf, Unrunnable> {
    if name.contains('/') {
        return check_executable(&cwd.join(name));
    }
    SESSION_PATH
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
        .map_or(Err(Unrunnable::NotFound), |found| check_executable(&found))
}

pub(super) fn check_executable(path: &Path) -> Result<PathBuf, Unrunnable> {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(Unrunnable::NotExecutable)
        }
        Err(_) => Err(Unrunnable::NotFound),
        Ok(metadata) if metadata.is_dir() || metadata.permissions().mode() & 0o111 == 0 => {
            Err(Unrunnable::NotExecutable)
        }
        Ok(_) => Ok(path.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_programs_like_a_shell() {
        let cwd = Path::new("/");
        let shell = if cfg!(target_os = "linux") {
            "/usr/bin/sh"
        } else {
            "/bin/sh"
        };
        assert_eq!(resolve("sh", cwd), Ok(PathBuf::from(shell)));
        assert_eq!(resolve("/bin/sh", cwd), Ok(PathBuf::from("/bin/sh")));
        assert_eq!(resolve("no-such-program-x", cwd), Err(Unrunnable::NotFound));
        assert_eq!(resolve("/etc/hosts", cwd), Err(Unrunnable::NotExecutable));
        assert_eq!(resolve("/usr", cwd), Err(Unrunnable::NotExecutable));
        assert_eq!(Unrunnable::NotFound.exit_code(), 127);
        assert_eq!(Unrunnable::NotExecutable.exit_code(), 126);
    }
}
