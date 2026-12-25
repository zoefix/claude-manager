//! The list of tasks, changed as their events come in: the functions of `taskModel.ts`.

use cm_chat_proto::Timestamp;
use cm_chat_proto::ToolState;
use serde_json::Value;

use super::moved::{Moved, completed, is_only_begun};
use super::{
    CallSeen, HANDBACK_TOOL, MAX_STEPS, MAX_TASKS, Step, Task, TaskKind, TaskState, first_line,
    from_call, kind_of_type, new_task, settle, state_of_status, task_kind_of,
};
use crate::wire::{InFlightTask, LaunchedTask};

#[derive(Debug, Clone, Default)]
pub(crate) struct Tasks {
    pub(super) list: Vec<Task>,
    /// Commands on the computer that went on in the background, oldest first.
    pub(super) moved: Vec<Moved>,
    /// Something changed since memory was last kept within bounds ([`Tasks::fit`]).
    pub(crate) is_changed: bool,
}

impl Tasks {
    pub(crate) fn list(&self) -> &[Task] {
        &self.list
    }

    /// The oldest finished one makes way. One still running goes only when twice as many run,
    /// which no session has: the CLI still runs it, the panel no longer shows it.
    pub(crate) fn add(&mut self, task: Task) {
        self.list.push(task);
        if self.list.len() <= MAX_TASKS {
            return;
        }
        let finished = self
            .list
            .iter()
            .position(|task| task.state != TaskState::Running);
        match finished {
            Some(oldest) => {
                self.list.remove(oldest);
            }
            None if self.list.len() > 2 * MAX_TASKS => {
                self.list.remove(0);
            }
            None => {}
        }
    }

    pub(crate) fn find_mut(&mut self, matches: impl Fn(&Task) -> bool) -> Option<&mut Task> {
        self.list.iter_mut().find(|task| matches(task))
    }

    pub(crate) fn find(&self, matches: impl Fn(&Task) -> bool) -> Option<&Task> {
        self.list.iter().find(|task| matches(task))
    }

    pub(crate) fn remove(&mut self, id: &str) -> Option<Task> {
        let at = self.list.iter().position(|task| task.id == id)?;
        Some(self.list.remove(at))
    }

    /// `parent`: the subagent whose call it is.
    pub(crate) fn start_call(
        &mut self,
        id: &str,
        kind: TaskKind,
        call: &CallSeen,
        parent: Option<&str>,
    ) {
        if !self.list.iter().any(|task| task.id == id) {
            let mut task = from_call(id, kind, call);
            task.parent = parent.map(str::to_owned);
            self.add(task);
        }
    }

    /// A call came back. A launch only says the task is on its way; anything else is its end.
    pub(crate) fn end_call(
        &mut self,
        id: &str,
        call: Option<&CallSeen>,
        (is_error, text): (bool, &str),
        launched: Option<&LaunchedTask>,
        now: Timestamp,
    ) {
        if let Some(call) = call.filter(|_| !is_error) {
            self.note_moved(id, call, text);
        }
        if let Some(launched) = launched {
            let launch = |task: &mut Task| {
                task.cli_id = Some(launched.id.clone());
                task.is_background = true;
                if task.title.is_empty() {
                    task.title = launched.name.clone();
                }
            };
            if let Some(known) = self.find_mut(|task| task.id == id) {
                launch(known);
            } else if let Some(call) = call {
                // A command that went on too long, or that the person moved there.
                let kind = task_kind_of(
                    &call.tool,
                    &serde_json::json!({ "run_in_background": true }),
                )
                .unwrap_or(TaskKind::Other);
                let mut task = from_call(id, kind, call);
                launch(&mut task);
                self.add(task);
            }
            return;
        }
        let Some(known) = self.find_mut(|task| task.id == id) else {
            return;
        };
        let is_still_going = known.kind == TaskKind::Agent
            && known.is_background
            && known.cli_id.is_some()
            && !is_error;
        if known.state != TaskState::Running || is_still_going {
            return;
        }
        settle(
            known,
            if is_error {
                TaskState::Failed
            } else {
                TaskState::Done
            },
            now,
        );
        if known.result.is_empty() && !known.is_handed_back {
            known.set_result(text);
        }
    }

