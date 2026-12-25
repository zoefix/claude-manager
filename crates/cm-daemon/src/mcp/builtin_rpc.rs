//! The MCP servers the daemon answers itself (`crew`, `task`, `ssh`), over the connection an account's
//! hub handed over: newline-delimited JSON-RPC 2.0 with the methods a tools server needs.
//! Each `tools/call` runs on its own task, so slow tools never hold up the others; one whose
//! client asked to hear of it says how far it is (`builtin_progress.rs`). A server whose tools
//! change while it runs (a plugin's) says so with `notifications/tools/list_changed`.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

pub(crate) use super::builtin_progress::Progress;
use super::builtin_progress::{Called, Out, token};
use super::{GuestPipe, ToGuest};

/// Newest first; an unknown version gets the newest.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_BAD_LINES: u32 = 64;
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What sets one server apart from another.
pub(crate) struct Settings {
    /// `serverInfo.name`.
    pub(crate) name: &'static str,
    /// Left out of `initialize` when empty.
    pub(crate) instructions: &'static str,
    /// Longest request line, in bytes.
    pub(crate) max_line: usize,
    /// Tool calls one connection may have running at once.
    pub(crate) max_calls: usize,
    /// The refusal past `max_calls`: the call's own error, which says it did not run.
    pub(crate) busy: &'static str,
}

/// The tools of one connection.
#[async_trait]
pub(crate) trait Tools: Send + Sync + 'static {
    fn definitions(&self) -> Value;

    /// The `result` of a `tools/call`: `{"content": […], "isError": …}`. Dropped when the
    /// client cancels the call or the connection ends. `progress` tells the client how far it is.
    async fn call(&self, name: String, arguments: Value, progress: Progress) -> Value;

    /// The same with what the client says beside the arguments (`_meta`), for tools that go by
    /// which call it is.
    async fn call_with(
        &self,
        name: String,
        arguments: Value,
        _meta: Value,
        progress: Progress,
    ) -> Value {
        self.call(name, arguments, progress).await
    }
}

/// A tool's answer: one JSON object in a text block.
pub(crate) fn answer(outcome: Result<Value, String>) -> Value {
    let (body, is_error) = match outcome {
        Ok(body) => (body, false),
        Err(error) => (json!({"error": error}), true),
    };
    json!({
        "content": [{"type": "text", "text": body.to_string()}],
        "isError": is_error,
    })
}

/// A call that runs.
struct Running {
    serial: u64,
    task: AbortHandle,
    /// Set once its answer is written; dropped unset, the answer was lost.
    answered: watch::Sender<bool>,
}

/// Serves one connection until it ends or `cancel` fires; running calls end with it.
pub(crate) async fn serve(
    settings: &Settings,
    tools: Arc<dyn Tools>,
    pipe: GuestPipe,
    cancel: CancellationToken,
) {
    serve_changing(settings, tools, pipe, cancel, None).await;
}

/// [`serve`] for tools that change: each move of `changes` after the client listed them tells it
/// to list them again.
pub(crate) async fn serve_changing(
    settings: &Settings,
    tools: Arc<dyn Tools>,
    pipe: GuestPipe,
    cancel: CancellationToken,
    mut changes: Option<watch::Receiver<u64>>,
) {
    let is_changing = changes.is_some();
    let mut is_listed = false;
    let GuestPipe { input, mut output } = pipe;
    let (outs, mut out) = mpsc::channel::<Out>(settings.max_calls * 4);
    let mut calls: HashMap<String, Running> = HashMap::new();
    let mut serials = 0;
    let mut line = Vec::new();
    let mut is_skipping = false;
    let mut bad_lines = 0;
    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            chunk = output.recv() => {
                let Some(chunk) = chunk else { break };
                for part in chunk.split_inclusive(|byte| *byte == b'\n') {
                    let (text, is_end) = match part.strip_suffix(b"\n") {
                        Some(text) => (text, true),
                        None => (part, false),
                    };
                    if !is_skipping {
                        if line.len() + text.len() > settings.max_line {
                            line.clear();
                            is_skipping = true;
                        } else {
                            line.extend_from_slice(text);
                        }
                    }
                    if !is_end {
                        continue;
                    }
                    if is_skipping {
                        is_skipping = false;
                        bad_lines += 1;
                        let _ = send(&input, error(&Value::Null, INVALID_REQUEST, "the request is too large")).await;
                        continue;
                    }
                    let message = std::mem::take(&mut line);
                    if message.iter().all(u8::is_ascii_whitespace) {
                        continue;
                    }
                    let mut connection = Connection {
                        settings,
                        tools: &tools,
                        outs: &outs,
                        calls: &mut calls,
                        serials: &mut serials,
                        is_changing,
                        is_listed: &mut is_listed,
                    };
                    if let Some(reply) = connection.handle(&message) {
                        if reply.is_error { bad_lines += 1; }
                        if !send(&input, reply.text).await { break; }
                    }
                }
                if bad_lines > MAX_BAD_LINES {
                    tracing::info!(server = settings.name, "closed an MCP connection that sent too many unreadable lines");
                    break;
                }
            }
            Some(said) = out.recv() => {
                // What a call that is over says, or one cancelled, is not written.
                match said {
                    Out::Answer { call, text } => {
                        let Some(running) = calls.remove(&call.key) else { continue };
                        if running.serial != call.serial {
                            calls.insert(call.key, running);
                            continue;
                        }
                        if !send(&input, text).await { break; }
                        running.answered.send_replace(true);
                    }
                    Out::Progress { call, text } => {
                        let is_running = calls
                            .get(&call.key)
                            .is_some_and(|running| running.serial == call.serial);
                        if is_running && !send(&input, text).await { break; }
                    }
                }
            }
            is_changed = changed(&mut changes) => {
                if is_changed && is_listed && !send(&input, LIST_CHANGED.to_owned()).await {
                    break;
                }
            }
        }
    }
    for call in calls.into_values() {
        call.task.abort();
    }
}

