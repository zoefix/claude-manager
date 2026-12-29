//! Terminal sessions, log tails and chat viewers. Terminal input travels as a raw request
//! body, with the session's handle in a header, so large pastes skip JSON encoding. Each
//! stream belongs to the window that opened it. A terminal on an SSH server is opened with its
//! own command and then used through the same commands as one in an account, and so is a
//! session the daemon holds for a chat host.

use bytes::Bytes;
use cm_proto::{
    ApiError, AttachChatHost, AttachTerminal, MAX_PASTE_IMAGE_BYTES, OpenSshTerminal, TailLogs,
};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody, Request};
use tauri::{Runtime, State, Webview};

use super::raw_body;

use crate::link::DaemonLink;
use crate::streams::Leave;
use crate::streams::chat::{ChatWatchRequest, ChatWatches};
use crate::streams::logs::LogTails;
use crate::streams::terminal::image::Request as ImageRequest;
use crate::streams::terminal::{Input, Target, Terminals};

const HANDLE_HEADER: &str = "cm-terminal";
/// The window splits larger pastes; this only guards against a runaway caller.
const MAX_WRITE_BYTES: usize = 1024 * 1024;

/// A new session in an account (`request`), held for a chat host when its `host` names one;
/// or a held session again (`chatHost`, the parameters of `chatHost.attach`).
#[tauri::command]
pub(crate) async fn terminal_open(
    webview: Webview,
    link: State<'_, DaemonLink>,
    terminals: State<'_, Terminals>,
    request: Option<AttachTerminal>,
    chat_host: Option<AttachChatHost>,
    channel: Channel<InvokeResponseBody>,
) -> Result<u32, ApiError> {
    let target = match (request, chat_host) {
        (Some(request), None) => Target::Account(Box::new(request)),
        (None, Some(params)) => Target::Held(params),
        _ => {
            return Err(ApiError::invalid_request(
                "a terminal opens a new session or a chat host's, one of them",
            ));
        }
    };
    terminals.open(webview.label(), link.options().clone(), target, channel)
}

/// A login shell on a registered SSH server, used like an account's terminal afterwards.
#[tauri::command]
pub(crate) async fn ssh_terminal_open(
    webview: Webview,
    link: State<'_, DaemonLink>,
    terminals: State<'_, Terminals>,
    request: OpenSshTerminal,
    channel: Channel<InvokeResponseBody>,
) -> Result<u32, ApiError> {
    terminals.open(
        webview.label(),
        link.options().clone(),
        Target::SshServer(request),
        channel,
    )
}

#[tauri::command]
pub(crate) async fn terminal_write<R: Runtime>(
    webview: Webview<R>,
    terminals: State<'_, Terminals>,
    request: Request<'_>,
) -> Result<(), ApiError> {
    let handle = request
        .headers()
        .get(HANDLE_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| ApiError::invalid_request("terminal input needs its session's handle"))?;
    let data = raw_body::decode(
        request.body(),
        MAX_WRITE_BYTES,
        || ApiError::invalid_request("terminal input must be raw bytes"),
        || ApiError::invalid_request("terminal input is too large"),
    )?;
    terminals
        .send(
            webview.label(),
            handle,
            Input::Data(Bytes::from(data.into_owned())),
        )
        .await
}

#[tauri::command]
pub(crate) async fn terminal_image(
    webview: Webview,
    terminals: State<'_, Terminals>,
    request: Request<'_>,
) -> Result<(), ApiError> {
    image_window(&webview)?;
    let handle = request
        .headers()
        .get(HANDLE_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| ApiError::invalid_request("image paste needs its terminal's handle"))?;
    let bytes = raw_body::decode(
        request.body(),
        MAX_PASTE_IMAGE_BYTES,
        || ApiError::invalid_request("image paste must be raw PNG bytes"),
        || ApiError::invalid_request("paste a PNG up to 8 MiB"),
    )?;
    let (image, completion) = ImageRequest::png(&bytes)?;
    terminals
        .send(webview.label(), handle, Input::Image(image))
        .await?;
    completion.await.map_err(|_| ApiError::disconnected())??;
    Ok(())
}

