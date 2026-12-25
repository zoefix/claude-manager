//! The relay's lines, read in order: each to what it is about.

use serde_json::{Value, json};

use super::streams::Said;
use super::{CodexConversation, Phase};
use crate::codex::usage;
use crate::codex::wire::{Message, hand_down_cuts, read, text};

/// What the official server is asked, by what is done with the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ask {
    /// `thread/start`, `thread/resume` or `thread/fork`.
    Open,
    /// A page of the history, read on from the one before.
    Page,
    /// A part of a page that was too long, once more.
    Mend,
    /// The message on its way: `turn/start`, or `turn/steer` into the turn that runs; an order
    /// by its own request.
    Send,
    /// What an order is to run on, told before it goes.
    PrepareOrder,
    /// The person's reason beside a refusal.
    Reason,
    Interrupt {
        thread: String,
        turn: String,
    },
    /// A stop's `thread/backgroundTerminals/list`, `terminate` and `clean`.
    StopList(String),
    StopOne(String),
    Clean(String),
    /// Which commands a thread still runs whose turns are over.
    StillRunning(String),
    /// Who the subagents are, and to be told of one from now on.
    Subagents,
    Join(String),
    /// A task to stop: first where it runs, then the stop itself.
    FindTask {
        key: String,
        task: String,
    },
    EndTask {
        key: String,
        task: String,
    },
    /// How the MCP servers stand, all of them or one, after they were loaded anew so often.
    McpServers(u32),
    McpServer {
        name: String,
        loads: u32,
    },
    ReloadMcp(String),
    Skills,
}

/// Lines kept while the history is being read.
const MAX_HELD: usize = 4000;

/// JSON-RPC's "method not found".
const UNSUPPORTED: i64 = -32601;

impl CodexConversation {
    pub(super) fn on_line(&mut self, line: u64, mut value: Value) {
        if line <= self.link.last_line {
            return;
        }
        self.link.last_line = line;
        if self.is_ended() {
            return;
        }
        hand_down_cuts(&mut value);
        let Some(message) = read(&value) else {
            return;
        };
        match message {
            Message::Relay { kind, line } => self.on_relay(kind, line),
            Message::Answer { id, outcome } => self.on_answer(id, outcome),
            _ if self.phase == Phase::Open => self.follow(message),
            _ => self.hold(value),
        }
    }

    /// Before the conversation is open here only what the server still waits for counts, how its
    /// MCP servers start and what it warns of: the history tells the rest. While that is being
    /// read on, whatever happens waits its turn.
    fn hold(&mut self, line: Value) {
        let is_wanted = self.is_reading()
            || matches!(
                read(&line),
                Some(Message::Request { .. })
                    | Some(Message::Note {
                        method: "serverRequest/resolved"
                            | "mcpServer/startupStatus/updated"
                            | "warning",
                        ..
                    })
            );
        if is_wanted && self.link.held.len() < MAX_HELD {
            self.link.held.push(line);
        }
    }

    /// What was heard before the conversation was open, now that it is.
    pub(super) fn follow_held(&mut self) {
        for line in std::mem::take(&mut self.link.held) {
            if let Some(message) = read(&line) {
                self.follow(message);
            }
        }
    }

    /// The server tells every connection of the other conversations' threads too, what their
    /// subagents ask among it: that is for whoever shows those, and gets no answer here.
    fn follow(&mut self, message: Message<'_>) {
        let (Message::Request { method, params, .. } | Message::Note { method, params }) = message
        else {
            return;
        };
        if let Some(thread) = text(params, "threadId").filter(|thread| *thread != self.main) {
            let Some(known) = self.threads.get_mut(thread) else {
                return;
            };
            let is_for_all = matches!(method, "thread/status/changed" | "thread/readState/changed");
            known.is_heard |= !is_for_all;
        }
        match message {
            Message::Request { id, method, params } => self.on_request(id, method, params),
            Message::Note { method, params } => self.on_note(method, params),
            Message::Answer { .. } | Message::Relay { .. } => {}
        }
    }