    /// A subagent started, under `parent` when another subagent started it. A workflow's
    /// agents all name the workflow's call: each gets a task.
    pub(crate) fn start_agent(
        &mut self,
        (tool, agent, parent): (Option<&str>, &str, Option<&str>),
        description: &str,
        agent_type: &str,
        is_background: bool,
        now: Timestamp,
    ) {
        let running = |task: &mut Task| {
            task.cli_id = Some(agent.to_owned());
            if let Some(parent) = parent.filter(|parent| *parent != agent) {
                task.parent = Some(parent.to_owned());
            }
            if !description.is_empty() {
                task.title = description.to_owned();
            }
            if !agent_type.is_empty() {
                task.detail = agent_type.to_owned();
            }
            task.is_background |= is_background;
            task.state = TaskState::Running;
            task.ended_at = None;
        };
        let owner = self.find_mut(|task| {
            task.cli_id.as_deref() == Some(agent)
                || (Some(task.id.as_str()) == tool
                    && task.kind == TaskKind::Agent
                    && task.cli_id.is_none())
        });
        match owner {
            Some(owner) => running(owner),
            None => {
                let mut task = new_task(&format!("agent-{agent}"), TaskKind::Agent, Some(now));
                running(&mut task);
                self.add(task);
            }
        }
    }

    pub(crate) fn end_agent(&mut self, agent: &str, reason: &str, answer: &str, now: Timestamp) {
        let state = match reason {
            "answer" => TaskState::Done,
            "aborted" => TaskState::Stopped,
            _ => TaskState::Failed,
        };
        for task in &mut self.list {
            if task.cli_id.as_deref() != Some(agent) {
                continue;
            }
            settle(task, state, now);
            let keeps_own = if task.is_handed_back {
                !task.result.is_empty()
            } else {
                answer.is_empty()
            };
            if !keeps_own {
                task.set_result(answer);
            }
        }
    }

    /// A subagent's request went out: the latest one says what it runs on.
    pub(crate) fn set_agent_run(&mut self, agent: &str, model: &str, effort: Option<&str>) {
        for task in &mut self.list {
            if task.cli_id.as_deref() == Some(agent) {
                task.model = Some(model.to_owned());
                task.effort = effort.map(str::to_owned);
            }
        }
    }

    /// The worktree a subagent works in, told by the agent's id or by the call that started it.
    pub(crate) fn set_branch(&mut self, agent: Option<&str>, call: Option<&str>, branch: &str) {
        for task in &mut self.list {
            let is_it = match (agent, call) {
                (Some(agent), _) => task.cli_id.as_deref() == Some(agent),
                (None, Some(call)) => task.id == call,
                (None, None) => false,
            };
            if task.kind == TaskKind::Agent && is_it {
                task.branch = Some(branch.to_owned());
            }
        }
    }

    pub(crate) fn add_step(&mut self, agent: &str, step: Step) {
        for task in &mut self.list {
            if task.cli_id.as_deref() != Some(agent) {
                continue;
            }
            if step.tool == HANDBACK_TOOL {
                task.is_handed_back = true;
                let report = step.input.get("message").and_then(Value::as_str);
                if let Some(report) = report.filter(|report| !report.is_empty()) {
                    task.set_result(report);
                }
            }
            task.steps.push(step.clone());
            task.step_count = task.step_count.saturating_add(1);
            if task.steps.len() > MAX_STEPS {
                task.steps.remove(0);
            }
        }
    }

    pub(crate) fn end_step(
        &mut self,
        agent: &str,
        id: &str,
        ending: (ToolState, &str, bool),
        now: Timestamp,
    ) {
        for task in &mut self.list {
            if task.cli_id.as_deref() != Some(agent) {
                continue;
            }
            for step in task.steps.iter_mut().filter(|step| step.id == id) {
                step.end(ending, now);
            }
        }
    }

