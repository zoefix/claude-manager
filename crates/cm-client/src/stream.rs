//! Stream connections: terminal sessions (in an account or on a registered SSH server), log
//! tails, and tunnels to an account's SSH server.

use base64::Engine;
use bytes::Bytes;
use cm_model::SessionId;
use cm_proto::method::{
    LogsTail, SshConnect, SshServerTerminal, TeamTaskToolsStream, TerminalAttach,
};
use cm_proto::{
    ApiError, AttachParams, AttachTerminal, BootPhase, ConnectSsh, ErrorCode, ExitStatus, Frame,
    Notice, OpenSshTerminal, Signal, StreamCommand, StreamEvent, TailLogs, TeamTaskTools, TtySize,
    Welcome,
};
use tokio::sync::mpsc;

use crate::options::ConnectOptions;
use crate::wire::{Incoming, open};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// The account is still starting.
    Progress(BootPhase),
    /// The session is open; output follows.
    Ready,
    Stdout(Bytes),
    /// Standard error, for sessions without a terminal.
    Stderr(Bytes),
    Notice(Notice),
    /// A program in Linux copied this text; put it on the clipboard. Only for sessions
    /// attached with `clipboard`.
    Clipboard(String),
    ImagePasted {
        id: u32,
        error: Option<ApiError>,
    },
    /// The program ended. Always the last event of a healthy stream.
    Exit(ExitStatus),
    /// The stream failed, or the connection was lost. Last event.
    Failed(ApiError),
}

impl Incoming for SessionEvent {
    type Message = StreamEvent;

    fn output(bytes: Bytes) -> Self {
        Self::Stdout(bytes)
    }

    fn errors(bytes: Bytes) -> Self {
        Self::Stderr(bytes)
    }

    fn message(event: StreamEvent) -> Option<Self> {
        Some(match event {
            StreamEvent::Progress { phase } => Self::Progress(phase),
            StreamEvent::Ready {} => Self::Ready,
            StreamEvent::Notice(notice) => Self::Notice(notice),
            StreamEvent::Clipboard { text } => Self::Clipboard(text),
            StreamEvent::ImagePasted { id, error } => Self::ImagePasted { id, error },
            StreamEvent::Exit(status) => Self::Exit(status),
            StreamEvent::Error(error) => Self::Failed(error),
            // Only a held session's stream carries these (`crate::HeldEvent`), and only
            // `desktop.open` the last (`DesktopEvent`).
            StreamEvent::Replay(_)
            | StreamEvent::Resize(_)
            | StreamEvent::Live { .. }
            | StreamEvent::Relaunching {}
            | StreamEvent::DesktopInstalling(_)
            | StreamEvent::DesktopOpenUri { .. } => {
                return None;
            }
            StreamEvent::Detached { .. } => Self::Failed(ApiError::new(
                ErrorCode::Disconnected,
                "the daemon let go of this session",
            )),
        })
    }

    fn failed(error: ApiError) -> Self {
        Self::Failed(error)
    }

    fn is_last(&self) -> bool {
        matches!(self, Self::Exit(_) | Self::Failed(_))
    }
}

/// Sends input and control messages to a stream. Cheap to clone.
#[derive(Debug, Clone)]
pub struct SessionControl {
    outbox: mpsc::Sender<Frame>,
}

impl SessionControl {
    pub(crate) fn new(outbox: mpsc::Sender<Frame>) -> Self {
        Self { outbox }
    }

    pub async fn paste_image(&self, id: u32, png: Bytes) -> Result<(), ApiError> {
        if id == 0 || png.len() > cm_proto::MAX_PASTE_IMAGE_BYTES {
            return Err(ApiError::invalid_request("paste a PNG up to 8 MiB"));
        }
        self.command(&StreamCommand::PasteImage {
            id,
            png_base64: base64::engine::general_purpose::STANDARD.encode(png),
        })
        .await
    }

    pub async fn send_input(&self, data: Bytes) -> Result<(), ApiError> {
        self.send(Frame::Data(data)).await
    }

    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), ApiError> {
        self.command(&StreamCommand::Resize(TtySize { cols, rows }))
            .await
    }

    /// No more input will follow.
    pub async fn eof(&self) -> Result<(), ApiError> {
        self.command(&StreamCommand::Eof {}).await
    }

    /// Forwards `INT`, `TERM`, or `HUP` to a session without a terminal.
    pub async fn signal(&self, signal: Signal) -> Result<(), ApiError> {
        self.command(&StreamCommand::Signal(signal)).await
    }

    /// Detaches, which ends the session.
    pub async fn close(&self) -> Result<(), ApiError> {
        self.command(&StreamCommand::Close {}).await
    }

    /// Leaves a held session running; the daemon closes the stream. A session nothing holds
    /// ends, as with `close`.
    pub async fn detach(&self) -> Result<(), ApiError> {
        self.command(&StreamCommand::Detach {}).await
    }

    /// Takes a held chat's terminal size back from the phone that has it: the size of the
    /// last `resize` goes before any input sent after this.
    pub async fn take_size(&self) -> Result<(), ApiError> {
        self.command(&StreamCommand::TakeSize {}).await
    }

    async fn command(&self, command: &StreamCommand) -> Result<(), ApiError> {
        let frame =
            Frame::control(command).map_err(|error| ApiError::internal(error.to_string()))?;
        self.send(frame).await
    }

    async fn send(&self, frame: Frame) -> Result<(), ApiError> {
        if self.outbox.send(frame).await.is_err() {
            return Err(ApiError::disconnected());
        }
        Ok(())
    }
}

