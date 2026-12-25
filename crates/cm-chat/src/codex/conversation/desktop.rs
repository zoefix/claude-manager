//! What only the desktop shows of the conversation, and the commands of its panel. What the
//! server says to those is kept with the command's key.

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopAction, DesktopOrg, DesktopOutcome, DesktopOutcomeAction,
    DesktopOutcomeResult, DesktopPlanItem, DesktopRefresh, DesktopUltracode,
};
use cm_chat_proto::limits::{
    DESKTOP_OUTCOMES, MAX_DESKTOP_BYTES, MAX_DESKTOP_CARD_BYTES, cut_chars, encoded_len,
};
use cm_chat_proto::{ChatCommandResult, Timestamp, ViewerRequest};
use serde_json::{Map, Value, json};

use super::CodexConversation;
use super::lines::Ask;
use super::mcp::Servers;
use crate::codex::wire::{list, text};
use crate::conversation::keys::Kept;
use crate::conversation::tasks::desktop_tasks;
use crate::conversation::{CommandOutcome, CommandRefused, ViewerDesktopCommand};

/// Room for the tasks' list around them.
const TASKS_ROOM: usize = 1024;
const MAX_REASON_CHARS: usize = 300;

#[derive(Debug, Default)]
pub(super) struct Desktop {
    /// Counts up whenever [`CodexConversation::chat_desktop`] may give something new.
    pub(super) revision: u64,
    pub(super) plan: Vec<DesktopPlanItem>,
    pub(super) servers: Servers,
    outcomes: Vec<DesktopOutcome>,
    /// Commands the server has yet to answer, by their keys.
    pending: Vec<(String, DesktopOutcomeAction)>,
    /// Those of them that wait for a subagent to stop: the key, and its thread.
    stops: Vec<(String, String)>,
    pub(super) compacting_since: Option<Timestamp>,
    /// Characters of the text streamed since the conversation was taken up.
    pub(super) stream_chars: u64,
}

impl Desktop {
    pub(super) fn bytes(&self) -> usize {
        encoded_len(&self.plan).unwrap_or(0)
            + self.servers.bytes()
            + encoded_len(&self.outcomes).unwrap_or(0)
    }

    /// What became of a command, for the panel that waits for it: the last word on it counts.
    pub(super) fn tell(
        &mut self,
        key: String,
        action: DesktopOutcomeAction,
        result: DesktopOutcomeResult,
        reason: Option<String>,
    ) {
        self.outcomes.retain(|outcome| outcome.key != key);
        self.outcomes.push(DesktopOutcome {
            key,
            action,
            result,
            reason,
        });
        if self.outcomes.len() > DESKTOP_OUTCOMES {
            self.outcomes.remove(0);
        }
        self.revision += 1;
    }
}

/// Why not, within its bounds; nothing where nothing is said.
pub(super) fn reason_of(words: &str) -> Option<String> {
    let words = cut_chars(words.trim(), MAX_REASON_CHARS);
    (!words.is_empty()).then(|| words.to_owned())
}

/// Why the server refused something.
pub(super) fn reason_in(error: &Value) -> Option<String> {
    reason_of(text(error, "message")?)
}

impl CodexConversation {
    pub(super) fn on_desktop_command(&mut self, given: ViewerDesktopCommand) -> CommandOutcome {
        let ViewerDesktopCommand {
            capabilities,
            command,
            ..
        } = given;
        command.validate()?;
        command.check_rights(&capabilities)?;
        if !self.goes_by(&command.chat) {
            return Err(CommandRefused::OtherChat);
        }
        if let Some(Kept::Result(result)) = self.desktop_keys.result_of(&command.key, self.now) {
            return Ok(result);
        }
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        if !self.is_open() {
            return Err(CommandRefused::NotReady);
        }
        let key = command.key;
        let outcome = match command.action {
            DesktopAction::SetTier { tier } => self
                .controls
                .set_tier(&tier)
                .map(|()| ChatCommandResult::Done),
            DesktopAction::TellNow => {
                self.tell_now();
                Ok(ChatCommandResult::Done)
            }
            DesktopAction::StopTask { task } => self.stop_task(&key, &task),
            DesktopAction::ReconnectMcp { server } => self.reconnect_mcp(&key, server),
            DesktopAction::Refresh {
                what: DesktopRefresh::Mcp,
            } => {
                self.look_at_servers();
                Ok(ChatCommandResult::Done)
            }
            // The rest of what the panel reads comes by itself here, and no menu holds a terminal.
            DesktopAction::Refresh { .. } | DesktopAction::CloseMenu => Ok(ChatCommandResult::Done),
            DesktopAction::SetUltracode { .. }
            | DesktopAction::SetFast { .. }
            | DesktopAction::SetOutputStyle { .. }
            | DesktopAction::SetEngine { .. }
            | DesktopAction::AnswerAppRequest { .. } => Err(CommandRefused::NotOffered),
        };
        if let Ok(result) = &outcome {
            self.desktop_keys.remember(&key, self.now, result);
        }
        outcome
    }