const LIST_CHANGED: &str = r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#;

/// Whether `changes` moved; never, without one or once its sender is gone.
async fn changed(changes: &mut Option<watch::Receiver<u64>>) -> bool {
    let Some(receiver) = changes else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_ok() {
        return true;
    }
    *changes = None;
    false
}

struct Reply {
    text: String,
    is_error: bool,
}

struct Connection<'a> {
    settings: &'a Settings,
    tools: &'a Arc<dyn Tools>,
    outs: &'a mpsc::Sender<Out>,
    calls: &'a mut HashMap<String, Running>,
    /// Calls so far.
    serials: &'a mut u64,
    is_changing: bool,
    is_listed: &'a mut bool,
}

impl Connection<'_> {
    fn handle(&mut self, message: &[u8]) -> Option<Reply> {
        let failed = |id: &Value, code, text| {
            Some(Reply {
                text: error(id, code, text),
                is_error: true,
            })
        };
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(message) else {
            return failed(&Value::Null, PARSE_ERROR, "not a JSON-RPC message");
        };
        let id = object
            .remove("id")
            .filter(|id| matches!(id, Value::String(_) | Value::Number(_)));
        let params = object.remove("params").unwrap_or(Value::Null);
        let method = match object.remove("method") {
            Some(Value::String(method)) => method,
            // A response: the server never asks anything, so there is nothing to match.
            None if object.contains_key("result") || object.contains_key("error") => return None,
            _ => return failed(&id.unwrap_or(Value::Null), INVALID_REQUEST, "no method"),
        };
        let Some(id) = id else {
            if method == "notifications/cancelled"
                && let Some(request) = params.get("requestId")
                && let Some(call) = self.calls.remove(&request.to_string())
            {
                call.task.abort();
            }
            return None;
        };
        let answer = match method.as_str() {
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = PROTOCOL_VERSIONS
                    .iter()
                    .find(|known| Some(**known) == requested)
                    .unwrap_or(&PROTOCOL_VERSIONS[0]);
                let mut answer = json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": self.is_changing}},
                    "serverInfo": {"name": self.settings.name, "version": cm_proto::VERSION},
                });
                if !self.settings.instructions.is_empty() {
                    answer["instructions"] = json!(self.settings.instructions);
                }
                result(&id, answer)
            }
            "ping" => result(&id, json!({})),
            "tools/list" => {
                *self.is_listed = true;
                result(&id, json!({"tools": self.tools.definitions()}))
            }
            "tools/call" => return self.call(id, &params),
            _ => return failed(&id, METHOD_NOT_FOUND, "unknown method"),
        };
        Some(Reply {
            text: answer,
            is_error: false,
        })
    }

    fn call(&mut self, id: Value, params: &Value) -> Option<Reply> {
        let failed = |code, text| {
            Some(Reply {
                text: error(&id, code, text),
                is_error: true,
            })
        };
        let Some(name) = params
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return failed(INVALID_PARAMS, "tools/call needs a tool name");
        };
        let key = id.to_string();
        if self.calls.contains_key(&key) {
            return failed(INVALID_REQUEST, "a call with this id is still running");
        }
        if self.calls.len() >= self.settings.max_calls {
            // A tool's error, which its caller reads, rather than a request it got wrong.
            return Some(Reply {
                text: result(&id, answer(Err(self.settings.busy.to_owned()))),
                is_error: false,
            });
        }
        let given = |key: &str| params.get(key).cloned().unwrap_or(Value::Null);
        let (arguments, meta) = (given("arguments"), given("_meta"));
        let token = token(params);
        // Whether clients ask to hear of their calls, which only they can say.
        tracing::debug!(
            server = self.settings.name,
            has_progress_token = token.is_some(),
            "a tool call came"
        );
        *self.serials += 1;
        let call = Called {
            key: key.clone(),
            serial: *self.serials,
        };
        let (answered, written) = watch::channel(false);
        let progress = Progress::new(token, call.clone(), self.outs.clone(), written);
        let tools = Arc::clone(self.tools);
        let outs = self.outs.clone();
        let task = tokio::spawn(async move {
            let answer = tokio::select! {
                answer = tools.call_with(name, arguments, meta, progress.clone()) => answer,
                never = progress.beat() => match never {},
            };
            let text = result(&id, answer);
            let _ = outs.send(Out::Answer { call, text }).await;
        });
        self.calls.insert(
            key,
            Running {
                serial: *self.serials,
                task: task.abort_handle(),
                answered,
            },
        );
        None
    }
}

async fn send(input: &mpsc::Sender<ToGuest>, mut text: String) -> bool {
    text.push('\n');
    input.send(ToGuest::Data(Bytes::from(text))).await.is_ok()
}

fn result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
#[path = "builtin_rpc_tests.rs"]
mod tests;
