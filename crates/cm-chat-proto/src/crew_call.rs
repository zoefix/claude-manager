//! What a call of 駕駛員's `crew` tools came to (`docs/crew.md`〈駕駛員的工具〉), for a viewer that is
//! not given a call's input and output: read from both by the computer, field by field, and cut.
//! Whatever does not read as expected is left out. Titles, names and reasons are data.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::limits::{MAX_LINE_CHARS, cut_bytes};
use crate::tool::{ToolCall, ToolState};

#[path = "crew_call3.rs"]
mod third;

pub use third::{CrewCallDecided, CrewCallDecision};

/// Tasks of one call shown at most: as many as one `merge` takes.
const MAX_TASKS: usize = 50;
/// Files in conflict shown of one task.
const MAX_FILES: usize = 20;
const MAX_NAMES: usize = 20;
/// Longest reason, answer or refusal, in characters.
const MAX_TEXT_CHARS: usize = 400;

/// A call of one of 駕駛員's tools.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCall {
    #[serde(default)]
    pub tool: CrewTool,
    /// The tasks it is about: those `start` handed out, those `merge` took, the one another
    /// names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<CrewCallTask>,
    /// `move`: the member it goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// `answer` and `send`: what 駕駛員 said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// `update`: the tasks it waits for now, the capacities it takes, whether it goes first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_first: Option<bool>,
    /// `land`: whether it landed, into which branch, and the computer's word for what stood in
    /// the way (`ask_first`, `conflict`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_landed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// `propose_lineup` and `apply_lineup`: the lineup, and how many cards it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineup: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    /// Why the call was turned down, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// `crew3`, `answer` deciding several commands at once: what became of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<CrewCallDecision>,
    /// `crew3`, `answer`: the command goes to the person to decide, with 駕駛員's advice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_passed_on: bool,
    /// `crew3`, `answer`: approved, and the same command again for the rest of the task.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_always: bool,
    /// `crew3`, `move`: the goal the task goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCallTask {
    /// None while the call runs, or when the task was not made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// `merge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<CrewCallResult>,
    /// With `conflict`: the files, relative to the repository.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// With `refused`: why; with `merged` and `nothing`, what keeps its worktree where it is, or
    /// why the task goes on all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `start`: why this one was not started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrewTool {
    Members,
    Start,
    Tasks,
    Read,
    Send,
    Answer,
    Stop,
    Move,
    Merge,
    Close,
    Update,
    Land,
    ProposeLineup,
    ApplyLineup,
    Notes,
    /// `crew3`: the project's goals, read or opened.
    Goals,
    /// `crew3`: a condition or a timer to be woken by.
    Watch,
    /// `crew3`: a question for the person.
    AskUser,
    /// `crew3`: how the machines stand.
    Machines,
    /// One a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrewCallResult {
    Merged,
    /// It changed nothing: accepted.
    Nothing,
    Conflict,
    Refused,
    #[default]
    #[serde(other)]
    Unknown,
}

impl CrewTool {
    /// The crew tool a call names: added to Claude Code directly, or through Claude Desktop's
    /// plugin.
    fn of(name: &str) -> Option<Self> {
        let name = name
            .strip_prefix("mcp__crew__")
            .or_else(|| name.strip_prefix("mcp__plugin_cm-desktop_crew__"))?;
        Some(serde_json::from_value(Value::from(name)).unwrap_or_default())
    }
}

impl CrewCall {
    /// What `call` came to, unless it is not one of 駕駛員's tools.
    pub fn of(call: &ToolCall) -> Option<Self> {
        let tool = CrewTool::of(&call.name)?;
        let empty = Map::new();
        let input = call
            .input
            .as_ref()
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let output = call.output.as_deref().unwrap_or_default();
        let mut crew = Self {
            tool,
            ..Self::default()
        };
        if call.state == ToolState::Error {
            crew.refusal = refusal(output);
        }
        match tool {
            CrewTool::Start => crew.tasks = started(input, output),
            CrewTool::Merge => crew.tasks = merged(input, output),
            CrewTool::Land if call.state == ToolState::Done => crew.read_landing(output),
            CrewTool::ProposeLineup | CrewTool::ApplyLineup => {
                crew.lineup = lineup(input, output);
                crew.size = ["cards", "members"]
                    .iter()
                    .find_map(|name| input.get(*name)?.as_array())
                    .and_then(|cards| u32::try_from(cards.len()).ok());
            }
            CrewTool::Answer if input.contains_key("decisions") => {
                crew.decisions = third::decisions(input, output);
            }
            CrewTool::Read
            | CrewTool::Send
            | CrewTool::Answer
            | CrewTool::Stop
            | CrewTool::Move
            | CrewTool::Close
            | CrewTool::Update => crew.read_one(input, output),
            CrewTool::Members
            | CrewTool::Tasks
            | CrewTool::Land
            | CrewTool::Notes
            | CrewTool::Goals
            | CrewTool::Watch
            | CrewTool::AskUser
            | CrewTool::Machines
            | CrewTool::Unknown => {}
        }
        Some(crew)
    }