    fn pending(&mut self, key: &str, action: DesktopOutcomeAction) {
        self.desktop.pending.push((key.to_owned(), action));
    }

    /// One stop per task at a time: asking again while one runs waits for the same answer.
    fn stop_task(&mut self, key: &str, task: &str) -> CommandOutcome {
        if let Some(thread) = self.subagents.running(task).map(str::to_owned) {
            self.pending(key, DesktopOutcomeAction::StopTask);
            self.desktop.stops.push((key.to_owned(), thread.clone()));
            self.desktop.revision += 1;
            self.stop_subagent(&thread);
            return Ok(ChatCommandResult::Done);
        }
        let place = self.running.place_of(task).ok_or(CommandRefused::NoTask)?;
        if self.running.stopping().contains(&task) {
            return Ok(ChatCommandResult::Done);
        }
        let place = place.clone();
        self.running.note_stopping(task);
        self.desktop.revision += 1;
        self.pending(key, DesktopOutcomeAction::StopTask);
        let (key, task) = (key.to_owned(), task.to_owned());
        match place.process {
            Some(process) => self.end_task(key, task, &place.thread, &process),
            None => {
                let params = Map::from_iter([("threadId".to_owned(), json!(place.thread))]);
                self.ask(
                    "thread/backgroundTerminals/list",
                    params,
                    Ask::FindTask { key, task },
                );
            }
        }
        Ok(ChatCommandResult::Done)
    }

    /// What became of stopping the subagent `thread`, for the panel, if that asked for it.
    pub(super) fn subagent_stopped(&mut self, thread: &str, result: Result<(), &Value>) {
        let stops = std::mem::take(&mut self.desktop.stops);
        let (of_it, others): (Vec<_>, Vec<_>) = stops.into_iter().partition(|(_, of)| of == thread);
        self.desktop.stops = others;
        for (key, _) in of_it {
            self.answered(&key, result);
        }
    }

    fn end_task(&mut self, key: String, task: String, thread: &str, process: &str) {
        let params = Map::from_iter([
            ("threadId".to_owned(), json!(thread)),
            ("processId".to_owned(), json!(process)),
        ]);
        self.ask(
            "thread/backgroundTerminals/terminate",
            params,
            Ask::EndTask { key, task },
        );
    }

    pub(super) fn on_task_found(
        &mut self,
        key: String,
        task: &str,
        outcome: Result<&Value, &Value>,
    ) {
        let answer = match outcome {
            Ok(answer) => answer,
            Err(error) => {
                self.running.keep_running(task);
                self.answered(&key, Err(error));
                return;
            }
        };
        let Some(place) = self.running.place_of(task).cloned() else {
            // It ended by itself meanwhile.
            self.answered(&key, Ok(()));
            return;
        };
        let process = list(answer, "data")
            .iter()
            .find(|one| text(one, "itemId") == Some(&place.item))
            .and_then(|one| text(one, "processId"));
        match process {
            Some(process) => self.end_task(key, task.to_owned(), &place.thread, process),
            None => {
                self.task_is_gone(task);
                self.answered(&key, Ok(()));
            }
        }
    }

    pub(super) fn on_task_stopped(
        &mut self,
        key: String,
        task: &str,
        outcome: Result<&Value, &Value>,
    ) {
        match outcome {
            Ok(answer) => {
                if answer.get("terminated") == Some(&Value::Bool(false)) {
                    self.task_is_gone(task);
                }
                // Else its own end follows.
                self.answered(&key, Ok(()));
            }
            Err(error) => {
                self.running.keep_running(task);
                self.answered(&key, Err(error));
            }
        }
    }