    /// An answer to something asked over this connection; any other is nobody's.
    fn on_answer(&mut self, id: &Value, outcome: Result<&Value, &Value>) {
        let Some(ask) = id.as_str().and_then(|id| self.asks.remove(id)) else {
            return;
        };
        match ask {
            Ask::Open => self.on_opened(outcome),
            Ask::Page => self.on_page_answer(outcome),
            Ask::Mend => self.on_read_again(outcome),
            Ask::Send => self.on_sent(outcome),
            Ask::PrepareOrder => self.on_order_prepared(outcome),
            // The refusal itself went; a turn that is over has nobody to tell why.
            Ask::Reason => {}
            Ask::Interrupt { thread, turn } => self.on_interrupted(&thread, &turn, outcome),
            Ask::StopList(thread) => self.on_stop_list(&thread, outcome),
            Ask::StopOne(thread) | Ask::Clean(thread) => {
                if outcome.is_err() {
                    self.commands_left();
                }
                self.on_stop_step(&thread);
            }
            Ask::StillRunning(thread) => self.on_still_running(&thread, outcome),
            Ask::Subagents => self.on_subagents(outcome),
            Ask::Join(thread) => self.on_joined(&thread, outcome),
            Ask::FindTask { key, task } => self.on_task_found(key, &task, outcome),
            Ask::EndTask { key, task } => self.on_task_stopped(key, &task, outcome),
            Ask::McpServers(loads) => self.on_servers_listed(loads, outcome),
            Ask::McpServer { name, loads } => self.on_server_read(&name, loads, outcome),
            Ask::ReloadMcp(key) => self.on_mcp_reloaded(&key, outcome),
            Ask::Skills => self.on_skills(outcome),
        }
    }

    /// The server asks something of this app that it does not know.
    pub(super) fn refuse_request(&mut self, id: &Value) {
        self.send_line(json!({
            "id": id,
            "error": { "code": UNSUPPORTED, "message": "not supported by this client" },
        }));
    }

    fn is_main(&self, params: &Value) -> bool {
        text(params, "threadId").is_none_or(|thread| thread == self.main)
    }

    fn on_note(&mut self, method: &str, params: &Value) {
        let thread = text(params, "threadId").unwrap_or(&self.main).to_owned();
        let turn = text(params, "turnId").unwrap_or_default();
        let item = text(params, "itemId").unwrap_or_default();
        let piece = text(params, "delta").unwrap_or_default();
        match method {
            "turn/started" => self.on_turn_started(&thread, params),
            "turn/completed" => self.on_turn_completed(&thread, params),
            "thread/status/changed" => self.on_thread_status(&thread, params),
            "item/started" => self.on_item_started(&thread, params),
            "item/completed" => self.on_item_completed(&thread, params),
            "item/fileChange/patchUpdated" => self.on_patch(&thread, params),
            "item/commandExecution/outputDelta" => {
                if self.running.wrote(turn, item, piece) {
                    self.desktop.revision += 1;
                }
            }
            "item/commandExecution/terminalInteraction" => {
                self.threads.of(&thread).waited.note(method, params);
            }
            "serverRequest/resolved" => {
                if let Some(id) = params.get("requestId") {
                    self.on_resolved(&thread, id);
                }
            }
            "account/rateLimits/updated" => {
                if self.usage.on_limits(params) {
                    self.desktop.revision += 1;
                }
            }
            "item/agentMessage/delta" if !self.is_main(params) => {
                self.subagents.says(&thread, item, piece);
            }
            _ if !self.is_main(params) => {}
            "item/agentMessage/delta" | "item/plan/delta" => {
                self.stream(turn, item, Said::Words, piece);
            }
            "item/reasoning/summaryTextDelta" => {
                let part = params.get("summaryIndex").and_then(Value::as_u64);
                self.stream(turn, item, Said::Thought(part.unwrap_or(0)), piece);
            }
            "error" => self.on_error(params),
            "model/rerouted" => self.controls.on_rerouted(params),
            "thread/settings/updated" => self.controls.on_settings(params),
            "thread/tokenUsage/updated" => {
                if self.usage.on_tokens(params) {
                    self.desktop.revision += 1;
                }
            }
            "turn/plan/updated" => {
                self.desktop.plan = usage::plan_of(params);
                self.desktop.revision += 1;
            }
            "mcpServer/startupStatus/updated" => self.on_mcp_server(params),
            "warning" => self.on_warning(params),
            "skills/changed" => self.find_skills(),
            "hook/completed" => {
                if let Some(row) = usage::blocked_row(params) {
                    self.put_row(row);
                } else if let Some(why) = usage::refused_message(params) {
                    self.turn.turned_away = Some(why);
                }
            }
            _ => {}
        }
    }
}
