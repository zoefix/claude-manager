//! Getting `codex app-server` going: `initialize`, then the thread, new or taken up again.

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::TeamJobItem;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::super::host::Host;
use super::super::program::process::{Program, status_words};
use super::super::{End, Input, Message, Output, RunSpec, ends, frame};
use super::rpc::{Incoming, Refused, Rpc, UNKNOWN_METHOD};
use crate::team::agents::{Agent, command};

const INITIALIZE_WAIT: Duration = Duration::from_secs(20);
/// The thread's MCP servers may take a while.
const THREAD_WAIT: Duration = Duration::from_secs(90);

/// An app server with its thread.
pub(super) struct Opened {
    pub(super) rpc: Rpc,
    pub(super) thread: String,
    pub(super) model: Option<String>,
    /// The reasoning effort it said the thread has.
    pub(super) effort: Option<String>,
    /// Its sandbox keeps `.git` read-only, whatever was asked for.
    pub(super) is_restricted: bool,
    /// Whether it runs commands in a sandbox; `None`: it did not say.
    pub(super) is_sandboxed: Option<bool>,
}

pub(super) enum Failed {
    /// The run ends: it was asked to, or it would end the same way by any other road.
    End(End),
    /// This Codex has no such app server: `codex exec` runs it, from now on too.
    Unsupported(String),
    /// The thread was refused for a reason that says nothing about the next: `codex exec` runs it.
    Refused(String),
    /// The thread was refused for its service tier.
    Tier,
}

/// The tier of `spec`'s card, when it is one Codex could name; `None` leaves Codex's own setting.
pub(super) fn tier_of(spec: &RunSpec) -> Option<String> {
    command::value(spec.tier.as_deref())
        .filter(|tier| crate::team::models::is_tier(tier))
        .map(str::to_owned)
}

pub(super) async fn say_without_tier(output: &mpsc::Sender<Output>, tier: &str) {
    let notice = TeamJobItem::Notice {
        text: frame::without_tier(tier),
        is_error: false,
    };
    let _ = output.send(Output::Items(vec![notice])).await;
}

pub(super) struct Opening<'a> {
    pub(super) host: &'a Host,
    pub(super) agent: &'a Agent,
    pub(super) spec: &'a RunSpec,
    /// The conversation to go on with.
    pub(super) session: Option<&'a str>,
    pub(super) input: &'a mut mpsc::Receiver<Input>,
    /// Messages that came meanwhile.
    pub(super) waiting: &'a mut VecDeque<Message>,
    pub(super) output: &'a mpsc::Sender<Output>,
}

