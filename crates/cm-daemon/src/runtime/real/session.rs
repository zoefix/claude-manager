//! A session inside Linux, carried between the daemon's channels and cm-instance's handle.
//!
//! Opening happens in the background: a `claude` session waits until Claude Code is
//! installed, which can take minutes the first time. The session counts as activity from the
//! start, so Linux cannot idle out under it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::{Pty, SessionCommand, SessionEvent, SessionHandle};
use cm_model::{Instance, InstanceId, SessionId};
use cm_proto::{ApiError, ErrorCode, ExitStatus, Program, Signal};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::{RealAccount, mapping};
use crate::engines::SessionEngine;
use crate::guest_browser::GuestBrowser;
use crate::login::Logins;
use crate::mcp::session::no_tools;
use crate::runtime::{SIGN_IN_CHECKS, SessionInput, SessionIo, SessionOutput, SessionRequest};
use crate::streams::attach::clipboard::LastInput;

/// Chunks buffered in each direction; a full queue slows the other side down.
const QUEUE_DEPTH: usize = 64;
const DEFAULT_TERM: &str = "xterm-256color";
/// How long a session that was told to end may take to report its exit.
const END_GRACE: Duration = Duration::from_secs(5);
/// Exit code for a session whose end could not be observed, as with a lost connection.
const LOST: i32 = 255;

pub(super) fn spawn(
    account: &Arc<RealAccount>,
    instance: &Instance,
    id: SessionId,
    request: &SessionRequest,
) -> SessionIo {
    let (input, input_queue) = mpsc::channel(QUEUE_DEPTH);
    let (output_queue, output) = mpsc::channel(QUEUE_DEPTH);
    let (opened, ready) = oneshot::channel();
    let terminate = CancellationToken::new();
    let is_claude = matches!(request.program, Program::Claude { .. });
    let is_restricted = matches!(&request.program, Program::Claude { args }
        if crate::claude_launch::is_restricted(args));
    let options: &[String] = if is_restricted {
        &[]
    } else {
        &instance.claude_options
    };
    let opening = Opening {
        engine: request.engine.clone(),
        is_session: matches!(&request.program, Program::Claude { args }
            if crate::claude_launch::is_session(args)),
        account_settings: instance.clone(),
        task_tools: request.task_tools.clone(),
        lead_tools: request.lead_tools.clone(),
        account: Arc::clone(account),
        // Holds Linux up until the session counts as activity by itself.
        hold: account.hold(),
        request: guest_request(request, options),
        is_restricted,
        instance: instance.id,
        command: instance.command(),
        session: id,
        logins: Arc::clone(&account.services.logins),
        guest_browser: Arc::clone(&account.services.guest_browser),
    };
    tokio::spawn(run(
        opening,
        input_queue,
        output_queue,
        opened,
        terminate.clone(),
        is_claude,
    ));
    SessionIo {
        input,
        output,
        terminate,
        ready: Some(ready),
    }
}

struct Opening {
    engine: SessionEngine,
    is_session: bool,
    account_settings: Instance,
    task_tools: Option<String>,
    lead_tools: Option<String>,
    account: Arc<RealAccount>,
    hold: cm_instance::ActivityGuard,
    request: cm_instance::SessionRequest,
    instance: InstanceId,
    command: String,
    session: SessionId,
    logins: Arc<Logins>,
    /// Where the pages the session asks for go.
    guest_browser: Arc<GuestBrowser>,
    /// A plugin's conversation: none of the account's extras ([`crate::claude_launch::is_restricted`]).
    is_restricted: bool,
}

