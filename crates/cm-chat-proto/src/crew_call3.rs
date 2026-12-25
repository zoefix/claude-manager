//! What a call of 駕駛員's tools came to that the phone's third contract version reads
//! (`docs/daemon-chat/remote.md`, 第三期契約): several commands decided at once, a command passed on
//! to the person or approved for the rest of its task, the goal a task moves to, and the tools
//! added since. A viewer without [`Capability::Crew3`](crate::Capability::Crew3) is given each
//! call as before ([`CrewCall::for_older_viewer`]).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{CrewCall, CrewTool, MAX_TASKS, answer_of, entries, is_short, line, task_id, text};

/// One command of an `answer` that decided several.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCallDecision {
    pub task: String,
    /// The task's title, once the call answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// None while the call runs, or where its answer could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CrewCallDecided>,
    /// Approved, and the same command again for the rest of the task.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_always: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrewCallDecided {
    Approved,
    Denied,
    /// Left to the person, with 駕駛員's advice.
    PassedOn,
    /// It could not be decided: the question was answered meanwhile, say.
    Refused,
    #[default]
    #[serde(other)]
    Unknown,
}

impl CrewCall {
    /// The call as a viewer without `crew3` was given it before: none of what this module reads,
    /// and a tool added since is one it does not know.
    pub fn for_older_viewer(&mut self) {
        self.decisions.clear();
        self.is_passed_on = false;
        self.is_always = false;
        self.goal = None;
        if matches!(
            self.tool,
            CrewTool::Goals | CrewTool::Watch | CrewTool::AskUser | CrewTool::Machines
        ) {
            self.tool = CrewTool::Unknown;
        }
    }
}

/// A yes that stands: given with `approve`, never with `to_person`.
fn stands(fields: &Map<String, Value>) -> bool {
    fields.get("always") == Some(&Value::Bool(true))
        && fields.get("approve") == Some(&Value::Bool(true))
        && fields.get("to_person") != Some(&Value::Bool(true))
}

pub(super) fn is_always(input: &Map<String, Value>) -> bool {
    stands(input)
}

pub(super) fn is_passed_on(input: &Map<String, Value>, output: &str) -> bool {
    input.get("to_person") == Some(&Value::Bool(true))
        || answer_of(output)
            .is_some_and(|answer| answer.get("passed_on") == Some(&Value::Bool(true)))
}

/// A goal's id, as a goal's own id reads.
pub(super) fn goal_id(value: Option<&Value>) -> Option<String> {
    let id = value?.as_str()?;
    is_short(id, b'o', 6).then(|| id.to_owned())
}

