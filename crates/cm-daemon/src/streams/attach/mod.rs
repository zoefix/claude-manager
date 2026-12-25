//! `terminal.attach`: checks, starts the account if needed (reporting each phase), opens the
//! session, and relays bytes both ways until the program exits or the client leaves. With
//! `host`, the session goes to a chat host instead (`held`), which keeps it after the client
//! leaves.

mod answers;
mod checks;
pub(crate) mod clipboard;
mod held;
mod opening;
mod relay;

use std::sync::Arc;

use cm_model::{Instance, InstanceId, Preferences, Provider, SessionId};
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, AttachParams, AttachTerminal, Attached, ClientKind, Frame, FrameCodec, Program,
    Response, SessionKind, StreamEvent, provider,
};
use futures::StreamExt;
use futures::stream::{SplitSink, SplitStream};
use tokio::sync::watch;
use tokio_util::codec::Framed;

use self::checks::validate;
use self::clipboard::ClipboardGate;
use self::opening::{EarlyInput, await_codex, await_ready, bring_up};
use self::relay::relay;
use super::send;
use crate::chat::guest_folder;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::handlers::folders;
use crate::instance::{InstanceHandle, SessionOpen};
use crate::resolve;
use crate::runtime::SessionRequest;

type Sink = SplitSink<Framed<IpcStream, FrameCodec>, Frame>;
type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

struct Prepared {
    instance: Instance,
    handle: InstanceHandle,
    request: SessionRequest,
    kind: SessionKind,
    origin: String,
    /// Whether the client takes copies from Linux, and the preference that allows them.
    clipboard: bool,
    preferences: watch::Receiver<Preferences>,
    /// A sub-session Claude opened itself counts toward the account's task limit until the
    /// session ends, which drops this.
    sub_session: Option<crate::team::SubSessionGuard>,
}

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: AttachTerminal,
    client: ClientKind,
) {
    let AttachTerminal {
        session: params,
        host,
    } = params;
    if let Some(slot) = host {
        held::serve(daemon, framed, id, params, slot, client).await;
        return;
    }
    let (mut sink, frames) = framed.split();
    let taken = crate::chat::claims::taken_up(&params.program);
    let prepared = match prepare(&daemon, params, client).await {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = send(&mut sink, &Response::new(id, Err(error))).await;
            return;
        }
    };
    if let Some(session) = &taken
        && let Err(error) = daemon
            .chat
            .claim_for_app(prepared.instance.id, session)
            .await
    {
        let _ = send(&mut sink, &Response::new(id, Err(error))).await;
        return;
    }
    let session_id = SessionId::generate();
    let accepted = serde_json::to_value(Attached { session_id }).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    run(&daemon, sink, frames, prepared, session_id, client).await;
}

async fn prepare(
    daemon: &Daemon,
    params: AttachParams,
    client: ClientKind,
) -> Result<Prepared, ApiError> {
    validate(&params)?;
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    let kind = match params.program {
        Program::Claude { .. } => SessionKind::Claude,
        Program::Shell { .. } => SessionKind::Shell,
    };
    if kind == SessionKind::Claude {
        // Said before the account is started for it.
        provider::require(&instance, Provider::Claude)?;
    }
    if handle.status().state != cm_proto::InstanceState::Running {
        // Starting it needs the sign-in; say so before the session is accepted.
        daemon.auth.permit(&instance)?;
    }
    let cwd = folders::require_shared(daemon, &instance, &params.cwd).await?;
    let sub_session = params
        .sub_session
        .then(|| daemon.team.open_sub_session(instance.id));
    Ok(Prepared {
        sub_session,
        instance,
        handle,
        kind,
        origin: params.origin,
        clipboard: params.clipboard,
        preferences: daemon.preferences.subscribe(),
        request: SessionRequest {
            program: params.program,
            cwd,
            tty: params.tty,
            env: params.env,
            is_command_line: client == ClientKind::Cli,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: Vec::new(),
            engine: Default::default(),
        },
    })
}

/// Why a session did not get to run.
enum Interrupted {
    ClientLeft,
    Failed(ApiError),
}

/// Has the account's Codex there for its own program, which is about to run in `folder` of this
/// computer.
async fn codex_ready(
    codex: &dyn CodexAccounts,
    account: InstanceId,
    folder: &str,
) -> Result<(), ApiError> {
    match guest_folder(folder) {
        Some(folder) => codex.ready_in(account, &folder).await,
        None => codex.ready(account).await,
    }
}

async fn run(
    daemon: &Daemon,
    mut sink: Sink,
    mut frames: Frames,
    prepared: Prepared,
    session_id: SessionId,
    client: ClientKind,
) {
    let mut early = EarlyInput::default();
    let mut waited = bring_up(&prepared.handle, &mut sink, &mut frames, &mut early).await;
    let SessionRequest { program, cwd, .. } = &prepared.request;
    if waited.is_ok()
        && program.provider() == Some(Provider::Codex)
        // A `codex` that somebody installed there themselves is a command like any other.
        && prepared.instance.has(Provider::Codex)
    {
        let ready = codex_ready(&*daemon.codex, prepared.instance.id, cwd);
        waited = await_codex(ready, &prepared.handle, &mut sink, &mut frames, &mut early).await;
    }
    match waited {
        Ok(()) => {}
        Err(Interrupted::ClientLeft) => return,
        Err(Interrupted::Failed(error)) => {
            let _ = send(&mut sink, &StreamEvent::Error(error)).await;
            return;
        }
    }
    let is_tty = prepared.request.tty.is_some();
    let clipboard = ClipboardGate::new(prepared.clipboard, prepared.preferences);
    let open = SessionOpen {
        id: session_id,
        request: prepared.request,
        kind: prepared.kind,
        client,
        origin: prepared.origin,
    };
    let mut opened = match prepared.handle.open_session(open).await {
        Ok(opened) => opened,
        Err(error) => {
            let _ = send(&mut sink, &StreamEvent::Error(error)).await;
            return;
        }
    };
    if let Some(ready) = opened.io.ready.take() {
        let is_claude = prepared.kind == SessionKind::Claude;
        let waiting = await_ready(
            ready,
            &prepared.handle,
            is_claude,
            &mut sink,
            &mut frames,
            &mut early,
        );
        match waiting.await {
            Ok(()) => {}
            // Dropping the session ends it.
            Err(Interrupted::ClientLeft) => return,
            Err(Interrupted::Failed(error)) => {
                let _ = send(&mut sink, &StreamEvent::Error(error)).await;
                return;
            }
        }
    }
    tracing::info!(instance = %prepared.instance.id, session = %session_id, ?client, "session opened");
    if send(&mut sink, &StreamEvent::Ready {}).await.is_err() {
        return;
    }
    let accepts_images = is_tty && matches!(prepared.kind, SessionKind::Claude);
    relay(
        sink,
        frames,
        opened,
        early,
        is_tty,
        accepts_images,
        clipboard,
    )
    .await;
    tracing::info!(session = %session_id, "session closed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::NoCodex;

    #[tokio::test]
    async fn codex_hears_of_a_terminals_folder_as_linux_names_it() {
        let codex = NoCodex::default();
        for folder in ["/Users/me/app", r"C:\Users\me\app"] {
            let ready = codex_ready(&codex, InstanceId::generate(), folder).await;
            assert_eq!(
                ready.unwrap_err().code,
                cm_proto::ErrorCode::CodexNotInstalled
            );
        }
        assert_eq!(
            *codex.wanted_in.lock().unwrap(),
            ["/Users/me/app", "/mnt/cm-host/c/Users/me/app"]
        );
    }
}
