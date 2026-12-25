//! The commands that go on without their turn as the desktop's panel shows them, and the newest
//! of those that ended.

use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{DESKTOP_TASK_RESULT_BYTES, one_line};
use serde_json::Value;

use super::command::{Command, name};
use super::tail;
use crate::codex::wire::{millis, text};
use crate::conversation::tasks::new_task;
use crate::conversation::{Task, TaskKind, TaskState};

/// Tasks kept that have ended; one that runs is never dropped.
const KEPT_ENDED: usize = 50;
/// How a command ends that was stopped: with no code of its own, or with that of a signal.
const STOPPED: [i64; 3] = [-1, 137, 143];

/// Oldest first, one of each id.
#[derive(Debug, Clone, Default)]
pub(super) struct Tasks(Vec<Task>);

impl Tasks {
    pub(super) fn all(&self) -> &[Task] {
        &self.0
    }

    /// `command` is a task from now on, in place of one of its id that was taken for ended.
    pub(super) fn begin(&mut self, command: &mut Command) {
        command.is_task = true;
        self.0.retain(|task| task.id != command.id);
        let mut task = new_task(&command.id, TaskKind::Shell, command.started_at);
        task.title = one_line(command.line.trim_start());
        task.command.clone_from(&command.line);
        task.result = std::mem::take(&mut command.tail);
        task.parent = Some(command.place.thread.clone());
        // Viewers offer to stop only what has one.
        task.cli_id = Some(command.id.clone());
        self.0.push(task);
    }

    pub(super) fn wrote(&mut self, id: &str, piece: &str) {
        if let Some(task) = self.find(id) {
            tail::append(&mut task.result, piece);
        }
    }

    /// The task `id` ended as `item` tells, and wrote what that has of it; whether there is such
    /// a task.
    pub(super) fn end(&mut self, id: &str, item: &Value, now: Timestamp) -> bool {
        let Some(task) = self.find(id) else {
            return false;
        };
        task.state = end_state(item);
        task.ended_at = millis(item, "completedAtMs").or(Some(now));
        if let Some(output) = name(item, "aggregatedOutput") {
            task.set_result(tail::end_of(output, DESKTOP_TASK_RESULT_BYTES));
        }
        self.drop_oldest();
        true
    }

    /// Nobody can tell any more what becomes of those that run.
    pub(super) fn give_up(&mut self, now: Timestamp) {
        for task in &mut self.0 {
            if task.state == TaskState::Running {
                task.state = TaskState::Stopped;
                task.ended_at = Some(now);
            }
        }
        self.drop_oldest();
    }

    /// What they take in memory, about.
    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(Task::bytes).sum()
    }

    fn find(&mut self, id: &str) -> Option<&mut Task> {
        self.0.iter_mut().find(|task| task.id == id)
    }

    /// Of too many that ended, those that did so first.
    fn drop_oldest(&mut self) {
        let has_ended = |task: &Task| task.state != TaskState::Running;
        let ended = self.0.iter().filter(|task| has_ended(task)).count();
        for _ in KEPT_ENDED..ended {
            let oldest = self
                .0
                .iter()
                .enumerate()
                .filter(|(_, task)| has_ended(task))
                .min_by_key(|(_, task)| task.ended_at)
                .map(|(at, _)| at);
            if let Some(at) = oldest {
                self.0.remove(at);
            }
        }
    }
}

fn end_state(item: &Value) -> TaskState {
    let code = item.get("exitCode").and_then(Value::as_i64);
    match (text(item, "status"), code) {
        (Some("declined"), _) => TaskState::Stopped,
        (_, Some(code)) if STOPPED.contains(&code) => TaskState::Stopped,
        (Some("failed"), _) => TaskState::Failed,
        (_, Some(code)) if code != 0 => TaskState::Failed,
        _ => TaskState::Done,
    }
}
