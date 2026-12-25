//! How a subagent begins: with an item of whoever starts it. A newer model's names the thread at
//! once and nothing of what it is to do; an older one's has the prompt, and names the thread only
//! as it ends.

use cm_chat_proto::limits::one_line;
use cm_chat_proto::{ItemBody, Timestamp, ToolState};
use serde_json::Value;

use crate::codex::rows::{Place, rows_of, starts_subagent};
use crate::codex::wire::{list, text};
use crate::conversation::tasks::new_task;
use crate::conversation::{Task, TaskKind, TaskState};

/// Whose item it is, and in which turn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Of<'a> {
    /// The thread of the subagent whose it is; none for the conversation itself.
    pub(crate) agent: Option<&'a str>,
    pub(crate) turn: &'a str,
}

/// The thread of the subagent that an item starts, once it names that.
pub(crate) fn thread_in(item: &Value) -> Option<&str> {
    let named = text(item, "agentThreadId");
    let named = named.or_else(|| list(item, "receiverThreadIds").first()?.as_str());
    named.filter(|thread| starts_subagent(item) && !thread.is_empty())
}

/// The task of the subagent that `item` starts, by the id of the row that says so; none where it
/// starts none.
pub(super) fn by(of: Of<'_>, item: &Value) -> Option<Task> {
    if !starts_subagent(item) {
        return None;
    }
    let place = Place {
        turn: of.turn,
        is_opening: false,
        is_over: false,
        is_review: false,
    };
    let row = rows_of(item, place).pop()?;
    let ItemBody::Tool(call) = row.body else {
        return None;
    };
    let word = |key: &str| text(item, key).filter(|word| !word.is_empty());
    let mut task = new_task(&row.id, TaskKind::Agent, row.at);
    let title = call
        .input
        .as_ref()
        .and_then(|input| text(input, "description"));
    task.title = title.unwrap_or_default().to_owned();
    // It goes on however the turn does that started it.
    task.is_background = true;
    task.cli_id = thread_in(item).map(str::to_owned);
    task.model = word("model").map(str::to_owned);
    task.effort = word("reasoningEffort").map(str::to_owned);
    task.parent = of.agent.map(str::to_owned);
    let ending = match call.state {
        ToolState::Running => None,
        ToolState::Error => Some(TaskState::Failed),
        ToolState::Stopped => Some(TaskState::Stopped),
        // It began, and what becomes of it its own thread tells.
        ToolState::Done | ToolState::Unknown => task.cli_id.is_none().then_some(TaskState::Done),
    };
    if let Some(state) = ending {
        task.state = state;
        task.ended_at = call.ended_at;
        task.summary = call.output.unwrap_or_default();
    }
    Some(task)
}

/// One that runs and that nobody heard start.
pub(super) fn unheard(thread: &str, name: &str, now: Timestamp) -> Task {
    let mut task = new_task(&unheard_id(thread), TaskKind::Agent, Some(now));
    task.title = one_line(name);
    task.is_background = true;
    task.cli_id = Some(thread.to_owned());
    task
}

pub(super) fn unheard_id(thread: &str) -> String {
    format!("agent-{thread}")
}

/// `heard` ran before anybody told that it is the one `begun` by an item.
pub(super) fn joined(begun: Task, heard: Task) -> Task {
    let title = if begun.title.is_empty() {
        heard.title
    } else {
        begun.title
    };
    Task {
        title,
        id: begun.id,
        started_at: begun.started_at.or(heard.started_at),
        model: begun.model,
        effort: begun.effort,
        parent: begun.parent,
        ..heard
    }
}