#[tauri::command]
pub(crate) async fn terminal_clipboard_image(
    webview: Webview,
    terminals: State<'_, Terminals>,
    handle: u32,
) -> Result<tauri::ipc::Response, ApiError> {
    image_window(&webview)?;
    terminals.check_image(webview.label(), handle).await?;
    let captured = crate::streams::terminal::image::capture().await?;
    image_window(&webview)?;
    terminals.check_image(webview.label(), handle).await?;
    Ok(tauri::ipc::Response::new(captured.into_bytes()))
}

fn image_window(webview: &Webview) -> Result<(), ApiError> {
    if webview.label() != "main" || !crate::focus::has_focus(&webview.window()) {
        return Err(ApiError::invalid_request(
            "image paste needs the focused main window",
        ));
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn terminal_resize(
    webview: Webview,
    terminals: State<'_, Terminals>,
    handle: u32,
    cols: u16,
    rows: u16,
) -> Result<(), ApiError> {
    terminals
        .send(webview.label(), handle, Input::Resize { cols, rows })
        .await
}

/// Takes a held chat's terminal size back from the phone that has it, before any input sent
/// after this.
#[tauri::command]
pub(crate) async fn terminal_take_size(
    webview: Webview,
    terminals: State<'_, Terminals>,
    handle: u32,
) -> Result<(), ApiError> {
    terminals
        .send(webview.label(), handle, Input::TakeSize)
        .await
}

/// The window rendered `bytes` more bytes of output.
#[tauri::command]
pub(crate) async fn terminal_ack(
    webview: Webview,
    terminals: State<'_, Terminals>,
    handle: u32,
    bytes: u32,
) -> Result<(), ApiError> {
    terminals
        .send(webview.label(), handle, Input::Ack(bytes))
        .await
}

/// Detaches from the session, which ends its program. With `detach`, a session the daemon
/// holds for a chat host keeps running; one it doesn't still ends.
#[tauri::command]
pub(crate) fn terminal_close(
    webview: Webview,
    terminals: State<'_, Terminals>,
    handle: u32,
    detach: Option<bool>,
) {
    let leave = if detach == Some(true) {
        Leave::Detach
    } else {
        Leave::Close
    };
    terminals.close(webview.label(), handle, leave);
}

#[tauri::command]
pub(crate) async fn logs_open(
    webview: Webview,
    link: State<'_, DaemonLink>,
    tails: State<'_, LogTails>,
    request: TailLogs,
    channel: Channel<InvokeResponseBody>,
) -> Result<u32, ApiError> {
    tails.open(webview.label(), link.options().clone(), request, channel)
}

#[tauri::command]
pub(crate) fn logs_close(webview: Webview, tails: State<'_, LogTails>, handle: u32) {
    tails.close(webview.label(), handle);
}

/// One place of this window watching a conversation the daemon runs (`chat.watch`):
/// `request` is its parameters without `viewer.window`, which is this window's label.
#[tauri::command]
pub(crate) async fn chat_watch_open(
    webview: Webview,
    link: State<'_, DaemonLink>,
    watches: State<'_, ChatWatches>,
    request: Value,
    channel: Channel<InvokeResponseBody>,
) -> Result<u32, ApiError> {
    let request = ChatWatchRequest::decode(request)?;
    watches.open(webview.label(), link.options().clone(), request, channel)
}

/// The window handled `messages` more of the watch's messages.
#[tauri::command]
pub(crate) async fn chat_watch_ack(
    webview: Webview,
    watches: State<'_, ChatWatches>,
    handle: u32,
    messages: u32,
) -> Result<(), ApiError> {
    watches.ack(webview.label(), handle, messages).await
}

/// Stops watching; the daemon lets the viewer go.
#[tauri::command]
pub(crate) fn chat_watch_close(webview: Webview, watches: State<'_, ChatWatches>, handle: u32) {
    watches.close(webview.label(), handle);
}
