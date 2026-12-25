//! The tasks still running, as the app's sidebar lists them beside the conversation
//! (`chat.tasks`): small, and the same whenever nothing it shows changed, so that a change is
//! told only when there is one.

use cm_chat_proto::desktop::{DesktopRunningTask, DesktopTaskStep};
use cm_chat_proto::limits::{
    RUNNING_DETAIL_CHARS, RUNNING_STEP_FIELDS, RUNNING_STEP_STRING_BYTES, RUNNING_TASKS,
    RUNNING_TITLE_CHARS, cut_bytes, cut_chars,
};
use serde_json::{Map, Value};

use super::view::kind_of;
use super::{Step, Task, TaskState};

/// The fields of a call's input a line about it can name: plain values only, strings cut.
fn input_digest(input: &Value) -> Option<Value> {
    let fields = input.as_object()?;
    let kept: Map<String, Value> = fields
        .iter()
        .filter_map(|(key, value)| {
            let plain = match value {
                Value::String(text) => {
                    Value::String(cut_bytes(text, RUNNING_STEP_STRING_BYTES).to_owned())
                }
                Value::Bool(_) | Value::Number(_) => value.clone(),
                _ => return None,
            };
            Some((key.clone(), plain))
        })
        .take(RUNNING_STEP_FIELDS)
        .collect();
    Some(Value::Object(kept))
}

fn latest_step(step: &Step) -> DesktopTaskStep {
    DesktopTaskStep {
        id: step.id.clone(),
        tool: step.tool.clone(),
        input: input_digest(&step.input),
        state: step.state,
        output: String::new(),
        started_at: step.started_at,
        is_blocked: step.is_blocked,
        is_refused: step.is_refused,
        ended_at: step.ended_at,
    }
}

fn running_task(task: &Task) -> DesktopRunningTask {
    DesktopRunningTask {
        id: task.id.clone(),
        kind: kind_of(task.kind),
        title: cut_chars(&task.title, RUNNING_TITLE_CHARS).to_owned(),
        detail: cut_chars(&task.detail, RUNNING_DETAIL_CHARS).to_owned(),
        is_background: task.is_background,
        started_at: task.started_at,
        cli_id: task.cli_id.clone(),
        parent: task.parent.clone(),
        model: task.model.clone(),
        effort: task.effort.clone(),
        latest_step: task.steps.last().map(latest_step),
    }
}

/// The running tasks, oldest first: the newest [`RUNNING_TASKS`] of them.
pub(crate) fn running_tasks<'a>(
    tasks: impl IntoIterator<Item = &'a Task>,
) -> Vec<DesktopRunningTask> {
    let running: Vec<&Task> = tasks
        .into_iter()
        .filter(|task| task.state == TaskState::Running)
        .collect();
    let from = running.len().saturating_sub(RUNNING_TASKS);
    running[from..]
        .iter()
        .map(|task| running_task(task))
        .collect()
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use cm_chat_proto::desktop::DesktopTaskKind;
    use serde_json::json;

    use super::super::{TaskKind, new_task};
    use super::*;

    fn agent(id: &str, state: TaskState) -> Task {
        let mut task = new_task(id, TaskKind::Agent, Some(Timestamp::UNIX_EPOCH));
        task.state = state;
        task.title = "t".repeat(500);
        task
    }

    #[test]
    fn lists_only_what_runs_and_cuts_its_words() {
        let mut child = agent("b", TaskState::Running);
        child.parent = Some("a1".into());
        child.model = Some("claude-opus-5-5".into());
        let tasks = [
            agent("a", TaskState::Done),
            child,
            agent("c", TaskState::Stopped),
        ];
        let running = running_tasks(&tasks);
        assert_eq!(running.len(), 1);
        let only = &running[0];
        assert_eq!(only.id, "b");
        assert_eq!(only.kind, DesktopTaskKind::Agent);
        assert_eq!(only.title.chars().count(), RUNNING_TITLE_CHARS);
        assert_eq!(only.parent.as_deref(), Some("a1"));
        assert_eq!(only.model.as_deref(), Some("claude-opus-5-5"));
        assert!(only.latest_step.is_none());
    }

    #[test]
    fn the_latest_step_keeps_a_few_plain_fields_and_no_output() {
        let mut task = agent("a", TaskState::Running);
        let input = json!({
            "file_path": "/src/main.rs",
            "content": "x".repeat(5000),
            "limit": 40,
            "edits": [{ "old": "a" }],
        });
        let mut step = Step::new("s1", "Read", input, Timestamp::UNIX_EPOCH);
        step.output = "lines".into();
        task.steps.push(step);
        let running = running_tasks(&[task]);
        let step = running[0].latest_step.as_ref().expect("a step");
        assert_eq!(step.tool, "Read");
        assert!(step.output.is_empty());
        let input = step.input.as_ref().expect("an input");
        assert_eq!(input["file_path"], "/src/main.rs");
        assert_eq!(input["limit"], 40);
        assert_eq!(
            input["content"].as_str().map(str::len),
            Some(RUNNING_STEP_STRING_BYTES)
        );
        assert!(input.get("edits").is_none());
    }

    #[test]
    fn keeps_the_newest_when_too_many_run() {
        let tasks: Vec<Task> = (0..RUNNING_TASKS + 5)
            .map(|index| agent(&index.to_string(), TaskState::Running))
            .collect();
        let running = running_tasks(&tasks);
        assert_eq!(running.len(), RUNNING_TASKS);
        assert_eq!(running[0].id, "5");
    }
}
