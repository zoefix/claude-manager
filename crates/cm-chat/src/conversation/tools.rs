//! Tool calls of the main loop as items, grouped when they come in a row; a subagent's calls go
//! to its task. Claude's own call to enter or leave a worktree ends as a quiet row instead.

use cm_chat_proto::limits::bound_tool_input;
use cm_chat_proto::{ItemBody, ToolState, WorktreeChange};
use serde_json::Value;

use super::items::Entry;
use super::tasks::{CallSeen, Step, task_kind_of};
use super::{Conversation, SessionWorktree, new_item};
use crate::translate::{ended_call, is_isolation_refusal, started_call};
use crate::wire::{BridgeEvent, WorktreeRef};

const MANAGED_FOLDER: &str = "/.claude/worktrees/";
const MAX_INPUT_NAME_CHARS: usize = 4096;

/// Calls that leave no row of their own: a run of calls goes on across them.
pub(crate) const QUIET_TOOLS: [&str; 12] = [
    "AskUserQuestion",
    "ExitPlanMode",
    "ToolSearch",
    "TodoWrite",
    "TaskCreate",
    "TaskUpdate",
    "TaskList",
    "TaskGet",
    "SubagentHandback",
    "StructuredOutput",
    "mcp__cm__update_plan",
    "mcp__cm-claude-gui__update_plan",
];

pub(super) fn is_in_worktree(path: &str, worktree: Option<&SessionWorktree>) -> bool {
    let Some(worktree) = worktree else {
        return false;
    };
    let folder = worktree.path.trim_end_matches('/');
    path == folder || path.starts_with(&format!("{folder}/"))
}

/// A worktree's name from its path: below the CLI's managed folder, else the last segment.
pub(super) fn worktree_name_of(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.find(MANAGED_FOLDER) {
        Some(at) if at + MANAGED_FOLDER.len() < trimmed.len() => {
            trimmed[at + MANAGED_FOLDER.len()..].to_owned()
        }
        _ => trimmed.rsplit('/').next().unwrap_or_default().to_owned(),
    }
}

