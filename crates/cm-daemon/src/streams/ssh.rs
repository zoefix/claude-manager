//! `ssh.connect`: bytes between a client (the `ProxyCommand` of the user's SSH settings) and
//! the SSH server inside an account's Linux, over the account's own connection to it.
//!
//! Only for accounts with SSH access, and only while Linux runs: the account is never
//! started, and the stream does not count as activity, so an idle account still stops and
//! the stream ends with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::BytesMut;
use cm_model::Instance;
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, ConnectSsh, ErrorCode, ExitStatus, Frame, FrameCodec, InstanceState, InstanceStatus,
    Response, SshConnected, StreamCommand, StreamEvent,
};
use cm_vm::GuestStream;
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::watch;
use tokio_util::codec::Framed;

use super::send;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::resolve;
use crate::ssh_access::{self, Permit, Refusal};

/// Where the SSH server inside Linux listens, on its loopback address only.
const GUEST_PORT: u16 = 22;
/// How long Linux may take to accept the connection.
const OPEN_LIMIT: Duration = Duration::from_secs(5);
/// The most bytes of Linux's output in one frame.
const CHUNK: usize = 32 * 1024;
/// How long a client that stopped reading gets to take the stream's last message.
const LAST_WORD_LIMIT: Duration = Duration::from_secs(5);

type Sink = SplitSink<Framed<IpcStream, FrameCodec>, Frame>;
type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

/// A connection to the SSH server of a running account.
struct Opened {
    instance: Instance,
    guest: GuestStream,
    status: watch::Receiver<InstanceStatus>,
    permit: Permit,
}

