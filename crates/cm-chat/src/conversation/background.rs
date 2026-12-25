//! Subagents and background tasks as their events come in, and the conversation's one row for a
//! background task that ended, updated in place by a later word about it.

use cm_chat_proto::ItemBody;
use cm_chat_proto::limits::{MAX_TOOL_OUTPUT_BYTES, cut_chars, head_and_tail};

use super::items::Entry;
use super::tasks::result_of;
use super::tools::is_in_worktree;
use super::{Conversation, new_item};
use crate::wire::BridgeEvent;

const MAX_TITLE_CHARS: usize = 2000;

impl Conversation {
    /// Adds or updates the row of the task `id`, once it is a background task that ended.
    fn note_task_result(&mut self, id: &str) {
        let Some(task) = self.tasks.find(|task| task.id == id) else {
            return;
        };
        let Some((state, summary)) = result_of(task) else {
            return;
        };
        let body = ItemBody::TaskResult {
            task: task.id.clone(),
            title: cut_chars(&task.title, MAX_TITLE_CHARS).to_owned(),
            state,
            summary,
        };
        let row = format!("task-result-{}", task.id);
        if self.items.contains(&row) {
            self.change_item(&row, |entry| entry.item.body = body);
        } else {
            self.add_item(Entry::new(new_item(row, body)));
        }
    }

    /// A command that had to wait for its turn has begun by the time its task ends: its call
    /// says so at last, as it does when the conversation is read from its record.
    fn answer_late(&mut self, task: Option<&str>, answer: &str) {
        let Some(call) = self.tasks.call_moved_as(task).map(str::to_owned) else {
            return;
        };
        let output = head_and_tail(answer, MAX_TOOL_OUTPUT_BYTES);
        let full = output.total.map(|_| answer.to_owned());
        self.change_item(&call, |entry| {
            if let ItemBody::Tool(call) = &mut entry.item.body {
                call.output = Some(output.text);
                call.output_total = output.total;
                entry.full = full;
            }
        });
    }

    fn task_of_agent(&self, agent: &str) -> Option<String> {
        self.tasks
            .find(|task| task.cli_id.as_deref() == Some(agent))
            .map(|task| task.id.clone())
    }

    pub(super) fn on_background(&mut self, event: &BridgeEvent) {
        match event {
            BridgeEvent::AgentStart {
                tool,
                agent,
                description,
                agent_type,
                is_background,
                parent,
            } => self.tasks.start_agent(
                (tool.as_deref(), agent, parent.as_deref()),
                description,
                agent_type,
                *is_background,
                self.now,
            ),
            BridgeEvent::AgentEnd {
                agent,
                reason,
                answer,
            } => {
                self.tasks.end_agent(agent, reason, answer, self.now);
                if let Some(id) = self.task_of_agent(agent) {
                    self.note_task_result(&id);
                }
            }
            BridgeEvent::AgentStep {
                agent,
                model,
                effort,
            } => self.tasks.set_agent_run(agent, model, effort.as_deref()),
            BridgeEvent::TaskEnd {
                task,
                tool,
                status,
                summary,
                result,
            } => {
                let ended = self.tasks.end_task(
                    (task.as_deref(), tool.as_deref()),
                    status,
                    summary,
                    result,
                    self.now,
                );
                match ended {
                    Some(id) => self.note_task_result(&id),
                    None => self.answer_late(task.as_deref(), result),
                }
            }
            BridgeEvent::TaskStop { task, ok: true, .. } => {
                // Stopped as the CLI says it is, without waiting for its notification.
                self.tasks.mark_stopped(task, self.now);
                if let Some(id) = self.task_of_agent(task) {
                    self.note_task_result(&id);
                }
            }
            BridgeEvent::TaskOutput {
                task,
                text,
                is_unreadable: false,
            } => self.tasks.set_output(task, text),
            BridgeEvent::TasksInflight { tasks } => self.tasks.match_in_flight(tasks, self.now),
            BridgeEvent::AgentWorktree {
                agent,
                path,
                branch: Some(branch),
            } if !is_in_worktree(path, self.worktree.as_ref()) => {
                self.tasks.set_branch(Some(agent), None, branch);
            }
            _ => {}
        }
    }
}