async fn run(
    opening: Opening,
    input: mpsc::Receiver<SessionInput>,
    output: mpsc::Sender<SessionOutput>,
    opened: oneshot::Sender<Result<(), ApiError>>,
    terminate: CancellationToken,
    is_claude: bool,
) {
    let Opening {
        engine,
        is_session,
        account_settings,
        task_tools,
        lead_tools,
        account,
        hold,
        request,
        instance,
        command,
        session,
        logins,
        guest_browser,
        is_restricted,
    } = opening;
    let placing = account.services.engine_places.begin(session);
    let running = account.runtime.tcp_generation();
    let has_terminal = request.pty.is_some();
    let mut is_untold = false;
    let result = tokio::select! {
        result = async {
            let mut request = request;
            if is_claude {
                account
                    .runtime
                    .ensure_ready()
                    .await
                    .map_err(|error| mapping::instance_error(error, &command))?;
                let launch = crate::engines::launch::decide(
                    &account.runtime,
                    account.sign_ins(),
                    &account_settings,
                    &engine,
                    is_session,
                    cm_instance::guest_path(&request.cwd).as_deref(),
                    account.last_engines().as_ref(),
                    account.is_unverified(),
                )
                .await;
                let launch = match launch {
                    Ok(launch) => launch,
                    Err(error) => {
                        let _ = account.read_engines().await;
                        return Err(error);
                    }
                };
                if let Some(seen) = launch.seen {
                    account.saw_engines(seen);
                }
                // Before its hooks can say anything.
                placing.decided(!launch.env.is_empty());
                request.env.extend(launch.env);
            }
            // A plugin's conversation reads its folder and nothing else.
            let request = if is_restricted {
                request
            } else {
                // `claude` gets this computer's MCP servers; other sessions pass through.
                let (request, has_tools) = account
                    .with_mcp(request, session, task_tools, lead_tools)
                    .await?;
                is_untold = is_session && !has_tools && !engine.lacks_tools();
                // Known once Linux is up, which a `claude` session waited for above.
                let request = if account.runtime.has_build_guard() {
                    super::build_guard::with_build_guard(request)
                } else {
                    request
                };
                super::attachment_access::with_attachment_access(request)
            };
            account
                .runtime
                .open_session(request)
                .await
                .map_err(|error| mapping::instance_error(error, &command))
        } => result,
        () = terminate.cancelled() => {
            Err(ApiError::new(ErrorCode::Cancelled, "the session ended before it opened"))
        }
    };
    // Linux may have started although nothing opened in it.
    let noted = account.note_own_start(running).await;
    drop(hold);
    let handle = match result.and_then(|handle| noted.map(|()| handle)) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    if opened.send(Ok(())).is_err() {
        // Nobody waits for this session any more; dropping the handle hangs it up.
        return;
    }
    if is_untold {
        let preference = account.services.preferences.borrow().language;
        let language = preference.resolve(cm_platform::system_locale().as_deref());
        let _ = output.send(no_tools(language, has_terminal)).await;
    }
    let refresher = Arc::downgrade(&account);
    drop(account);
    let open_url = |url: &url::Url, is_persons: bool| {
        let has_chrome = refresher
            .upgrade()
            .is_some_and(|account| account.runtime.has_chrome());
        if guest_browser.terminal_link(instance, session, url, has_chrome, is_persons)
            && let Some(account) = refresher.upgrade()
        {
            account.refresh_signed_in(SIGN_IN_CHECKS);
        }
    };
    pump(handle, input, output, terminate, &open_url).await;
    logins.session_ended(session);
    // A sign-in may have happened in this session, with or without the app's help.
    if is_claude && let Some(account) = refresher.upgrade() {
        account.refresh_signed_in(1);
    }
}

/// A session that signs Claude Code in, already open.
pub(super) fn follow_sign_in(
    account: &Arc<RealAccount>,
    handle: SessionHandle,
    id: SessionId,
) -> SessionIo {
    let (input, input_queue) = mpsc::channel(QUEUE_DEPTH);
    let (output_queue, output) = mpsc::channel(QUEUE_DEPTH);
    let terminate = CancellationToken::new();
    let (browser, instance) = (Arc::clone(&account.services.guest_browser), account.id);
    let ended = terminate.clone();
    let weak = Arc::downgrade(account);
    tokio::spawn(async move {
        let open_url = |url: &url::Url, _: bool| {
            let has_chrome = weak
                .upgrade()
                .is_some_and(|account| account.runtime.has_chrome());
            // Only a window of the app starts one.
            browser.terminal_link(instance, id, url, has_chrome, true);
        };
        pump(handle, input_queue, output_queue, ended, &open_url).await;
    });
    SessionIo {
        input,
        output,
        terminate,
        ready: None,
    }
}