/// Why the stream is over.
enum Ended {
    ClientLeft,
    /// Linux closed the connection, as it does when the SSH session ends.
    GuestClosed,
    GuestFailed,
    /// The account is not running any more.
    Stopped,
    /// SSH access was turned off.
    Revoked,
}

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: ConnectSsh,
) {
    let (mut sink, frames) = framed.split();
    let opened = match open(&daemon, &params.instance).await {
        Ok(opened) => opened,
        Err(error) => {
            tracing::debug!(code = %error.code, "an SSH connection was refused");
            let _ = send(&mut sink, &Response::new(id, Err(error))).await;
            return;
        }
    };
    let accepted = serde_json::to_value(SshConnected {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    relay(&daemon, sink, frames, opened).await;
}

/// Checks in the order a client should hear of them: the account, its SSH access, whether it
/// runs. Then opens the connection inside Linux.
async fn open(daemon: &Daemon, reference: &str) -> Result<Opened, ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    let id = instance.id;
    let command = instance.command();
    let permit = daemon.ssh.admit(id).map_err(|refusal| match refusal {
        Refusal::Revoked => ssh_access::disabled(),
        Refusal::TooMany => ApiError::new(
            ErrorCode::Busy,
            "too many SSH connections are open; close some and connect again",
        ),
    })?;
    // Asked after the stream is counted, so turning access off cannot slip in between.
    if !daemon
        .store
        .call(move |store| store.is_ssh_access_enabled(id))
        .await?
    {
        return Err(ssh_access::disabled());
    }
    let status = handle.watch_status();
    let is_running = matches!(status.borrow().state, InstanceState::Running);
    let Some(account) = handle.account().filter(|_| is_running) else {
        return Err(ssh_access::not_running(&command));
    };
    let unreachable = |message: &str| {
        ApiError::new(ErrorCode::GuestUnreachable, message).with_param("account", &command)
    };
    let generation = account.tcp_generation();
    if let Some(generation) = generation {
        // The first connection after a start waits for its key to be let into Linux.
        tokio::select! {
            () = permit.revoked().cancelled() => return Err(ssh_access::disabled()),
            () = ssh_access::reconcile_once(daemon, id, generation) => {}
        }
    }
    let connecting = async {
        match generation {
            // Only the Linux that was running when the checks passed, never a later start.
            Some(generation) => {
                account
                    .open_tcp_for_generation(generation, GUEST_PORT)
                    .await
            }
            None => account.open_tcp(GUEST_PORT).await,
        }
    };
    let guest = tokio::select! {
        () = permit.revoked().cancelled() => return Err(ssh_access::disabled()),
        opened = tokio::time::timeout(OPEN_LIMIT, connecting) => opened
            .map_err(|_| unreachable("the SSH server in Linux did not answer in time"))?
            .map_err(|error| unreachable(&error.message))?,
    };
    if permit.revoked().is_cancelled() {
        return Err(ssh_access::disabled());
    }
    Ok(Opened {
        instance,
        guest,
        status,
        permit,
    })
}

async fn relay(daemon: &Daemon, mut sink: Sink, mut frames: Frames, opened: Opened) {
    let Opened {
        instance,
        guest,
        mut status,
        permit,
    } = opened;
    let (mut from_guest, mut to_guest) = tokio::io::split(guest);
    let (sent, received) = (AtomicU64::new(0), AtomicU64::new(0));
    tracing::debug!(instance = %instance.id, "an SSH connection opened");
    // Each direction on its own, so that neither waits for the other.
    let ended = tokio::select! {
        biased;
        () = permit.revoked().cancelled() => Ended::Revoked,
        () = stopped(&mut status) => Ended::Stopped,
        () = daemon.closing.cancelled() => Ended::Stopped,
        ended = to_linux(&mut frames, &mut to_guest, &sent) => ended,
        ended = from_linux(&mut from_guest, &mut sink, &received) => ended,
    };
    let is_running = matches!(status.borrow().state, InstanceState::Running);
    let ended = match ended {
        // Linux going away closes the connection too, sometimes before the account says so.
        Ended::GuestClosed | Ended::GuestFailed if !is_running => Ended::Stopped,
        ended => ended,
    };
    let last = match ended {
        Ended::ClientLeft => None,
        Ended::GuestClosed => Some(StreamEvent::Exit(ExitStatus::Code(0))),
        Ended::GuestFailed => Some(StreamEvent::Error(
            ApiError::new(
                ErrorCode::GuestUnreachable,
                "the connection to the SSH server in Linux was lost",
            )
            .with_param("account", instance.command()),
        )),
        Ended::Stopped => Some(StreamEvent::Error(ssh_access::not_running(
            &instance.command(),
        ))),
        Ended::Revoked => Some(StreamEvent::Error(ssh_access::disabled())),
    };
    if let Some(last) = last {
        // Never waited for longer: the stream's place has to come back.
        let _ = tokio::time::timeout(LAST_WORD_LIMIT, send(&mut sink, &last)).await;
    }
    tracing::info!(
        instance = %instance.id,
        sent = sent.load(Ordering::Relaxed),
        received = received.load(Ordering::Relaxed),
        "an SSH connection closed"
    );
    drop(permit);
}

/// Resolves once the account is not running.
async fn stopped(status: &mut watch::Receiver<InstanceStatus>) {
    loop {
        if !matches!(status.borrow_and_update().state, InstanceState::Running) {
            return;
        }
        if status.changed().await.is_err() {
            return;
        }
    }
}

/// The client's bytes, to Linux. After `eof` Linux sees the end of input and may still
/// answer; what Linux no longer takes is dropped, and its own end decides how the stream ends.
async fn to_linux(
    frames: &mut Frames,
    guest: &mut WriteHalf<GuestStream>,
    sent: &AtomicU64,
) -> Ended {
    let mut is_open = true;
    loop {
        match frames.next().await {
            Some(Ok(Frame::Data(bytes))) => {
                if !is_open {
                    continue;
                }
                if guest.write_all(&bytes).await.is_err() || guest.flush().await.is_err() {
                    is_open = false;
                    continue;
                }
                sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Some(Ok(Frame::Control(json))) => {
                match serde_json::from_slice::<StreamCommand>(&json) {
                    Ok(StreamCommand::Eof {}) => {
                        if is_open {
                            let _ = guest.shutdown().await;
                            is_open = false;
                        }
                    }
                    Ok(StreamCommand::Close {}) => return Ended::ClientLeft,
                    // Terminal commands mean nothing to a byte stream.
                    Ok(_) | Err(_) => {}
                }
            }
            Some(Ok(Frame::Stderr(_)) | Err(_)) | None => return Ended::ClientLeft,
        }
    }
}

/// Linux's bytes, to the client.
async fn from_linux(
    guest: &mut ReadHalf<GuestStream>,
    sink: &mut Sink,
    received: &AtomicU64,
) -> Ended {
    let mut buffer = BytesMut::with_capacity(CHUNK);
    loop {
        buffer.reserve(CHUNK);
        match guest.read_buf(&mut buffer).await {
            Ok(0) => return Ended::GuestClosed,
            Ok(count) => {
                received.fetch_add(count as u64, Ordering::Relaxed);
                if sink
                    .send(Frame::Data(buffer.split().freeze()))
                    .await
                    .is_err()
                {
                    return Ended::ClientLeft;
                }
            }
            Err(_) => return Ended::GuestFailed,
        }
    }
}
