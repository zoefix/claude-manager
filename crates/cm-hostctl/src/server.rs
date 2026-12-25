//! The MCP server loop: requests from Claude Code, answered as each finishes.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::audit::Audit;
use crate::context::Context;
use crate::protocol::{self, Message};
use crate::shell::{shell_name, watch};
use crate::tools;

/// Longest request line accepted; typed text and stdin are far below it.
const MAX_LINE: usize = 32 * 1024 * 1024;
/// How long calls in flight may still answer once input ends (the bridge allows 30 s).
const FINISH_GRACE: Duration = Duration::from_secs(25);

type Running = Arc<Mutex<HashMap<String, AbortHandle>>>;

/// Serves until `input` ends or `stop` resolves, then stops what the connection started.
pub(crate) async fn serve(
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin + Send + 'static,
    context: Arc<Context>,
    audit: Option<Audit>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    let (sender, mut outgoing) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut output = output;
        while let Some(line) = outgoing.recv().await {
            output.write_all(line.as_bytes()).await?;
            output.write_all(b"\n").await?;
            output.flush().await?;
        }
        Ok::<_, io::Error>(())
    });
    let running: Running = Arc::default();
    let audit = audit.map(Arc::new);
    let watching = tokio::spawn(watch(context.processes.clone()));
    let mut input = input;
    let mut line = Vec::new();
    tokio::pin!(stop);
    let mut is_stopped = false;
    loop {
        line.clear();
        let read = tokio::select! {
            read = read_line(&mut input, &mut line) => read?,
            () = &mut stop => {
                is_stopped = true;
                break;
            }
        };
        if read == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        match protocol::parse(text) {
            Message::Request { id, method, params } => {
                handle(
                    id,
                    &method,
                    params,
                    &context,
                    &sender,
                    &running,
                    audit.clone(),
                );
            }
            Message::Notification { method, params } => {
                if method == "notifications/cancelled"
                    && let Some(request) = params.get("requestId")
                    && let Some(call) = running
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&request.to_string())
                {
                    call.abort();
                }
            }
            Message::Invalid {
                id: Some(id),
                code,
                message,
            } => {
                let _ = sender.send(protocol::error(&id, code, message));
            }
            Message::Invalid { id: None, .. } | Message::Response => {}
        }
    }
    context.leave_line();
    if !is_stopped {
        // Input ended: let calls in flight answer, as a pipe-fed client expects, unless the
        // daemon asks us to stop first; either way what we started is stopped below.
        let deadline = tokio::time::Instant::now() + FINISH_GRACE;
        let answered = async {
            while !running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
                && tokio::time::Instant::now() < deadline
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::select! {
            () = answered => {}
            () = &mut stop => {}
        }
    }
    // Before the calls are dropped, which would force what they run to stop at once.
    context.finish().await;
    for (_, call) in running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
    {
        call.abort();
    }
    watching.abort();
    drop(sender);
    writer.await.map_err(io::Error::other)?
}

fn handle(
    id: Value,
    method: &str,
    params: Value,
    context: &Arc<Context>,
    sender: &mpsc::UnboundedSender<String>,
    running: &Running,
    audit: Option<Arc<Audit>>,
) {
    let answer = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            protocol::result(
                &id,
                json!({
                    "protocolVersion": protocol::negotiate(requested),
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "cm-hostctl", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": instructions(context),
                }),
            )
        }
        "ping" => protocol::result(&id, json!({})),
        "tools/list" => protocol::result(&id, json!({ "tools": tools::definitions() })),
        "tools/call" => {
            let Some(name) = params
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
            else {
                let _ = sender.send(protocol::error(
                    &id,
                    protocol::INVALID_PARAMS,
                    "tools/call needs a tool name",
                ));
                return;
            };
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            let key = id.to_string();
            let context = Arc::clone(context);
            let sender = sender.clone();
            let done = Arc::clone(running);
            let task_key = key.clone();
            let task = tokio::spawn(async move {
                let started = Instant::now();
                let result = tools::call(&name, arguments, &context).await;
                let is_error = result["isError"].as_bool().unwrap_or(false);
                if let Some(audit) = audit {
                    audit.record(&name, started.elapsed(), is_error);
                }
                done.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&task_key);
                let _ = sender.send(protocol::result(&id, result));
            });
            running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, task.abort_handle());
            return;
        }
        _ => protocol::error(&id, protocol::METHOD_NOT_FOUND, "unknown method"),
    };
    let _ = sender.send(answer);
}

/// One line into `line`, without its limit: an overlong line is skipped whole.
async fn read_line(
    input: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> io::Result<usize> {
    let mut total = 0;
    let mut is_overlong = false;
    loop {
        let available = input.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        let (used, is_done) = match available.iter().position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (available.len(), false),
        };
        if !is_overlong {
            if line.len() + used > MAX_LINE {
                is_overlong = true;
                line.clear();
                tracing::warn!("skipping a request larger than {MAX_LINE} bytes");
            } else {
                line.extend_from_slice(&available[..used]);
            }
        }
        input.consume(used);
        total += used;
        if is_done {
            return Ok(total);
        }
    }
}