/// `open_url` is told each page a program in the session asks for, and whether the person was
/// typing there just before.
pub(super) async fn pump(
    mut handle: SessionHandle,
    mut input: mpsc::Receiver<SessionInput>,
    output: mpsc::Sender<SessionOutput>,
    terminate: CancellationToken,
    open_url: &(dyn Fn(&url::Url, bool) + Send + Sync),
) {
    let writer = handle.input().clone();
    let images = handle.image_input();
    let typed = LastInput::default();
    let last_input = typed.clone();
    let typing = tokio::spawn(async move {
        while let Some(message) = input.recv().await {
            let sent = match message {
                SessionInput::Data(bytes) => {
                    last_input.note(&bytes);
                    writer.write(bytes).await
                }
                SessionInput::PasteImage { image, completed } => {
                    let result = match &images {
                        Some(images) => images.paste(image.png.clone()).await.map_err(image_error),
                        None => Err(ApiError::invalid_request(
                            "images need an open Claude terminal",
                        )),
                    };
                    let _ = completed.send(result);
                    continue;
                }
                SessionInput::Resize(size) => {
                    writer
                        .resize(u32::from(size.cols), u32::from(size.rows))
                        .await
                }
                SessionInput::Eof => writer.eof().await,
                SessionInput::Signal(signal) => writer.signal(guest_signal(signal)).await,
            };
            if sent.is_err() {
                break;
            }
        }
    });
    let mut deadline: Option<tokio::time::Instant> = None;
    let exit = loop {
        let ending = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            event = handle.recv() => match event {
                Some(SessionEvent::Stdout(bytes)) => {
                    if output.send(SessionOutput::Stdout(bytes)).await.is_err() {
                        break None;
                    }
                }
                Some(SessionEvent::Stderr(bytes)) => {
                    if output.send(SessionOutput::Stderr(bytes)).await.is_err() {
                        break None;
                    }
                }
                Some(SessionEvent::OpenUrl(url)) => {
                    open_url(&url, typed.is_recent(tokio::time::Instant::now()));
                }
                Some(SessionEvent::Clipboard(write)) => {
                    if output.send(SessionOutput::Clipboard(write)).await.is_err() {
                        break None;
                    }
                }
                Some(SessionEvent::Exit(status)) => break Some(mapping::exit_status(&status)),
                Some(SessionEvent::Eof) => {}
                None => break Some(ExitStatus::Code(LOST)),
            },
            () = terminate.cancelled(), if deadline.is_none() => {
                deadline = Some(tokio::time::Instant::now() + END_GRACE);
                // Closing the channel hangs up the program; its exit follows.
                let _ = handle.input().close().await;
            }
            () = ending => break Some(ExitStatus::Code(LOST)),
        }
    };
    typing.abort();
    if let Some(exit) = exit {
        let _ = output.send(SessionOutput::Exit(exit)).await;
    }
}

fn image_error(error: cm_instance::InstanceError) -> ApiError {
    match error {
        cm_instance::InstanceError::ImagePasteLimit => ApiError::invalid_request(
            "this terminal has reached its image limit; open a new tab to continue",
        )
        .with_param("reason", "terminal_image_limit"),
        cm_instance::InstanceError::ImagePasteEnded => ApiError::new(
            ErrorCode::Cancelled,
            "this terminal ended before the image could be pasted",
        )
        .with_param("reason", "terminal_image_ended"),
        _ => ApiError::internal("the image could not be attached to this terminal"),
    }
}

/// `options` are the account's Claude Code launch options, as they are when the session opens.
fn guest_request(request: &SessionRequest, options: &[String]) -> cm_instance::SessionRequest {
    let (command, launch_env) = match &request.program {
        Program::Claude { args } => {
            let launch =
                crate::claude_launch::with_options(args.clone(), options, request.surface());
            (SessionCommand::Claude(launch.args), launch.env)
        }
        Program::Shell { argv: None } => (SessionCommand::Shell, Vec::new()),
        Program::Shell { argv: Some(argv) } => (SessionCommand::Exec(argv.clone()), Vec::new()),
    };
    let pty = request.tty.as_ref().map(|tty| Pty {
        term: if tty.term.is_empty() {
            DEFAULT_TERM.to_owned()
        } else {
            tty.term.clone()
        },
        cols: u32::from(tty.cols),
        rows: u32::from(tty.rows),
    });
    // The only variables a client may pass on; the attach request checked their values. The
    // launcher sets them in order, so the session's own come after the launch options'.
    let terminal = request
        .env
        .variables()
        .into_iter()
        .filter_map(|(name, value)| value.clone().map(|value| (name.to_owned(), value)));
    let env = launch_env
        .into_iter()
        .chain(terminal)
        .chain(request.task_env.iter().cloned())
        .collect();
    cm_instance::SessionRequest {
        cwd: PathBuf::from(&request.cwd),
        command,
        pty,
        env,
        is_task: request.is_task(),
    }
}

