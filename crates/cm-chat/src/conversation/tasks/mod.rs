//! What the session has running on the side: subagents, background commands and whatever else
//! the CLI reports, as the desktop's `tasks/taskModel.ts` keeps them. Only the desktop shows
//! them; the conversation gets a row when a background task ends.

use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{
    DESKTOP_STEP_OUTPUT_BYTES, DESKTOP_TASK_RESULT_BYTES, cut_bytes, cut_chars,
};
use cm_chat_proto::{TaskEnd, ToolState};
use serde_json::Value;

mod fit;
mod list;
mod moved;
mod running;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use list::Tasks;
pub(crate) use running::running_tasks;
pub(crate) use view::desktop_tasks;

const MAX_TASKS: usize = 400;
const MAX_STEPS: usize = 200;
const MAX_RESULT_CHARS: usize = 256 * 1024;
const HANDBACK_TOOL: &str = "SubagentHandback";
/// Room for what a task or a step holds beside its texts.
const RECORD_ROOM: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Agent,
    Shell,
    Monitor,
    Workflow,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// A call a subagent made.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: String,
    pub tool: String,
    pub input: Value,
    pub state: ToolState,
    /// What it gave back: its first [`DESKTOP_STEP_OUTPUT_BYTES`], all the panel shows.
    pub output: String,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub is_blocked: bool,
    /// Turned down, so it never ran.
    pub is_refused: bool,
    /// What it takes in memory, about, as last counted.
    bytes: usize,
}

impl Step {
    pub(crate) fn new(id: &str, tool: &str, input: Value, started_at: Timestamp) -> Self {
        let mut step = Self {
            id: id.to_owned(),
            tool: tool.to_owned(),
            input,
            state: ToolState::Running,
            output: String::new(),
            started_at,
            ended_at: None,
            is_blocked: false,
            is_refused: false,
            bytes: 0,
        };
        step.count();
        step
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    fn count(&mut self) {
        self.bytes = RECORD_ROOM
            + self.id.len()
            + self.tool.len()
            + self.output.len()
            + super::memory::value_bytes(&self.input);
    }

    /// The same call once it is over.
    pub(crate) fn ended(mut self, (state, output): (ToolState, &str), at: Timestamp) -> Self {
        self.end((state, output, false), at);
        self
    }

    fn end(&mut self, (state, output, is_blocked): (ToolState, &str, bool), now: Timestamp) {
        self.state = state;
        self.output = cut_bytes(output, DESKTOP_STEP_OUTPUT_BYTES).to_owned();
        self.is_blocked = is_blocked;
        self.ended_at = Some(now);
        self.count();
    }

    /// Lets its input and most of its output go.
    fn lean(&mut self) {
        self.input = Value::Null;
        let kept = cut_bytes(&self.output, LEAN_STEP_OUTPUT_BYTES).len();
        self.output.truncate(kept);
        self.count();
    }
}

/// What a step made lean keeps of its output.
const LEAN_STEP_OUTPUT_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    /// The call that started it when there was one, else the CLI's own id for it.
    pub id: String,
    pub kind: TaskKind,
    pub title: String,
    /// Which agent it runs, or the CLI's word for a kind of task without a name here.
    pub detail: String,
    pub command: String,
    pub state: TaskState,
    /// It is over, `Done` as far as anyone knows: nothing says whether it did what it was to.
    pub is_end_untold: bool,
    /// It outlives the call that started it: the turn may end while it runs.
    pub is_background: bool,
    pub started_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
    /// What the CLI calls it: an agent's id, or a background task's.
    pub cli_id: Option<String>,
    /// The newest of its calls, at most [`MAX_STEPS`]; fewer once memory runs short.
    pub steps: Vec<Step>,
    /// How many calls it made in all.
    pub step_count: u32,
    /// The CLI's own line on how it ended.
    pub summary: String,
    /// A subagent's answer, or the tail of what a command wrote: its first
    /// [`DESKTOP_TASK_RESULT_BYTES`], all the panel shows.
    pub result: String,
    /// The whole result's length in bytes, when `result` holds only its start.
    pub result_total: Option<u32>,
    /// The subagent handed its report back: what else comes as its result only points to it.
    pub is_handed_back: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The branch of the worktree a subagent works in.
    pub branch: Option<String>,
    /// The `cli_id` of the subagent that started it; none for one of the main loop.
    pub parent: Option<String>,
}

/// A main-loop or subagent call, as far as a task needs it.
#[derive(Debug, Clone)]
pub(crate) struct CallSeen {
    pub(crate) tool: String,
    pub(crate) input: Value,
    pub(crate) started_at: Timestamp,
}

pub(crate) fn task_kind_of(tool: &str, input: &Value) -> Option<TaskKind> {
    match tool {
        "Agent" | "Task" => Some(TaskKind::Agent),
        "Monitor" => Some(TaskKind::Monitor),
        "Workflow" => Some(TaskKind::Workflow),
        "Bash" if input.get("run_in_background") == Some(&Value::Bool(true)) => {
            Some(TaskKind::Shell)
        }
        _ => None,
    }
}