fn instructions(context: &Context) -> String {
    let computer = if cfg!(windows) { "Windows PC" } else { "Mac" };
    let paths = if cfg!(windows) {
        "Shared folders that Linux sees under /mnt/cm-host/<drive>/… are <DRIVE>:\\… here; \
         `cwd` accepts either form."
    } else {
        "Shared folders have the same path here as in Linux."
    };
    format!(
        "These tools act on the user's real {computer}, not on the Linux machine you run in.\n\
         - Commands (`run`, `job_start`) use {shell}; the default folder is {folder}. {paths}\n\
         - Builds, test suites and package installs run here at lower priority, and at most \
           two run at once across all Claude Manager accounts, so one may wait for its turn \
           (first come, first served; `build_queue` shows the line). \
           Start long builds with `job_start` (with `detached: true` if they must go on after \
           this session ends) and follow them with `job_read`; set `cwd` to the project \
           folder (its Linux path works for a shared folder).\n\
         - Look before acting: `screenshot` returns an image with a shot id; `ui_tree` and \
           `ui_find` list controls with ids. Prefer `ui_act` or `click` with `element`; \
           otherwise click pixel positions from the latest screenshot.\n\
         - Bring an application to the front (`app_activate`) before typing or pressing keys, \
           and stop if it fails: keys go to whatever app is in front, which `key` and `type` \
           name in their results.\n\
         - After acting, check the result with a new screenshot or `wait_for`.\n\
         - This is the user's own computer: do not close or change their unrelated work, and \
           ask before destructive actions.",
        shell = shell_name(),
        folder = context.folder.display(),
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::io::{AsyncReadExt, BufReader};

    use super::*;

    async fn exchange(requests: &[Value]) -> Vec<Value> {
        let input: String = requests
            .iter()
            .map(|request| format!("{request}\n"))
            .collect();
        let (desktop, _run) = crate::platform::run_desktop();
        let context = Arc::new(Context::new(desktop, std::env::temp_dir(), None, None));
        let (client, server) = tokio::io::duplex(1 << 20);
        let (mut client_read, _client_write) = tokio::io::split(client);
        serve(
            BufReader::new(input.as_bytes()),
            server,
            context,
            None,
            std::future::pending(),
        )
        .await
        .unwrap();
        let mut output = String::new();
        client_read.read_to_string(&mut output).await.unwrap();
        output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[tokio::test]
    async fn answers_initialize_list_and_calls_and_errors() {
        let answers = exchange(&[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run","arguments":{"command":"echo hi"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"nope"}),
        ])
        .await;
        let by_id = |id: i64| {
            answers
                .iter()
                .find(|answer| answer["id"] == id)
                .cloned()
                .unwrap()
        };
        assert_eq!(by_id(1)["result"]["protocolVersion"], "2025-03-26");
        let instructions = by_id(1)["result"]["instructions"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(instructions.contains("real Mac"));
        assert!(instructions.contains("at most two run at once"));
        assert!(by_id(2)["result"]["tools"].as_array().unwrap().len() >= 20);
        let call = by_id(3);
        assert_eq!(call["result"]["isError"], false);
        assert!(
            call["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("hi")
        );
        assert_eq!(by_id(4)["error"]["code"], protocol::METHOD_NOT_FOUND);
    }

    /// The daemon asks a connection to stop while its input has ended and a call still runs:
    /// it must not sit out the grace period (the daemon kills it first, leaving what it
    /// started running) but stop what it started and leave at once.
    #[tokio::test]
    async fn a_stop_during_the_grace_period_ends_what_was_started() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let command = format!("echo $$ > '{}'; exec sleep 300", pid_file.display());
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"run","arguments":{"command": command, "timeout_ms": 600_000}}});
        let input = format!("{request}\n");
        let (desktop, _run) = crate::platform::run_desktop();
        let context = Arc::new(Context::new(desktop, dir.path().to_owned(), None, None));
        let (_client, server) = tokio::io::duplex(1 << 20);
        let started = std::time::Instant::now();
        // The input has ended long before the command runs.
        let once_it_runs = async {
            while !std::fs::read_to_string(&pid_file).is_ok_and(|text| text.ends_with('\n')) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        serve(
            BufReader::new(input.as_bytes()),
            server,
            context,
            None,
            once_it_runs,
        )
        .await
        .unwrap();
        assert!(started.elapsed() < FINISH_GRACE, "it waited out the grace");
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let pid = nix::unistd::Pid::from_raw(pid);
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while nix::sys::signal::kill(pid, None).is_ok() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            nix::sys::signal::kill(pid, None).is_err(),
            "the command still runs"
        );
    }
}
