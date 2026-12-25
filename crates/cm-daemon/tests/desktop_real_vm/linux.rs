//! Commands in the account's Linux through the daemon, as `cm shell` runs them: in the folder
//! shared with the account, without a terminal.

use std::path::Path;
use std::time::Duration;

use cm_client::{ConnectOptions, SessionEvent, attach};
use cm_proto::{AttachParams, ExitStatus, Program, TerminalEnv};

use crate::home::ACCOUNT_NAME;

const LIMIT: Duration = Duration::from_secs(90);

pub struct Ran {
    pub output: String,
    pub status: Option<ExitStatus>,
}

pub async fn sh(options: &ConnectOptions, cwd: &Path, script: &str) -> Ran {
    sh_within(options, cwd, script, LIMIT).await
}

/// The same with its own time limit, for what runs beside other steps.
pub async fn sh_within(options: &ConnectOptions, cwd: &Path, script: &str, limit: Duration) -> Ran {
    sh_in(options, ACCOUNT_NAME, cwd, script, limit).await
}

/// The same in the Linux of `account`, in any reference form.
pub async fn sh_in(
    options: &ConnectOptions,
    account: &str,
    cwd: &Path,
    script: &str,
    limit: Duration,
) -> Ran {
    let params = AttachParams {
        instance: account.into(),
        program: Program::Shell {
            argv: Some(vec!["sh".into(), "-c".into(), script.into()]),
        },
        cwd: cwd.to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "desktop-real-vm".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = match attach(options, params).await {
        Ok(session) => session,
        Err(error) => {
            return Ran {
                output: format!("refused: {error}"),
                status: None,
            };
        }
    };
    let mut output = Vec::new();
    let status = tokio::time::timeout(limit, async {
        loop {
            match session.next_event().await {
                Some(SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes)) => {
                    output.extend_from_slice(&bytes);
                }
                Some(SessionEvent::Exit(status)) => return Some(status),
                Some(SessionEvent::Failed(error)) => {
                    output.extend_from_slice(format!("failed: {error}").as_bytes());
                    return None;
                }
                Some(_) => {}
                None => return None,
            }
        }
    })
    .await
    .unwrap_or(None);
    Ran {
        output: String::from_utf8_lossy(&output).trim().to_owned(),
        status,
    }
}