fn string_field(input: &Value, key: &str) -> String {
    input
        .get(key)
        .and_then(Value::as_str)
        .map_or_else(String::new, |text| text.trim().to_owned())
}

fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or_default()
}

fn title_from(input: &Value) -> String {
    [
        string_field(input, "description"),
        string_field(input, "name"),
    ]
    .into_iter()
    .find(|title| !title.is_empty())
    .unwrap_or_else(|| first_line(&string_field(input, "command")).to_owned())
}

impl Task {
    /// A call it made as that stands now: in its place where it is known, else the newest.
    pub(crate) fn put_step(&mut self, step: Step) {
        if let Some(known) = self.steps.iter_mut().find(|known| known.id == step.id) {
            *known = step;
            return;
        }
        self.steps.push(step);
        self.step_count = self.step_count.saturating_add(1);
        if self.steps.len() > MAX_STEPS {
            self.steps.remove(0);
        }
    }

    /// Its result, as far as the panel shows it, and the whole one's length.
    pub(crate) fn set_result(&mut self, text: &str) {
        let whole = cut_chars(text, MAX_RESULT_CHARS);
        let kept = cut_bytes(whole, DESKTOP_TASK_RESULT_BYTES);
        self.result_total =
            (kept.len() < whole.len()).then(|| u32::try_from(whole.len()).unwrap_or(u32::MAX));
        self.result = kept.to_owned();
    }

    /// Keeps at most `kept` bytes of its result; the whole one's length stays told.
    fn cut_result(&mut self, kept: usize) {
        let cut = cut_bytes(&self.result, kept).len();
        if cut < self.result.len() {
            let whole = self
                .result_total
                .map_or(self.result.len(), |total| total as usize);
            self.result_total = Some(u32::try_from(whole).unwrap_or(u32::MAX));
            self.result.truncate(cut);
        }
    }

    /// What it takes in memory, about.
    pub(crate) fn bytes(&self) -> usize {
        let texts = [
            self.id.as_str(),
            &self.title,
            &self.detail,
            &self.command,
            &self.summary,
            &self.result,
            self.cli_id.as_deref().unwrap_or_default(),
            self.model.as_deref().unwrap_or_default(),
            self.effort.as_deref().unwrap_or_default(),
            self.branch.as_deref().unwrap_or_default(),
            self.parent.as_deref().unwrap_or_default(),
        ];
        RECORD_ROOM
            + texts.iter().map(|text| text.len()).sum::<usize>()
            + self.steps.iter().map(Step::bytes).sum::<usize>()
    }
}

pub(crate) fn new_task(id: &str, kind: TaskKind, started_at: Option<Timestamp>) -> Task {
    Task {
        id: id.to_owned(),
        kind,
        title: String::new(),
        detail: String::new(),
        command: String::new(),
        state: TaskState::Running,
        is_end_untold: false,
        is_background: kind != TaskKind::Agent,
        started_at,
        ended_at: None,
        cli_id: None,
        steps: Vec::new(),
        step_count: 0,
        summary: String::new(),
        result: String::new(),
        result_total: None,
        is_handed_back: false,
        model: None,
        effort: None,
        branch: None,
        parent: None,
    }
}

fn from_call(id: &str, kind: TaskKind, call: &CallSeen) -> Task {
    Task {
        title: title_from(&call.input),
        detail: string_field(&call.input, "subagent_type"),
        command: if call.tool == "Bash" {
            string_field(&call.input, "command")
        } else {
            String::new()
        },
        is_background: kind != TaskKind::Agent
            || call.input.get("run_in_background") == Some(&Value::Bool(true)),
        ..new_task(id, kind, Some(call.started_at))
    }
}

fn settle(task: &mut Task, state: TaskState, now: Timestamp) {
    task.state = state;
    task.ended_at = task.ended_at.or(Some(now));
}

fn state_of_status(status: &str) -> TaskState {
    match status {
        "failed" => TaskState::Failed,
        "killed" | "stopped" => TaskState::Stopped,
        _ => TaskState::Done,
    }
}

fn kind_of_type(kind: &str) -> TaskKind {
    match kind {
        "subagent" => TaskKind::Agent,
        "shell" => TaskKind::Shell,
        "monitor" => TaskKind::Monitor,
        "workflow" => TaskKind::Workflow,
        _ => TaskKind::Other,
    }
}

/// How a background task's end reads in the conversation; none for one still running and for a
/// call the turn waited for.
pub(crate) fn result_of(task: &Task) -> Option<(TaskEnd, String)> {
    if !task.is_background {
        return None;
    }
    let state = match task.state {
        TaskState::Running => return None,
        TaskState::Done if task.is_end_untold => TaskEnd::Unknown,
        TaskState::Done => TaskEnd::Done,
        TaskState::Failed => TaskEnd::Failed,
        TaskState::Stopped => TaskEnd::Stopped,
    };
    Some((state, task.summary.clone()))
}