impl Opening<'_> {
    /// Opens it, asking for `tier`; without one, which it then forgets, should the thread be
    /// refused for it.
    pub(super) async fn open(&mut self, tier: &mut Option<String>) -> Result<Opened, Failed> {
        match self.once(tier.as_deref()).await {
            Err(Failed::Tier) => {}
            opened => return opened,
        }
        if let Some(refused) = tier.take() {
            say_without_tier(self.output, &refused).await;
        }
        self.once(None).await
    }

    async fn once(&mut self, tier: Option<&str>) -> Result<Opened, Failed> {
        let process = self
            .host
            .start(self.agent, self.spec, vec!["app-server".to_owned()])
            .await
            .map_err(Failed::End)?;
        let mut rpc = Rpc::new(Program::new(process));
        match self.greet(&mut rpc, tier).await {
            Ok(greeted) => Ok(Opened {
                rpc,
                thread: greeted.thread,
                model: greeted.model,
                effort: greeted.effort,
                is_restricted: greeted.is_restricted,
                is_sandboxed: greeted.is_sandboxed,
            }),
            Err(failed) => {
                rpc.end().await;
                Err(failed)
            }
        }
    }

    async fn greet(&mut self, rpc: &mut Rpc, tier: Option<&str>) -> Result<Greeted, Failed> {
        let hello = json!({
            "clientInfo": {
                "name": "claude-manager",
                "title": "Claude Manager",
                "version": cm_proto::VERSION,
            },
            "capabilities": {"experimentalApi": false, "requestAttestation": false},
        });
        let asked = rpc.ask("initialize", hello).await;
        self.answer(rpc, asked, INITIALIZE_WAIT)
            .await
            .map_err(|failure| match failure {
                Failure::End(end) => Failed::End(end),
                Failure::Refused(refused) => Failed::Unsupported(refused.message),
                Failure::Gone(why) => gone(why),
            })?;
        rpc.notify("initialized").await;
        let (method, params) = self.thread(tier);
        let asked = rpc.ask(method, params).await;
        let answer =
            self.answer(rpc, asked, THREAD_WAIT)
                .await
                .map_err(|failure| match failure {
                    Failure::End(end) => Failed::End(end),
                    Failure::Refused(refused)
                        if tier.is_some() && ends::refuses_tier(&refused.message) =>
                    {
                        Failed::Tier
                    }
                    Failure::Refused(refused) => refused_thread(&refused),
                    Failure::Gone(why) => gone(why),
                })?;
        let thread = answer
            .get("thread")
            .and_then(|thread| thread.get("id"))
            .and_then(Value::as_str)
            .filter(|id| crate::team::stream::is_session_id(id))
            .ok_or_else(|| Failed::Unsupported("it gave its thread no id".into()))?
            .to_owned();
        let said = |key: &str, most| {
            answer
                .get(key)
                .and_then(Value::as_str)
                .map(|value| crate::team::stream::clean(value, most))
        };
        Ok(Greeted {
            thread,
            model: said("model", 100),
            effort: said("reasoningEffort", 20),
            is_restricted: answer.get("sandbox").is_some_and(is_restricted),
            is_sandboxed: answer.get("sandbox").and_then(is_sandboxed),
        })
    }

    /// `thread/start` or `thread/resume`: full access and nobody to ask, the instructions, and
    /// the run's own `task` server.
    fn thread(&self, tier: Option<&str>) -> (&'static str, Value) {
        let spec = self.spec;
        let mut params = json!({
            "cwd": cm_platform::without_verbatim_prefix(&spec.worktree).display().to_string(),
            "approvalPolicy": "never",
            "sandbox": "danger-full-access",
            "developerInstructions": spec.instructions,
        });
        let mut config = serde_json::Map::new();
        if let Some(cm) = self.host.cm() {
            config.insert(
                "mcp_servers.task".into(),
                json!({"command": cm, "args": ["team-task", spec.task, spec.tools.token]}),
            );
        }
        let effort = spec.effort.as_deref().or(self.agent.effort.as_deref());
        if let Some(effort) = command::value(effort) {
            config.insert("model_reasoning_effort".into(), json!(effort));
        }
        params["config"] = Value::Object(config);
        let model = spec.model.as_deref().or(self.agent.model.as_deref());
        if let Some(model) = command::value(model) {
            params["model"] = json!(model);
        }
        // Without one on its card the person's own setting stands.
        if let Some(tier) = tier {
            params["serviceTier"] = json!(tier);
        }
        match self.session {
            Some(session) => {
                params["threadId"] = json!(session);
                params["excludeTurns"] = json!(true);
                ("thread/resume", params)
            }
            None => ("thread/start", params),
        }
    }

    /// The answer to request `asked`, taking what else comes meanwhile.
    async fn answer(
        &mut self,
        rpc: &mut Rpc,
        asked: u64,
        limit: Duration,
    ) -> Result<Value, Failure> {
        let deadline = Instant::now() + limit;
        loop {
            tokio::select! {
                incoming = rpc.next() => match incoming {
                    Incoming::Answer { id, result } if id == asked => {
                        return result.map_err(Failure::Refused);
                    }
                    Incoming::Request { id, .. } => {
                        rpc.refuse(&id, "not now").await;
                    }
                    Incoming::Stderr(items) => {
                        if !items.is_empty() {
                            let _ = self.output.send(Output::Items(items)).await;
                        }
                    }
                    Incoming::Ended(status) => {
                        let said = rpc.stderr();
                        let why = match said.trim() {
                            "" => status_words(status),
                            said => ends::detail(said),
                        };
                        return Err(Failure::Gone(why));
                    }
                    Incoming::Answer { .. } | Incoming::Notice { .. } => {}
                },
                given = self.input.recv() => match given {
                    Some(Input::Message { message, .. }) => self.waiting.push_back(message),
                    Some(Input::CloseMenu(_)) => {}
                    Some(Input::PauseSoon { .. }) => return Err(Failure::End(End::Paused)),
                    Some(Input::Stop) | None => return Err(Failure::End(End::Stopped)),
                },
                () = tokio::time::sleep_until(deadline) => {
                    return Err(Failure::Gone("it did not answer in time".into()));
                }
            }
        }
    }
}

/// What a thread answered with.
struct Greeted {
    thread: String,
    model: Option<String>,
    effort: Option<String>,
    is_restricted: bool,
    is_sandboxed: Option<bool>,
}

enum Failure {
    End(End),
    Refused(Refused),
    /// It ended, or said nothing for too long.
    Gone(String),
}

/// A server that ended or said nothing is one this Codex lacks, unless it said the thread is
/// another's: `codex exec` would be refused the same way.
fn gone(why: String) -> Failed {
    if ends::is_open_elsewhere(&why) {
        return Failed::End(ends::of_start(&why));
    }
    Failed::Unsupported(why)
}

/// Whether a `SandboxPolicy` keeps `.git` read-only: Codex's workspace and read-only sandboxes
/// do.
pub(super) fn is_restricted(policy: &Value) -> bool {
    matches!(
        policy.get("type").and_then(Value::as_str),
        Some("workspaceWrite" | "readOnly")
    )
}

/// Whether a `SandboxPolicy` runs commands in a sandbox: all but full access do, also one
/// unknown here; `None` for what is no policy.
pub(super) fn is_sandboxed(policy: &Value) -> Option<bool> {
    let kind = policy.get("type")?.as_str()?;
    Some(kind != "dangerFullAccess")
}

fn refused_thread(refused: &Refused) -> Failed {
    let is_unknown = refused.code == UNKNOWN_METHOD || refused.message.contains("unknown variant");
    if is_unknown {
        return Failed::Unsupported(refused.message.clone());
    }
    match ends::of_start(&refused.message) {
        End::CannotStart { detail } => Failed::Refused(detail),
        end => Failed::End(end),
    }
}
