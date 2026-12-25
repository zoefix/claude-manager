//! The tasks as the desktop's panel gets them (`cm_chat_proto::desktop`): each one's texts cut to
//! the contract's bounds, and as many of them as fit in what is left of a `chat.desktop`, the
//! newest first, the details of those that do not fit whole given up before the tasks.

use cm_chat_proto::desktop::{DesktopTask, DesktopTaskKind, DesktopTaskState, DesktopTaskStep};
use cm_chat_proto::limits::{
    DESKTOP_STEP_OUTPUT_BYTES, DESKTOP_TASK_RESULT_BYTES, DESKTOP_TASK_STEPS, bound_tool_input,
    cut_bytes, encoded_len,
};

use super::{Step, Task, TaskKind, TaskState};

/// A task that does not fit whole keeps this much of its result and none of its calls.
const LEAN_RESULT_BYTES: usize = 4 * 1024;

pub(super) fn kind_of(kind: TaskKind) -> DesktopTaskKind {
    match kind {
        TaskKind::Agent => DesktopTaskKind::Agent,
        TaskKind::Shell => DesktopTaskKind::Shell,
        TaskKind::Monitor => DesktopTaskKind::Monitor,
        TaskKind::Workflow => DesktopTaskKind::Workflow,
        TaskKind::Other => DesktopTaskKind::Other,
    }
}

fn state_of(state: TaskState) -> DesktopTaskState {
    match state {
        TaskState::Running => DesktopTaskState::Running,
        TaskState::Done => DesktopTaskState::Done,
        TaskState::Failed => DesktopTaskState::Failed,
        TaskState::Stopped => DesktopTaskState::Stopped,
    }
}

fn step_of(step: &Step) -> DesktopTaskStep {
    DesktopTaskStep {
        id: step.id.clone(),
        tool: step.tool.clone(),
        input: (!step.input.is_null()).then(|| bound_tool_input(&step.input)),
        state: step.state,
        output: cut_bytes(&step.output, DESKTOP_STEP_OUTPUT_BYTES).to_owned(),
        started_at: step.started_at,
        is_blocked: step.is_blocked,
        is_refused: step.is_refused,
        ended_at: step.ended_at,
    }
}

fn task_of(task: &Task, is_lean: bool, is_stopping: bool) -> DesktopTask {
    let result_bytes = if is_lean {
        LEAN_RESULT_BYTES
    } else {
        DESKTOP_TASK_RESULT_BYTES
    };
    let result = cut_bytes(&task.result, result_bytes);
    let steps = if is_lean {
        Vec::new()
    } else {
        let from = task.steps.len().saturating_sub(DESKTOP_TASK_STEPS);
        task.steps[from..].iter().map(step_of).collect()
    };
    DesktopTask {
        id: task.id.clone(),
        kind: kind_of(task.kind),
        title: task.title.clone(),
        detail: task.detail.clone(),
        command: task.command.clone(),
        state: state_of(task.state),
        is_background: task.is_background,
        started_at: task.started_at,
        ended_at: task.ended_at,
        cli_id: task.cli_id.clone(),
        steps,
        step_count: task
            .step_count
            .max(u32::try_from(task.steps.len()).unwrap_or(u32::MAX)),
        summary: task.summary.clone(),
        result_total: match task.result_total {
            Some(total) => Some(total),
            None => (result.len() < task.result.len())
                .then(|| u32::try_from(task.result.len()).unwrap_or(u32::MAX)),
        },
        result: result.to_owned(),
        is_handed_back: task.is_handed_back,
        model: task.model.clone(),
        effort: task.effort.clone(),
        branch: task.branch.clone(),
        parent: task.parent.clone(),
        is_stopping,
    }
}

/// The tasks, oldest first, within `room` bytes of JSON; `stopping` names those a stop is on
/// its way for.
pub(crate) fn desktop_tasks<'a>(
    tasks: impl IntoIterator<Item = &'a Task, IntoIter: DoubleEndedIterator>,
    room: usize,
    stopping: &[&str],
) -> Vec<DesktopTask> {
    let mut left = room;
    let mut kept = Vec::new();
    for task in tasks.into_iter().rev() {
        let is_stopping = stopping.contains(&task.id.as_str());
        let whole = task_of(task, false, is_stopping);
        let size = encoded_len(&whole).unwrap_or(usize::MAX);
        if size < left {
            left -= size + 1;
            kept.push(whole);
            continue;
        }
        let lean = task_of(task, true, is_stopping);
        let size = encoded_len(&lean).unwrap_or(usize::MAX);
        if size < left {
            left -= size + 1;
            kept.push(lean);
        }
    }
    kept.reverse();
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::Timestamp;
    use serde_json::Value;

    fn task(id: &str, result: usize) -> Task {
        let mut task = super::super::new_task(id, TaskKind::Shell, Some(Timestamp::UNIX_EPOCH));
        task.result = "r".repeat(result);
        task.steps = (0..60)
            .map(|index| {
                let mut step = Step::new(
                    &format!("s{index}"),
                    "Bash",
                    Value::Null,
                    Timestamp::UNIX_EPOCH,
                );
                step.state = cm_chat_proto::ToolState::Done;
                step.output = "o".repeat(5000);
                step
            })
            .collect();
        task
    }

    #[test]
    fn cuts_each_task_to_the_contracts_bounds() {
        let tasks = desktop_tasks(&[task("a", 100_000)], usize::MAX, &[]);
        let shown = &tasks[0];
        assert_eq!(shown.steps.len(), DESKTOP_TASK_STEPS);
        assert_eq!(shown.step_count, 60);
        assert_eq!(shown.steps[0].id, "s10");
        assert!(
            shown
                .steps
                .iter()
                .all(|step| step.output.len() == DESKTOP_STEP_OUTPUT_BYTES)
        );
        assert_eq!(shown.result.len(), DESKTOP_TASK_RESULT_BYTES);
        assert_eq!(shown.result_total, Some(100_000));
    }

    #[test]
    fn gives_up_details_and_then_the_oldest_tasks_to_fit() {
        let tasks: Vec<Task> = (0..10)
            .map(|index| task(&index.to_string(), 100_000))
            .collect();
        let shown = desktop_tasks(&tasks, 400 * 1024, &["9"]);
        assert!(encoded_len(&shown).expect("encodes") <= 400 * 1024);
        assert_eq!(shown.last().map(|task| task.id.as_str()), Some("9"));
        assert!(shown.iter().any(|task| task.steps.is_empty()));
        assert!(desktop_tasks(&tasks, 10, &[]).is_empty());
        let stopping: Vec<_> = shown.iter().filter(|task| task.is_stopping).collect();
        assert_eq!(stopping.len(), 1);
        assert_eq!(stopping[0].id, "9");
    }
}