fn guest_signal(signal: Signal) -> cm_instance::Signal {
    use cm_instance::Signal as Guest;
    match signal {
        Signal::Hup => Guest::HUP,
        Signal::Int => Guest::INT,
        Signal::Quit => Guest::QUIT,
        Signal::Ill => Guest::ILL,
        Signal::Trap => Guest::Custom("TRAP".into()),
        Signal::Abrt => Guest::ABRT,
        Signal::Fpe => Guest::FPE,
        Signal::Kill => Guest::KILL,
        Signal::Segv => Guest::SEGV,
        Signal::Pipe => Guest::PIPE,
        Signal::Alrm => Guest::ALRM,
        Signal::Term => Guest::TERM,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{TerminalEnv, TtyRequest};

    use super::*;

    #[test]
    fn image_failures_keep_safe_actionable_reasons_without_guest_details() {
        let limit = image_error(cm_instance::InstanceError::ImagePasteLimit);
        assert_eq!(limit.code, ErrorCode::InvalidRequest);
        assert_eq!(limit.param("reason"), Some("terminal_image_limit"));
        let ended = image_error(cm_instance::InstanceError::ImagePasteEnded);
        assert_eq!(ended.code, ErrorCode::Cancelled);
        assert_eq!(ended.param("reason"), Some("terminal_image_ended"));
        let private = image_error(cm_instance::InstanceError::GuestCommand {
            action: "private operation",
            detail: "sensitive guest path and data".into(),
        });
        assert_eq!(private.code, ErrorCode::Internal);
        assert!(!private.message.contains("sensitive"));
        assert!(private.params.is_empty());
    }

    #[test]
    fn requests_keep_the_path_terminal_allowed_and_task_variables() {
        let request = SessionRequest {
            program: Program::Shell {
                argv: Some(vec!["ls".into(), "-la".into()]),
            },
            cwd: "/Users/me/my project".into(),
            tty: Some(TtyRequest {
                cols: 120,
                rows: 40,
                term: String::new(),
            }),
            env: TerminalEnv {
                colorterm: Some("truecolor".into()),
                term_program_version: Some("455".into()),
                ..TerminalEnv::default()
            },
            is_command_line: false,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: vec![("GIT_AUTHOR_NAME".into(), "Helper".into())],
            engine: Default::default(),
        };
        let guest = guest_request(&request, &[]);
        assert_eq!(guest.cwd, PathBuf::from("/Users/me/my project"));
        assert_eq!(
            guest.command,
            SessionCommand::Exec(vec!["ls".into(), "-la".into()])
        );
        let pty = guest.pty.unwrap();
        assert_eq!(
            (pty.term.as_str(), pty.cols, pty.rows),
            ("xterm-256color", 120, 40)
        );
        assert_eq!(
            guest.env,
            [
                ("COLORTERM".to_owned(), "truecolor".to_owned()),
                ("TERM_PROGRAM_VERSION".to_owned(), "455".to_owned()),
                ("GIT_AUTHOR_NAME".to_owned(), "Helper".to_owned()),
            ]
        );
        let claude = SessionRequest {
            program: Program::Claude {
                args: vec!["--version".into()],
            },
            tty: None,
            ..request.clone()
        };
        let guest = guest_request(&claude, &["chrome".to_owned()]);
        assert_eq!(
            guest.command,
            SessionCommand::Claude(vec!["--version".into()])
        );
        assert!(guest.pty.is_none());
        let shell = SessionRequest {
            program: Program::Shell { argv: None },
            ..request
        };
        assert_eq!(
            guest_request(&shell, &["chrome".to_owned()]).command,
            SessionCommand::Shell
        );
    }

    #[test]
    fn claude_sessions_start_with_the_account_launch_options() {
        let request = SessionRequest {
            program: Program::Claude {
                args: vec!["--resume".into(), "abc".into()],
            },
            cwd: "/Users/me/project".into(),
            tty: None,
            env: TerminalEnv::default(),
            is_command_line: false,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: Vec::new(),
            engine: Default::default(),
        };
        let options = ["chrome".to_owned(), "skip-permissions".to_owned()];
        assert_eq!(
            guest_request(&request, &options).command,
            SessionCommand::Claude(vec![
                "--chrome".into(),
                "--dangerously-skip-permissions".into(),
                r#"--settings={"skipDangerousModePermissionPrompt":true}"#.into(),
                "--resume".into(),
                "abc".into(),
            ])
        );
        let commands = SessionRequest {
            program: Program::Shell {
                argv: Some(vec!["claude".into(), "--version".into()]),
            },
            ..request
        };
        assert_eq!(
            guest_request(&commands, &options).command,
            SessionCommand::Exec(vec!["claude".into(), "--version".into()]),
            "programs started through a shell are left alone"
        );
    }

    #[test]
    fn fullscreen_is_for_claude_from_the_command_line_and_the_terminal_may_say_otherwise() {
        let fullscreen = ("CLAUDE_CODE_NO_FLICKER".to_owned(), "1".to_owned());
        let options = ["fullscreen".to_owned()];
        let terminal = SessionRequest {
            program: Program::Claude { args: Vec::new() },
            cwd: "/Users/me/project".into(),
            tty: Some(TtyRequest {
                cols: 80,
                rows: 24,
                term: String::new(),
            }),
            env: TerminalEnv::default(),
            is_command_line: true,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: Vec::new(),
            engine: Default::default(),
        };
        assert_eq!(
            guest_request(&terminal, &options).env,
            std::slice::from_ref(&fullscreen)
        );

        let tmux_control_mode = SessionRequest {
            env: TerminalEnv {
                claude_code_no_flicker: Some("0".into()),
                claude_code_alt_screen_full_repaint: Some("1".into()),
                ..TerminalEnv::default()
            },
            ..terminal.clone()
        };
        assert_eq!(
            guest_request(&tmux_control_mode, &options).env,
            [
                fullscreen.clone(),
                ("CLAUDE_CODE_NO_FLICKER".to_owned(), "0".to_owned()),
                (
                    "CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT".to_owned(),
                    "1".to_owned()
                ),
            ],
            "the terminal's own value comes last, so it wins"
        );

        for elsewhere in [
            SessionRequest {
                is_command_line: false,
                ..terminal.clone()
            },
            SessionRequest {
                tty: None,
                ..terminal.clone()
            },
            SessionRequest {
                program: Program::Claude {
                    args: vec!["-p".into(), "hi".into()],
                },
                ..terminal.clone()
            },
        ] {
            assert!(
                guest_request(&elsewhere, &options).env.is_empty(),
                "{elsewhere:?}"
            );
        }
    }

    #[test]
    fn code_mode_reaches_the_environment_of_interactive_claude_only() {
        let code_mode = (
            "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE".to_owned(),
            "1".to_owned(),
        );
        let options = ["code-mode".to_owned()];
        let request = SessionRequest {
            program: Program::Claude { args: Vec::new() },
            cwd: "/Users/me/project".into(),
            tty: Some(TtyRequest {
                cols: 80,
                rows: 24,
                term: String::new(),
            }),
            env: TerminalEnv {
                colorterm: Some("truecolor".into()),
                ..TerminalEnv::default()
            },
            is_command_line: false,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: Vec::new(),
            engine: Default::default(),
        };
        let guest = guest_request(&request, &options);
        assert_eq!(guest.command, SessionCommand::Claude(Vec::new()));
        assert_eq!(
            guest.env,
            [
                code_mode.clone(),
                ("COLORTERM".to_owned(), "truecolor".to_owned())
            ]
        );

        let explicit = SessionRequest {
            task_env: vec![(code_mode.0.clone(), "0".to_owned())],
            engine: Default::default(),
            ..request.clone()
        };
        assert_eq!(
            guest_request(&explicit, &options).env.last(),
            Some(&(code_mode.0.clone(), "0".to_owned())),
            "the session's own value is set last, so it wins"
        );

        let task = SessionRequest {
            program: Program::Claude {
                args: vec!["-p".into(), "hi".into()],
            },
            tty: None,
            ..request.clone()
        };
        assert!(!guest_request(&task, &options).env.contains(&code_mode));
        let shell = SessionRequest {
            program: Program::Shell { argv: None },
            ..request
        };
        assert!(!guest_request(&shell, &options).env.contains(&code_mode));
    }

    #[test]
    fn task_runs_and_printed_answers_keep_linux_memory_until_they_end() {
        let claude = |args: &[&str]| SessionRequest {
            program: Program::Claude {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            },
            cwd: "/Users/tester/project".into(),
            tty: None,
            env: TerminalEnv::default(),
            is_command_line: false,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: Vec::new(),
            engine: Default::default(),
        };
        let is_task = |request: &SessionRequest| guest_request(request, &[]).is_task;
        assert!(is_task(&claude(&["-p", "hi"])));
        assert!(is_task(&claude(&["--model", "opus", "--print", "hi"])));
        assert!(
            !is_task(&claude(&[])),
            "a conversation is quiet between turns"
        );
        assert!(!is_task(&claude(&["--resume", "x"])));
        let team_shell = SessionRequest {
            program: Program::Shell {
                argv: Some(vec!["codex".into(), "exec".into()]),
            },
            is_team_task: true,
            ..claude(&[])
        };
        assert!(is_task(&team_shell), "another agent's task run");
        let shell = SessionRequest {
            program: Program::Shell { argv: None },
            ..claude(&[])
        };
        assert!(!is_task(&shell));
    }
}