/// What an `answer` decided, command by command: as asked while it runs, then as it answered.
pub(super) fn decisions(input: &Map<String, Value>, output: &str) -> Vec<CrewCallDecision> {
    let asked: Vec<&Map<String, Value>> = input
        .get("decisions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .take(MAX_TASKS)
        .collect();
    let answers = entries(output, "results");
    if answers.is_empty() {
        return asked
            .iter()
            .filter_map(|fields| {
                Some(CrewCallDecision {
                    task: task_id(fields.get("task")?)?,
                    title: None,
                    result: None,
                    is_always: stands(fields),
                })
            })
            .collect();
    }
    answers
        .iter()
        .enumerate()
        .filter_map(|(at, answer)| {
            let task = task_id(answer)?;
            let question = text(answer.get("question"));
            let fields = asked
                .iter()
                .find(|fields| {
                    fields.get("task").and_then(task_id).as_deref() == Some(task.as_str())
                        && (question.is_none() || text(fields.get("question")) == question)
                })
                .or_else(|| asked.get(at));
            let result = answer
                .get("result")
                .cloned()
                .and_then(|result| serde_json::from_value::<CrewCallDecided>(result).ok())
                .filter(|result| *result != CrewCallDecided::Unknown);
            Some(CrewCallDecision {
                title: answer.get("task").and_then(|task| line(task.get("title"))),
                is_always: result == Some(CrewCallDecided::Approved)
                    && fields.is_some_and(|fields| stands(fields)),
                result,
                task,
            })
        })
        .take(MAX_TASKS)
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tool::{ToolCall, ToolCategory, ToolState};

    fn call(name: &str, state: ToolState, input: Value, output: &str) -> ToolCall {
        ToolCall {
            call: "toolu_1".to_owned(),
            name: format!("mcp__crew__{name}"),
            category: ToolCategory::Other,
            group: "g".to_owned(),
            target: None,
            state,
            is_blocked: false,
            is_refused: false,
            file_change: None,
            input: Some(input),
            output: (!output.is_empty()).then(|| output.to_owned()),
            output_total: None,
            detail: None,
            ended_at: None,
            crew: None,
        }
    }

    fn decide() -> Value {
        json!({"decisions": [
            {"task": "t00001", "question": "q1", "approve": true, "always": true},
            {"task": "t00002", "question": "q2", "approve": false, "to_person": true},
            {"task": "t00003", "question": "q3", "approve": false},
            {"task": "../x", "question": "q4", "approve": true},
        ]})
    }

    #[test]
    fn several_commands_decided_at_once_say_what_became_of_each() {
        let running = CrewCall::of(&call("answer", ToolState::Running, decide(), "")).unwrap();
        let tasks: Vec<_> = running
            .decisions
            .iter()
            .map(|one| one.task.as_str())
            .collect();
        assert_eq!(tasks, ["t00001", "t00002", "t00003"]);
        assert!(running.decisions[0].is_always && running.decisions[0].result.is_none());
        let output = json!({"results": [
            {"task": {"id": "t00001", "title": "登入頁"}, "question": "q1", "result": "approved"},
            {"task": {"id": "t00002", "title": "b"}, "question": "q2", "result": "passed_on"},
            {"task": {"id": "t00003"}, "question": "q3", "result": "refused", "reason": "gone"},
            {"task": {"id": "t00004"}, "result": "made up"},
        ]});
        let done = CrewCall::of(&call(
            "answer",
            ToolState::Done,
            decide(),
            &output.to_string(),
        ))
        .unwrap();
        let read: Vec<_> = done
            .decisions
            .iter()
            .map(|one| {
                (
                    one.task.as_str(),
                    one.title.as_deref(),
                    one.result,
                    one.is_always,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (
                    "t00001",
                    Some("登入頁"),
                    Some(CrewCallDecided::Approved),
                    true
                ),
                ("t00002", Some("b"), Some(CrewCallDecided::PassedOn), false),
                ("t00003", None, Some(CrewCallDecided::Refused), false),
                ("t00004", None, None, false),
            ]
        );
        assert_eq!(done.tasks, [], "no one task is the call's");
    }

    #[test]
    fn a_command_passed_on_or_approved_for_good_says_so() {
        let passed = CrewCall::of(&call(
            "answer",
            ToolState::Done,
            json!({"task": "t00001", "approve": true, "to_person": true, "always": true}),
            &json!({"passed_on": true, "task": {"id": "t00001"}}).to_string(),
        ))
        .unwrap();
        assert!(passed.is_passed_on && !passed.is_always);
        let always = CrewCall::of(&call(
            "answer",
            ToolState::Done,
            json!({"task": "t00001", "approve": true, "always": true}),
            "{}",
        ))
        .unwrap();
        assert!(always.is_always && !always.is_passed_on);
        let moved = CrewCall::of(&call(
            "move",
            ToolState::Done,
            json!({"task": "t00001", "goal": "o1a2b3"}),
            "{}",
        ))
        .unwrap();
        assert_eq!(moved.goal.as_deref(), Some("o1a2b3"));
        let odd = CrewCall::of(&call(
            "move",
            ToolState::Done,
            json!({"task": "t00001", "goal": "/Users/me"}),
            "{}",
        ))
        .unwrap();
        assert_eq!(odd.goal, None);
    }

    /// What a viewer without `crew3` is given is what it was given before, byte for byte.
    #[test]
    fn an_older_viewer_is_given_each_call_as_before() {
        let calls = [
            call("answer", ToolState::Done, decide(), "{\"results\": []}"),
            call(
                "answer",
                ToolState::Done,
                json!({"task": "t00001", "approve": true, "always": true, "answer": "好"}),
                "{}",
            ),
            call(
                "move",
                ToolState::Done,
                json!({"task": "t00001", "goal": "o1a2b3", "member": "後端"}),
                "{}",
            ),
            call(
                "ask_user",
                ToolState::Done,
                json!({"question": "Which?"}),
                "{}",
            ),
            call("goals", ToolState::Done, json!({}), "{}"),
            call("watch", ToolState::Running, json!({"files": ["a"]}), ""),
            call("machines", ToolState::Done, json!(null), "{}"),
        ];
        let before = [
            json!({"tool": "answer"}),
            json!({"tool": "answer", "tasks": [{"id": "t00001", "title": ""}], "answer": "好"}),
            json!({"tool": "move", "tasks": [{"id": "t00001", "title": ""}], "member": "後端"}),
            json!({"tool": "unknown"}),
            json!({"tool": "unknown"}),
            json!({"tool": "unknown"}),
            json!({"tool": "unknown"}),
        ];
        for (call, before) in calls.iter().zip(before) {
            let mut read = CrewCall::of(call).unwrap();
            assert_ne!(
                serde_json::to_value(&read).unwrap(),
                before,
                "{}",
                call.name
            );
            read.for_older_viewer();
            assert_eq!(
                serde_json::to_value(&read).unwrap(),
                before,
                "{}",
                call.name
            );
        }
    }
}
