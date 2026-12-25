//! User sessions: terminals and commands on the shared SSH connection.

mod image;
pub use image::SessionImageInput;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use cm_guest::{Pty, SessionEvent, SessionInput};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::DropGuard;

use crate::activity::{ActivityGuard, SessionOutput, TaskGuard};
use crate::error::Result;
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::state::InstanceEvent;
use crate::{lifecycle, provision};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

impl fmt::Display for SessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCommand {
    /// The user's login shell.
    Shell,
    /// `claude` with arguments; waits until provisioning has installed it.
    Claude(Vec<String>),
    /// Any program and its arguments.
    Exec(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequest {
    /// Working directory inside Linux: a shared folder's path, identical to the Mac's.
    pub cwd: PathBuf,
    pub command: SessionCommand,
    /// A terminal; `None` runs with separate stdout and stderr.
    pub pty: Option<Pty>,
    /// Extra environment; the daemon decides what is safe to forward.
    pub env: Vec<(String, String)>,
    /// A program that works on a task from start to exit, such as a headless Claude Code run:
    /// Linux keeps its memory until it exits, however long it stays silent (`memory_trim`).
    pub is_task: bool,
}

/// An open session. It counts as activity until it exits or is dropped;
/// dropping it also closes the channel (hanging up a terminal).
pub struct SessionHandle {
    id: SessionId,
    input: SessionInput,
    events: mpsc::Receiver<SessionEvent>,
    activity: Option<ActivityGuard>,
    /// User sessions only: their output keeps Linux's memory where it is (`memory_trim`).
    output: Option<Arc<SessionOutput>>,
    /// `SessionRequest::is_task` until the exit.
    task: Option<TaskGuard>,
    instance_events: broadcast::Sender<InstanceEvent>,
    images: Option<image::SessionImageInput>,
    /// Tells whoever waits for this session (a stop, for Claude Desktop) that it ended.
    ended: Option<DropGuard>,
}

impl fmt::Debug for SessionHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionHandle")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        if let Some(images) = &self.images {
            images.end();
        }
    }
}

impl SessionHandle {
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Keystrokes, resizes, EOF and signals; cheap to clone.
    pub fn input(&self) -> &SessionInput {
        &self.input
    }

    pub fn image_input(&self) -> Option<SessionImageInput> {
        self.images.clone()
    }

    /// The next output chunk, login link, clipboard write or exit. Login links are also
    /// published as [`InstanceEvent::OpenUrl`]. `None` after the exit.
    pub async fn recv(&mut self) -> Option<SessionEvent> {
        let event = self.events.recv().await;
        if let Some(output) = &self.output
            && matches!(
                event,
                Some(
                    SessionEvent::Stdout(_)
                        | SessionEvent::Stderr(_)
                        | SessionEvent::OpenUrl(_)
                        | SessionEvent::Clipboard(_)
                )
            )
        {
            output.record();
        }
        match &event {
            Some(SessionEvent::OpenUrl(url)) => {
                // The URL carries OAuth state; only the host is logged.
                tracing::info!(session = %self.id, host = url.host_str().unwrap_or(""), "login link");
                let _ = self.instance_events.send(InstanceEvent::OpenUrl {
                    session: self.id,
                    url: url.clone(),
                });
            }
            Some(SessionEvent::Exit(status)) => {
                tracing::info!(session = %self.id, ?status, "session ended");
                self.ended_now();
            }
            None => self.ended_now(),
            Some(_) => {}
        }
        event
    }

    fn ended_now(&mut self) {
        self.task = None;
        self.activity = None;
        self.ended = None;
        if let Some(images) = &self.images {
            images.end();
        }
    }

    /// `guard` is dropped once the session has ended.
    pub(crate) fn on_end(&mut self, guard: DropGuard) {
        self.ended = Some(guard);
    }
}

pub(crate) async fn open(inner: &Arc<Inner>, request: SessionRequest) -> Result<SessionHandle> {
    open_at(inner, request, false)
        .await
        .map(|(handle, _)| handle)
}

/// [`open`] for a working directory that is a path inside Linux, used as it is (on Windows it
/// is not a path on this computer), with the machine it runs on.
pub(crate) async fn open_in_linux(
    inner: &Arc<Inner>,
    request: SessionRequest,
) -> Result<(SessionHandle, Arc<Machine>)> {
    open_at(inner, request, true).await
}

async fn open_at(
    inner: &Arc<Inner>,
    request: SessionRequest,
    is_linux_cwd: bool,
) -> Result<(SessionHandle, Arc<Machine>)> {
    if matches!(request.command, SessionCommand::Claude(_)) {
        // Before it starts a Linux that has none.
        inner.require_claude()?;
    }
    // Counted from the start, so the idle timer cannot stop Linux under a session being opened.
    let activity = inner.activity.session();
    let output = inner.activity.output();
    output.record();
    let task = request.is_task.then(|| output.task());
    lifecycle::ensure_ready(inner).await?;
    // Before the session can allocate anything that Linux would otherwise hand back.
    crate::free_page_reporting::off(inner).await;
    let accepts_images =
        request.pty.is_some() && matches!(&request.command, SessionCommand::Claude(_));
    let argv = match request.command {
        SessionCommand::Shell => Vec::new(),
        SessionCommand::Claude(arguments) => {
            provision::wait_done(inner).await?;
            std::iter::once("claude".to_owned())
                .chain(arguments)
                .collect()
        }
        SessionCommand::Exec(argv) => argv,
    };
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let id = SessionId(inner.next_session_id());
    let is_terminal = request.pty.is_some();
    #[cfg(windows)]
    let cwd = if is_linux_cwd {
        request.cwd
    } else {
        crate::guest_path::from_host(&request.cwd).ok_or_else(|| {
            crate::InstanceError::InvalidProject {
                path: request.cwd.clone(),
                reason: crate::Rejection::NoLinuxPath,
            }
        })?
    };
    #[cfg(unix)]
    let cwd = {
        let _ = is_linux_cwd;
        request.cwd
    };
    let session = client
        .session(cm_guest::SessionRequest {
            cwd,
            argv,
            pty: request.pty,
            env: request.env,
        })
        .await?;
    tracing::info!(instance = %inner.spec.id, session = %id, is_terminal, "session opened");
    let images =
        accepts_images.then(|| image::SessionImageInput::new(client, session.input.clone()));
    let handle = SessionHandle {
        id,
        input: session.input,
        events: session.events,
        activity: Some(activity),
        output: Some(output),
        task,
        instance_events: inner.events.clone(),
        images,
        ended: None,
    };
    Ok((handle, machine))
}

/// A program the daemon itself runs in Linux, from `/`: only while Linux is ready, without
/// waiting for provisioning, and never counted as activity, so it cannot keep Linux awake.
pub(crate) async fn open_service(inner: &Arc<Inner>, argv: Vec<String>) -> Result<SessionHandle> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let id = SessionId(inner.next_session_id());
    let session = client
        .session(cm_guest::SessionRequest {
            cwd: PathBuf::from("/"),
            argv,
            pty: None,
            env: Vec::new(),
        })
        .await?;
    tracing::debug!(instance = %inner.spec.id, session = %id, "service session opened");
    Ok(SessionHandle {
        id,
        input: session.input,
        events: session.events,
        activity: None,
        output: None,
        task: None,
        instance_events: inner.events.clone(),
        images: None,
        ended: None,
    })
}