    /// A call about the one task its input names.
    fn read_one(&mut self, input: &Map<String, Value>, output: &str) {
        if let Some(id) = input.get("task").and_then(task_id) {
            let answer = answer_of(output);
            let title = answer
                .as_ref()
                .and_then(|answer| answer.get("task"))
                .filter(|task| task_id(task).as_deref() == Some(id.as_str()))
                .and_then(|task| line(task.get("title")))
                .unwrap_or_default();
            self.tasks.push(CrewCallTask {
                id: Some(id),
                title,
                ..CrewCallTask::default()
            });
        }
        match self.tool {
            CrewTool::Move => {
                self.member = line(input.get("member"));
                self.goal = third::goal_id(input.get("goal"));
            }
            CrewTool::Answer => {
                self.answer = text(input.get("answer"));
                self.is_passed_on = third::is_passed_on(input, output);
                self.is_always = third::is_always(input);
            }
            CrewTool::Send => self.answer = text(input.get("text")),
            CrewTool::Update => {
                self.depends_on = names(input.get("depends_on"));
                self.uses = names(input.get("uses"));
                self.is_first = input.get("first").and_then(Value::as_bool);
            }
            _ => {}
        }
    }

    fn read_landing(&mut self, output: &str) {
        let Some(answer) = answer_of(output) else {
            return;
        };
        let landing = answer
            .get("landing")
            .and_then(Value::as_object)
            .unwrap_or(&answer);
        let Some(state) = line(landing.get("state")) else {
            return;
        };
        self.is_landed = Some(state == "landed");
        self.into = line(landing.get("into"));
        self.problem = line(landing.get("problem"));
    }
}

/// The tasks `start` asked for, each with the one it became.
fn started(input: &Map<String, Value>, output: &str) -> Vec<CrewCallTask> {
    let answers = entries(output, "tasks");
    let asked = input.get("tasks").and_then(Value::as_array);
    let asked = asked.map(Vec::as_slice).unwrap_or_default();
    let count = asked.len().max(answers.len()).min(MAX_TASKS);
    (0..count)
        .filter_map(|at| {
            let (asked, answer) = (asked.get(at), answers.get(at));
            let said = |name: &str| {
                asked
                    .and_then(|asked| line(asked.get(name)))
                    .or_else(|| answer.and_then(|answer| line(answer.get(name))))
            };
            Some(CrewCallTask {
                id: answer.and_then(task_id),
                title: said("title")?,
                member: said("member"),
                problem: answer.and_then(|answer| text(answer.get("error"))),
                ..CrewCallTask::default()
            })
        })
        .collect()
}

/// What `merge` did, task by task; the tasks it named while it has not answered.
fn merged(input: &Map<String, Value>, output: &str) -> Vec<CrewCallTask> {
    let answers = entries(output, "results");
    if answers.is_empty() {
        let named = input.get("tasks").and_then(Value::as_array);
        return named
            .into_iter()
            .flatten()
            .filter_map(task_id)
            .take(MAX_TASKS)
            .map(|id| CrewCallTask {
                id: Some(id),
                ..CrewCallTask::default()
            })
            .collect();
    }
    answers
        .iter()
        .take(MAX_TASKS)
        .filter_map(|answer| {
            let result = answer
                .get("result")
                .cloned()
                .and_then(|result| serde_json::from_value::<CrewCallResult>(result).ok())
                .filter(|result| *result != CrewCallResult::Unknown)?;
            let files = answer.get("files").and_then(Value::as_array);
            Some(CrewCallTask {
                id: task_id(answer),
                title: answer
                    .get("task")
                    .and_then(|task| line(task.get("title")))
                    .unwrap_or_default(),
                result: Some(result),
                files: files
                    .into_iter()
                    .flatten()
                    .filter_map(|file| line(Some(file)))
                    .take(MAX_FILES)
                    .collect(),
                reason: text(answer.get("reason")),
                ..CrewCallTask::default()
            })
        })
        .collect()
}