fn input_text(input: Option<&Value>, key: &str) -> String {
    let text = input
        .and_then(|input| input.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    cm_chat_proto::limits::cut_chars(text, MAX_INPUT_NAME_CHARS).to_owned()
}

/// What Claude's own finished call to enter or leave a worktree did; none for any other tool.
fn worktree_move_of(
    tool: &str,
    input: Option<&Value>,
    reported: Option<&WorktreeRef>,
    current: Option<&SessionWorktree>,
) -> Option<(WorktreeChange, String, Option<String>)> {
    let change = match tool {
        "EnterWorktree" => WorktreeChange::Entered,
        "ExitWorktree" => WorktreeChange::Left,
        _ => return None,
    };
    let left = current.filter(|_| change == WorktreeChange::Left);
    let path = input_text(input, "path");
    let name = match reported {
        Some(reported) => worktree_name_of(&reported.path),
        None => [
            input_text(input, "name"),
            if path.is_empty() {
                String::new()
            } else {
                worktree_name_of(&path)
            },
            left.map(|worktree| worktree.name.clone())
                .unwrap_or_default(),
        ]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or_default(),
    };
    let branch = reported
        .and_then(|reported| reported.branch.clone())
        .or_else(|| left.and_then(|worktree| worktree.branch.clone()));
    Some((change, name, branch))
}

impl Conversation {
    /// The group a new call joins: that of the calls just before it, thinking between them.
    fn group_for(&self, call: &str) -> String {
        for entry in self.items.iter().rev() {
            match &entry.item.body {
                ItemBody::Thinking { .. } => continue,
                ItemBody::Tool(tool) if QUIET_TOOLS.contains(&tool.name.as_str()) => continue,
                ItemBody::Tool(tool) => return tool.group.clone(),
                _ => break,
            }
        }
        call.to_owned()
    }

    /// What a task needs of a call: the main loop's item, or a subagent's step.
    fn call_seen(&self, id: &str, agent: Option<&str>) -> Option<CallSeen> {
        match agent {
            None => {
                let entry = self.items.get(id)?;
                let ItemBody::Tool(call) = &entry.item.body else {
                    return None;
                };
                Some(CallSeen {
                    tool: call.name.clone(),
                    input: call.input.clone().unwrap_or(Value::Null),
                    started_at: entry.item.at,
                })
            }
            Some(agent) => {
                let task = self
                    .tasks
                    .find(|task| task.cli_id.as_deref() == Some(agent))?;
                let step = task.steps.iter().find(|step| step.id == id)?;
                Some(CallSeen {
                    tool: step.tool.clone(),
                    input: step.input.clone(),
                    started_at: step.started_at,
                })
            }
        }
    }

    pub(super) fn on_tool_start(&mut self, event: &BridgeEvent) {
        let BridgeEvent::ToolStart {
            id,
            tool,
            input,
            agent,
        } = event
        else {
            return;
        };
        let seen = CallSeen {
            tool: tool.clone(),
            input: input.as_ref().map_or(Value::Null, bound_tool_input),
            started_at: self.now,
        };
        if let Some(kind) = task_kind_of(tool, &seen.input) {
            self.tasks_mut()
                .start_call(id, kind, &seen, agent.as_deref());
        }
        if let Some(agent) = agent {
            let step = Step::new(id, tool, seen.input, self.now);
            self.tasks_mut().add_step(agent, step);
            return;
        }
        if self.items.contains(id) {
            return;
        }
        let Some(mut call) = started_call(event) else {
            return;
        };
        call.group = self.group_for(id);
        self.add_item(Entry::new(new_item(
            id.clone(),
            ItemBody::Tool(Box::new(call)),
        )));
    }

    pub(super) fn on_tool_end(&mut self, event: &BridgeEvent) {
        let BridgeEvent::ToolEnd {
            id,
            is_error,
            text,
            agent,
            task,
            worktree,
            ..
        } = event
        else {
            return;
        };
        let seen = self.call_seen(id, agent.as_deref());
        let now = self.now;
        self.tasks_mut()
            .end_call(id, seen.as_ref(), (*is_error, text), task.as_ref(), now);
        if let Some(worktree) = worktree
            && !is_in_worktree(&worktree.path, self.worktree.as_ref())
        {
            let branch = worktree
                .branch
                .clone()
                .unwrap_or_else(|| worktree_name_of(&worktree.path));
            self.tasks_mut().set_branch(None, Some(id), &branch);
        }
        if let Some(agent) = agent {
            let state = if *is_error {
                ToolState::Error
            } else {
                ToolState::Done
            };
            let is_blocked = *is_error && is_isolation_refusal(text);
            self.tasks_mut()
                .end_step(agent, id, (state, text, is_blocked), now);
            return;
        }
        let Some(outcome) = ended_call(event) else {
            return;
        };
        let Some(ItemBody::Tool(call)) = self.items.get(id).map(|entry| &entry.item.body) else {
            return;
        };
        let moved = if *is_error {
            None
        } else {
            worktree_move_of(
                &call.name,
                call.input.as_ref(),
                worktree.as_ref(),
                self.worktree.as_ref(),
            )
        };
        let has_detail = outcome.detail.is_some();
        let full = outcome.output_total.map(|_| text.clone());
        self.change_item(id, |entry| match moved {
            Some((change, name, branch)) => {
                entry.item.body = ItemBody::Worktree {
                    change,
                    name,
                    branch,
                    base: None,
                    default_branch: None,
                };
            }
            None => {
                if let ItemBody::Tool(call) = &mut entry.item.body {
                    outcome.apply_to(call);
                    call.ended_at = Some(now);
                    entry.full = full;
                }
            }
        });
        if has_detail {
            for item in self.items.trim_details() {
                self.emit(cm_chat_proto::ChatEventBody::ItemChanged { item });
            }
        }
    }
}