    /// The CLI's word that a task ended, which has the last say. The task it named, if any, that
    /// has an end to tell of.
    pub(crate) fn end_task(
        &mut self,
        (task_id, tool): (Option<&str>, Option<&str>),
        status: &str,
        summary: &str,
        result: &str,
        now: Timestamp,
    ) -> Option<String> {
        let moved = self.moved_as(task_id).cloned();
        let (state, is_end_untold) = match state_of_status(status) {
            TaskState::Done => completed(summary, result, moved.as_ref()),
            state => (state, false),
        };
        if is_only_begun(state, summary) {
            self.list
                .retain(|task| task_id.is_none() || task.cli_id.as_deref() != task_id);
            return None;
        }
        let end = |task: &mut Task| {
            if let Some(moved) = &moved {
                moved.name_ended(task);
            }
            task.state = state;
            task.is_end_untold = is_end_untold;
            task.ended_at = task.ended_at.or(Some(now));
            task.summary = summary.to_owned();
            let keeps_own =
                task.kind == TaskKind::Agent && (task.is_handed_back || !task.result.is_empty());
            if !keeps_own && !result.is_empty() {
                task.set_result(result);
            }
        };
        let known = self.find_mut(|task| {
            (task_id.is_some() && task.cli_id.as_deref() == task_id)
                || (tool.is_some() && Some(task.id.as_str()) == tool)
        });
        if let Some(known) = known {
            end(known);
            return Some(known.id.clone());
        }
        let id = task_id.or(tool)?;
        let mut task = new_task(id, TaskKind::Other, None);
        // Started before this conversation was listening: how it ended is all there is.
        task.title = summary.to_owned();
        end(&mut task);
        self.add(task);
        Some(id.to_owned())
    }

    /// The CLI's list of what is in flight as a turn ends: it brings in what no call announced,
    /// and a background task missing from it is over.
    pub(crate) fn match_in_flight(&mut self, list: &[InFlightTask], now: Timestamp) {
        let known: Vec<String> = self
            .list
            .iter()
            .filter_map(|task| task.cli_id.clone())
            .collect();
        for task in &mut self.list {
            let is_listed = task
                .cli_id
                .as_ref()
                .is_some_and(|cli| list.iter().any(|item| &item.id == cli));
            if task.state == TaskState::Running
                && task.is_background
                && task.cli_id.is_some()
                && !is_listed
            {
                settle(task, TaskState::Done, now);
            }
        }
        for item in list.iter().filter(|item| !known.contains(&item.id)) {
            let kind = kind_of_type(&item.task_type);
            let mut task = new_task(&item.id, kind, Some(now));
            task.cli_id = Some(item.id.clone());
            task.title = if item.description.is_empty() {
                first_line(&item.command).to_owned()
            } else {
                item.description.clone()
            };
            task.detail = if item.detail.is_empty() && kind == TaskKind::Other {
                item.task_type.clone()
            } else {
                item.detail.clone()
            };
            task.command = item.command.clone();
            task.is_background = true;
            if let Some(moved) = self.moved_as(Some(&item.id)) {
                moved.name(&mut task);
            }
            self.add(task);
        }
    }

    /// A turn ended: nothing it waited for can go on. Background tasks are not waited for.
    pub(crate) fn settle_foreground(&mut self, state: TaskState, now: Timestamp) {
        for task in &mut self.list {
            if task.state == TaskState::Running && !task.is_background {
                settle(task, state, now);
            }
        }
    }

    pub(crate) fn running_count(&self) -> usize {
        let running = |task: &&Task| task.state == TaskState::Running;
        self.list.iter().filter(running).count()
    }

    /// The CLI stopped the task it knows as `cli_id`: it is stopped now.
    pub(crate) fn mark_stopped(&mut self, cli_id: &str, now: Timestamp) {
        for task in &mut self.list {
            if task.cli_id.as_deref() == Some(cli_id) && task.state == TaskState::Running {
                settle(task, TaskState::Stopped, now);
            }
        }
    }

    /// The session is gone, and all it ran with it.
    pub(crate) fn settle_all(&mut self, now: Timestamp) {
        for task in &mut self.list {
            if task.state == TaskState::Running {
                settle(task, TaskState::Stopped, now);
            }
        }
    }

    /// The conversation starts over: what still runs goes on.
    pub(crate) fn keep_running(&mut self) {
        self.list.retain(|task| task.state == TaskState::Running);
    }

    /// Replaces what a running command has written so far; an ended one keeps what its end said.
    pub(crate) fn set_output(&mut self, cli_id: &str, output: &str) {
        for task in &mut self.list {
            if task.cli_id.as_deref() == Some(cli_id) && task.state == TaskState::Running {
                task.set_result(output);
            }
        }
    }
}