fn lineup(input: &Map<String, Value>, output: &str) -> Option<String> {
    let answer = answer_of(output);
    let said = answer.as_ref().and_then(|answer| answer.get("lineup"));
    [
        said,
        said.and_then(|lineup| lineup.get("id")),
        input.get("lineup"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .find(|id| is_short(id, b'l', 6))
    .map(str::to_owned)
}

/// The first line of why a call was turned down.
fn refusal(output: &str) -> Option<String> {
    let said = answer_of(output).and_then(|answer| text(answer.get("error")));
    let said = said.unwrap_or_else(|| output.to_owned());
    said.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| cut(line, MAX_TEXT_CHARS))
}

fn is_short(id: &str, prefix: u8, len: usize) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == len
        && bytes.first() == Some(&prefix)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// A task's id where a call or an answer names one: itself, or in an object.
fn task_id(value: &Value) -> Option<String> {
    let id = match value {
        Value::String(id) => id.as_str(),
        Value::Object(fields) => {
            if let Some(task) = fields.get("task") {
                return task_id(task);
            }
            fields.get("id")?.as_str()?
        }
        _ => return None,
    };
    (is_short(id, b't', 6) || is_short(id, b't', 5)).then(|| id.to_owned())
}

fn names(value: Option<&Value>) -> Option<Vec<String>> {
    let list = value?.as_array()?;
    Some(
        list.iter()
            .filter_map(|name| line(Some(name)))
            .take(MAX_NAMES)
            .collect(),
    )
}

fn line(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let first = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(cut(first, MAX_LINE_CHARS))
}

fn text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| cut(text, MAX_TEXT_CHARS))
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// The object a tool answered with, alone or inside an MCP text block.
fn answer_of(output: &str) -> Option<Map<String, Value>> {
    let found = first_object(output)?;
    match found.get("text").and_then(Value::as_str) {
        Some(text) if !found.contains_key("id") && !found.contains_key("error") => {
            first_object(text).or(Some(found))
        }
        _ => Some(found),
    }
}

/// Braces tried as a start: an answer puts its object first.
const MAX_STARTS: usize = 16;

fn first_object(text: &str) -> Option<Map<String, Value>> {
    let text = cut_bytes(text, crate::limits::MAX_TOOL_OUTPUT_BYTES);
    text.match_indices('{')
        .take(MAX_STARTS)
        .find_map(|(start, _)| object_at(text, start).map(|(object, _)| object))
}

/// The whole object that starts at `start`, and where it ends.
fn object_at(text: &str, start: usize) -> Option<(Map<String, Value>, usize)> {
    let mut objects =
        serde_json::Deserializer::from_str(&text[start..]).into_iter::<Map<String, Value>>();
    let object = objects.next()?.ok()?;
    Some((object, start + objects.byte_offset()))
}