    /// The server knows no such command any more, and its end was not heard.
    fn task_is_gone(&mut self, task: &str) {
        if let Some(place) = self.running.place_of(task).cloned() {
            self.command_is_gone(&place.turn, &place.item);
        }
    }

    /// What the server made of a command that waits for its answer.
    fn answered(&mut self, key: &str, result: Result<(), &Value>) {
        let pending = &mut self.desktop.pending;
        let Some(at) = pending.iter().position(|(waiting, _)| waiting == key) else {
            return;
        };
        let (key, action) = pending.remove(at);
        let (result, reason) = match result {
            Ok(()) => (DesktopOutcomeResult::Done, None),
            Err(error) => (DesktopOutcomeResult::Failed, reason_in(error)),
        };
        self.desktop.tell(key, action, result, reason);
    }

    /// The connection is gone: nothing it was asked for the panel will be answered.
    pub(super) fn fail_desktop_outcomes(&mut self) {
        let pending: Vec<String> = self
            .desktop
            .pending
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        for key in pending {
            self.answered(&key, Err(&Value::Null));
        }
        self.desktop.stops.clear();
        self.servers_out_of_reach();
        let stopping: Vec<String> = self
            .running
            .stopping()
            .into_iter()
            .map(str::to_owned)
            .collect();
        for task in stopping {
            self.running.keep_running(&task);
        }
    }

    /// Counts up whenever [`Self::chat_desktop`] may give something new: the service builds and
    /// sends it only when this moved since it last sent.
    pub fn desktop_revision(&self) -> u64 {
        self.desktop.revision
    }

    /// `chat.desktop`: what only the desktop shows, the panel's tasks with it.
    pub fn chat_desktop(&self) -> ChatDesktop {
        let desktop = &self.desktop;
        let mut view = ChatDesktop {
            chat: self.chat.clone(),
            org: DesktopOrg {
                marketplace: None,
                uses_plugin_dir: false,
                plugin_version: None,
                tier: None,
                is_managed: None,
                has_skipped_prompt: false,
            },
            base_ref: None,
            usage: self.usage.view(),
            context: None,
            mcp_servers: desktop.servers.view(),
            plan: desktop.plan.clone(),
            commands: self.commands(),
            suggestion: None,
            session_cwd: Some(self.folder.now().to_owned()),
            modes: self.controls.desktop_modes(),
            ultracode: DesktopUltracode::default(),
            announcements: None,
            attention: None,
            stream_chars: u32::try_from(desktop.stream_chars).unwrap_or(u32::MAX),
            tasks: Vec::new(),
            cli: None,
            outcomes: desktop.outcomes.clone(),
            cards: Vec::new(),
            is_clearing: false,
            compacting_since: desktop.compacting_since,
            usage_limit: self.limit.clone(),
            engine: None,
            account_dialog: None,
            lacks_tools: false,
        };
        let mut size = encoded_len(&view).unwrap_or(MAX_DESKTOP_BYTES);
        if size + TASKS_ROOM > MAX_DESKTOP_BYTES {
            view.commands.clear();
            view.plan.clear();
            size = encoded_len(&view).unwrap_or(MAX_DESKTOP_BYTES);
        }
        let room = MAX_DESKTOP_BYTES.saturating_sub(size + TASKS_ROOM);
        view.cards = self.card_inputs(room.min(MAX_DESKTOP_CARD_BYTES));
        let room = room.saturating_sub(encoded_len(&view.cards).unwrap_or(room));
        view.tasks = desktop_tasks(self.tasks(), room, &self.stopping_tasks());
        view
    }

    /// The tasks a stop is on its way for.
    fn stopping_tasks(&self) -> Vec<&str> {
        let is_stopping = |thread: &str| self.is_stopping(thread);
        let subagents = self.subagents.tasks().iter();
        let subagents = subagents.filter(|task| task.cli_id.as_deref().is_some_and(is_stopping));
        let stopping = subagents.map(|task| task.id.as_str());
        stopping.chain(self.running.stopping()).collect()
    }
}