/// A terminal session.
pub struct Session {
    id: Option<SessionId>,
    welcome: Welcome,
    control: SessionControl,
    events: mpsc::Receiver<SessionEvent>,
}

impl Session {
    /// The daemon's id for a session in an account; `None` on an SSH server.
    pub fn id(&self) -> Option<SessionId> {
        self.id
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    pub fn control(&self) -> SessionControl {
        self.control.clone()
    }

    /// The next event; `None` after the last one.
    pub async fn next_event(&mut self) -> Option<SessionEvent> {
        self.events.recv().await
    }

    /// Discards output until the program ends.
    pub async fn wait(mut self) -> Result<ExitStatus, ApiError> {
        while let Some(event) = self.events.recv().await {
            match event {
                SessionEvent::Exit(status) => return Ok(status),
                SessionEvent::Failed(error) => return Err(error),
                _ => {}
            }
        }
        Err(ApiError::disconnected())
    }
}

/// Opens a terminal session. Checks that fail before the session starts, such as
/// `folder_not_shared`, are returned here so the caller can fix the problem and retry.
pub async fn attach(options: &ConnectOptions, params: AttachParams) -> Result<Session, ApiError> {
    let (accepted, welcome, control, events) =
        open::<TerminalAttach, _>(options, AttachTerminal::from(params)).await?;
    Ok(Session {
        id: Some(accepted.session_id),
        welcome,
        control,
        events,
    })
}

/// Opens a login shell on a registered SSH server. Failures before the shell starts, such as
/// an untrusted host key or a refused sign-in, are returned here. Input, `resize`, `eof` and
/// `close` work as for [`attach`]; images can't be pasted.
pub async fn attach_ssh_terminal(
    options: &ConnectOptions,
    params: OpenSshTerminal,
) -> Result<Session, ApiError> {
    let (_, welcome, control, events) = open::<SshServerTerminal, _>(options, params).await?;
    Ok(Session {
        id: None,
        welcome,
        control,
        events,
    })
}

/// Recent log lines and, when following, new ones as they are written.
pub struct LogTail {
    control: SessionControl,
    events: mpsc::Receiver<SessionEvent>,
}

impl LogTail {
    /// The next chunk of log text; `None` at the end.
    pub async fn next_chunk(&mut self) -> Option<Result<Bytes, ApiError>> {
        next_chunk(&mut self.events).await
    }

    pub async fn close(&self) -> Result<(), ApiError> {
        self.control.close().await
    }
}

pub async fn tail_logs(
    options: &ConnectOptions,
    lines: u32,
    follow: bool,
) -> Result<LogTail, ApiError> {
    let (_, _, control, events) = open::<LogsTail, _>(options, TailLogs { lines, follow }).await?;
    Ok(LogTail { control, events })
}

/// Bytes to and from the SSH server inside an account's Linux.
pub struct SshTunnel {
    control: SessionControl,
    events: mpsc::Receiver<SessionEvent>,
}

impl SshTunnel {
    /// Sends bytes to the server (`send_input`) and the end of them (`eof`).
    pub fn control(&self) -> SessionControl {
        self.control.clone()
    }

    /// The next bytes from the server; `None` once it has closed the connection.
    pub async fn next_chunk(&mut self) -> Option<Result<Bytes, ApiError>> {
        next_chunk(&mut self.events).await
    }
}

/// Opens a tunnel to the account's SSH server. Fails with `ssh_access_disabled` unless SSH
/// access is on and with `instance_not_running` unless the account runs; never starts it.
pub async fn connect_ssh(options: &ConnectOptions, instance: &str) -> Result<SshTunnel, ApiError> {
    let params = ConnectSsh {
        instance: instance.to_owned(),
    };
    let (_, _, control, events) = open::<SshConnect, _>(options, params).await?;
    Ok(SshTunnel { control, events })
}

/// Opens the MCP connection of a task's agent on this computer to its main account (the
/// `task` tools), for the run's token. The same kind of byte tunnel as SSH's.
pub async fn connect_task_tools(
    options: &ConnectOptions,
    job: &str,
    token: &str,
) -> Result<SshTunnel, ApiError> {
    let params = TeamTaskTools {
        job: job.to_owned(),
        token: token.to_owned(),
    };
    let (_, _, control, events) = open::<TeamTaskToolsStream, _>(options, params).await?;
    Ok(SshTunnel { control, events })
}

/// The next DATA chunk of a stream that carries nothing else; `None` at its end.
async fn next_chunk(events: &mut mpsc::Receiver<SessionEvent>) -> Option<Result<Bytes, ApiError>> {
    loop {
        match events.recv().await? {
            SessionEvent::Stdout(chunk) => return Some(Ok(chunk)),
            SessionEvent::Failed(error) => return Some(Err(error)),
            SessionEvent::Exit(_) => return None,
            _ => {}
        }
    }
}
