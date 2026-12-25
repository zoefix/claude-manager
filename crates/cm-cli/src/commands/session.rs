//! `cm shell`, `cm claude`, `cm codex`, and the `claudeN` and `codexN` shortcuts.

use std::io::IsTerminal;
#[cfg(unix)]
use std::os::fd::AsFd;

use cm_client::Session;
use cm_model::{Provider, Slot, parse_command};
use cm_proto::{ApiError, AttachParams, ErrorCode, Program, TerminalEnv, TtyRequest, provider};

use super::{accounts, sharing};
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::clipboard;
use crate::output::{home_relative, print_error, print_hint, quoted};
use crate::relay;
use crate::terminal::{ScratchLines, renderer};

const DEFAULT_TERM: &str = "xterm-256color";

pub(crate) async fn shell(
    app: &mut App,
    account: &str,
    argv: Option<Vec<String>>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    run(app, account, account, Program::Shell { argv }, tty).await
}

pub(crate) async fn claude(
    app: &mut App,
    account: &str,
    args: Vec<String>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    run(app, account, account, Program::Claude { args }, tty).await
}

pub(crate) async fn codex(
    app: &mut App,
    account: &str,
    args: Vec<String>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    open_codex(app, account, account, args, tty).await
}

/// `claude2 <args…>` behaves exactly like `cm claude 2 <args…>`, and `codex2` like `cm codex 2`.
pub(crate) async fn run_shortcut(
    app: &mut App,
    provider: Provider,
    slot: Slot,
    args: Vec<String>,
) -> Result<i32, Failure> {
    let name = slot.command(provider);
    match provider {
        Provider::Claude => claude(app, &name, args, None).await,
        // Found by its number: somebody may have called an account `codex2` before that was a
        // command.
        Provider::Codex => open_codex(app, &slot.to_string(), &name, args, None).await,
    }
}

/// In an account without Codex the daemon takes `codex` for a command like any other, so what it
/// lacks is said here.
async fn open_codex(
    app: &mut App,
    reference: &str,
    name: &str,
    args: Vec<String>,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    let account = accounts::get(app, reference).await?.instance;
    provider::require(&account, Provider::Codex)?;
    let (found, program) = (account.id.to_string(), Program::codex(args));
    run(app, &found, name, program, tty).await
}

/// Opens `program` in the account `reference` finds, which is called `name` on the way.
async fn run(
    app: &mut App,
    reference: &str,
    name: &str,
    program: Program,
    tty: Option<bool>,
) -> Result<i32, Failure> {
    let is_interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let use_tty = tty.unwrap_or(is_interactive);
    let paste_images = cfg!(any(target_os = "macos", windows))
        && is_interactive
        && use_tty
        && matches!(&program, Program::Claude { .. });
    let cwd = std::env::current_dir()
        .map_err(|error| Failure::Api(ApiError::invalid_request(error.to_string())))?;
    // Connecting first starts the daemon early and settles the language for messages.
    app.client().await?;
    let params = AttachParams {
        instance: reference.to_owned(),
        program,
        cwd: cwd.to_string_lossy().into_owned(),
        tty: use_tty.then(terminal_request),
        env: terminal_env(use_tty).await,
        origin: origin(),
        // Copies in Linux go to this computer's clipboard instead of the terminal.
        clipboard: use_tty && clipboard::is_available(),
        sub_session: false,
    };
    let session = open(app, params).await?;
    app.use_language(session.welcome().language);
    relay::run(app.texts(), session, name, use_tty, paste_images).await
}

/// Opens the session; when the folder is not shared, offers to share it (in a terminal) or
/// explains how to. Questions answered on the way are taken off the screen once it opens.
async fn open(app: &mut App, params: AttachParams) -> Result<Session, Failure> {
    let can_ask = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let mut has_shared = false;
    let mut scratch = ScratchLines::default();
    loop {
        let error = match cm_client::attach(app.options(), params.clone()).await {
            Ok(session) => {
                scratch.clear();
                return Ok(session);
            }
            Err(error) if error.code == ErrorCode::FolderNotShared && !has_shared => {
                called_as_opened(error, &params.program)
            }
            Err(error) => return Err(error.into()),
        };
        let texts = app.texts();
        let Some(path) = error.param("suggestion").map(str::to_owned) else {
            // Neither this folder nor its repository may be shared at all.
            let path = error.param("path").unwrap_or(&params.cwd);
            return Err(never_shared(path).into());
        };
        let command = error
            .param("account")
            .unwrap_or(&params.instance)
            .to_owned();
        if !can_ask {
            let manager = app.manager_command().await;
            print_error(texts, &error);
            print_hint(&texts.format(
                "share.hint",
                &[
                    ("manager", &manager),
                    ("path", &quoted(&path)),
                    ("command", &command),
                ],
            ));
            return Err(Failure::Exit(MANAGER_ERROR));
        }
        let question = texts.format(
            "share.prompt",
            &[("path", &home_relative(&path)), ("command", &command)],
        );
        let accepted = scratch
            .confirm(&question, true)
            .map_err(|error| Failure::Message(error.to_string()))?;
        if !accepted {
            return Err(Failure::Exit(MANAGER_ERROR));
        }
        sharing::share(
            app,
            path,
            vec![params.instance.clone()],
            false,
            &mut scratch,
        )
        .await?;
        has_shared = true;
    }
}

/// `error` with the account called by the command that opens `program` in it: `codex1` where it
/// goes by `claude1` otherwise.
fn called_as_opened(error: ApiError, program: &Program) -> ApiError {
    let command = error.param("account").and_then(parse_command);
    match (program.provider(), command) {
        (Some(provider), Some((_, slot))) => error.with_param("account", slot.command(provider)),
        _ => error,
    }
}

/// Why the folder at `path` may never be shared, as the daemon answers whoever shares it.
fn never_shared(path: &str) -> ApiError {
    let message = "the folder cannot be shared";
    let error = match cm_model::covered_linux_path(path) {
        Some(linux) => {
            ApiError::new(ErrorCode::FolderReplacesLinux, message).with_param("linux_path", linux)
        }
        None => ApiError::new(ErrorCode::FolderForbidden, message),
    };
    error.with_param("path", path)
}

fn terminal_request() -> TtyRequest {
    // Some pseudo-terminals report no size at all; those get the classic one.
    let (cols, rows) = crossterm::terminal::size()
        .ok()
        .filter(|&(cols, rows)| cols > 0 && rows > 0)
        .unwrap_or((80, 24));
    let term = std::env::var("TERM")
        .ok()
        .filter(|term| !term.is_empty())
        .unwrap_or_else(|| DEFAULT_TERM.to_owned());
    TtyRequest { cols, rows, term }
}

/// The only environment variables passed on to sessions. With a terminal, they include which
/// of Claude Code's interfaces this one can show (`terminal::renderer`).
async fn terminal_env(use_tty: bool) -> TerminalEnv {
    let read = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut env = TerminalEnv {
        colorterm: read("COLORTERM"),
        term_program: read("TERM_PROGRAM"),
        term_program_version: read("TERM_PROGRAM_VERSION"),
        ..TerminalEnv::default()
    };
    if use_tty {
        renderer::fill(&mut env, read, renderer::here().await);
    }
    env
}

/// The terminal device this session comes from, such as `ttys003`, for the session list.
#[cfg(unix)]
fn origin() -> String {
    nix::unistd::ttyname(std::io::stdin().as_fd())
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "pipe".to_owned())
}

#[cfg(windows)]
fn origin() -> String {
    if std::io::stdin().is_terminal() {
        "console"
    } else {
        "pipe"
    }
    .to_owned()
}