/// Every entry of the list `name` of the answer; of an answer that was cut short, those before
/// the cut.
fn entries(output: &str, name: &str) -> Vec<Value> {
    if let Some(answer) = answer_of(output)
        && let Some(list) = answer.get(name).and_then(Value::as_array)
    {
        return list.iter().take(MAX_TASKS).cloned().collect();
    }
    let Some(list) = output
        .split_once(&format!("\"{name}\""))
        .and_then(|(_, rest)| rest.trim_start().strip_prefix(':'))
        .and_then(|rest| rest.trim_start().strip_prefix('['))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut at = 0;
    while found.len() < MAX_TASKS {
        let rest = &list[at..];
        let skipped = rest.len() - rest.trim_start_matches([',', ' ', '\n', '\r', '\t']).len();
        match object_at(list, at + skipped) {
            Some((object, end)) => {
                found.push(Value::Object(object));
                at = end;
            }
            None => break,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tool::ToolCategory;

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

    fn done(name: &str, input: Value, output: &Value) -> CrewCall {
        CrewCall::of(&call(name, ToolState::Done, input, &output.to_string())).unwrap()
    }

    #[test]
    fn only_the_crews_tools_are_read_whichever_way_they_were_reached() {
        let mut other = call("start", ToolState::Done, json!({}), "");
        other.name = "Bash".to_owned();
        assert_eq!(CrewCall::of(&other), None);
        other.name = "mcp__team__start".to_owned();
        assert_eq!(CrewCall::of(&other), None);
        other.name = "mcp__plugin_cm-desktop_crew__merge".to_owned();
        assert_eq!(CrewCall::of(&other).unwrap().tool, CrewTool::Merge);
        other.name = "mcp__crew__brand_new".to_owned();
        assert_eq!(CrewCall::of(&other).unwrap().tool, CrewTool::Unknown);
    }

    #[test]
    fn a_start_names_each_task_and_what_it_became() {
        let input = json!({"tasks": [
            {"title": "登入頁", "member": "前端", "spec": "/Users/me/secret"},
            {"title": "權杖", "member": "後端", "spec": "long"},
        ]});
        let running = CrewCall::of(&call("start", ToolState::Running, input.clone(), "")).unwrap();
        assert_eq!(running.tasks.len(), 2);
        assert_eq!(running.tasks[0].id, None);
        let answered = done(
            "start",
            input,
            &json!({"tasks": [
                {"id": "t4k2az", "title": "登入頁", "state": "waiting"},
                {"error": "no such member", "title": "權杖"},
            ], "next": "wait"}),
        );
        assert_eq!(answered.tasks[0].id.as_deref(), Some("t4k2az"));
        assert_eq!(answered.tasks[1].problem.as_deref(), Some("no such member"));
        let written = serde_json::to_string(&answered).unwrap();
        assert!(!written.contains("secret") && !written.contains("next"));
    }

    #[test]
    fn an_answer_cut_short_still_names_the_tasks_before_the_cut() {
        let whole = json!({"tasks": [
            {"id": "t00001", "title": "a"}, {"id": "t00002", "title": "b"},
        ]})
        .to_string();
        let cut = &whole[..whole.len() - 12];
        let input = json!({"tasks": [{"title": "a"}, {"title": "b"}]});
        let read = CrewCall::of(&call("start", ToolState::Done, input, cut)).unwrap();
        assert_eq!(read.tasks[0].id.as_deref(), Some("t00001"));
        assert_eq!(read.tasks[1].id, None, "its entry was cut");
        assert_eq!(read.tasks[1].title, "b");
    }

    #[test]
    fn a_merge_says_what_became_of_each_task() {
        let input = json!({"tasks": ["t00001", "t00002", "../x"]});
        let running = CrewCall::of(&call("merge", ToolState::Running, input.clone(), "")).unwrap();
        assert_eq!(running.tasks.len(), 2);
        let merged = done(
            "merge",
            input,
            &json!({"results": [
                {"task": {"id": "t00001", "title": "登入頁"}, "result": "merged"},
                {"task": {"id": "t00002", "title": "b"}, "result": "conflict",
                    "files": ["src/a.rs", 7]},
                {"task": {"id": "t00003", "title": "c"}, "result": "made up"},
            ]}),
        );
        assert_eq!(merged.tasks.len(), 2);
        assert_eq!(merged.tasks[0].result, Some(CrewCallResult::Merged));
        assert_eq!(merged.tasks[1].files, ["src/a.rs"]);
    }

    #[test]
    fn landings_lineups_answers_and_refusals_are_read() {
        let landed = done(
            "land",
            json!({}),
            &json!({"landing": {"state": "blocked", "into": "main", "problem": "ask_first"}}),
        );
        assert_eq!(landed.is_landed, Some(false));
        assert_eq!(landed.into.as_deref(), Some("main"));
        assert_eq!(landed.problem.as_deref(), Some("ask_first"));
        let lineup = done(
            "propose_lineup",
            json!({"cards": [{}, {}]}),
            &json!({"lineup": "l4k2az"}),
        );
        assert_eq!(
            (lineup.lineup.as_deref(), lineup.size),
            (Some("l4k2az"), Some(2))
        );
        let odd = done("propose_lineup", json!({}), &json!({"lineup": "../x"}));
        assert_eq!(odd.lineup, None);
        let answer = done(
            "answer",
            json!({"task": "t00001", "answer": " 用 B "}),
            &json!({"task": {"id": "t00001", "title": "登入頁"}}),
        );
        assert_eq!(answer.answer.as_deref(), Some("用 B"));
        assert_eq!(answer.tasks[0].title, "登入頁");
        let refused = CrewCall::of(&call(
            "start",
            ToolState::Error,
            json!("no object"),
            "{\"error\":\"60 a minute\\nagain later\"}",
        ))
        .unwrap();
        assert_eq!(refused.refusal.as_deref(), Some("60 a minute"));
        let moved = done(
            "move",
            json!({"task": "t00001", "member": "後端"}),
            &json!({}),
        );
        assert_eq!(moved.member.as_deref(), Some("後端"));
    }

    #[test]
    fn long_words_are_cut() {
        let long = "x".repeat(100_000);
        let tasks: Vec<Value> = (0..200).map(|_| json!({"title": long})).collect();
        let read = done("start", json!({ "tasks": tasks }), &json!({}));
        assert_eq!(read.tasks.len(), MAX_TASKS);
        assert_eq!(read.tasks[0].title.chars().count(), MAX_LINE_CHARS);
        assert!(serde_json::to_vec(&read).unwrap().len() < 32 * 1024);
    }
}
