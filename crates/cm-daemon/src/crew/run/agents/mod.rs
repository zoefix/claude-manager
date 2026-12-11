//! The subagents a task's program started (Claude Code's `Task` or `Agent` tool, Codex's own
//! helpers), for the task list: counts, and the newest ones. Programs' items say them by their
//! calls; an account's conversation says them in its task panel. They are the member's own
//! helpers: nobody sends them anything. The list lasts the task's runs and their retries, until
//! the task goes to another card or is handed over; a daemon that starts again starts it empty
//! (its runs' items are not read back), and an account's panel fills it in again with what its
//! conversation still holds.

mod feed;

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::chat::desktop::{DesktopTask, DesktopTaskKind, DesktopTaskState};
use cm_proto::{
    CrewAgent, CrewAgentState, CrewAgents, MAX_CREW_AGENT_ITEMS, MAX_CREW_AGENT_TITLE_CHARS,
    TeamJobItem,
};
use jiff::Timestamp;
use serde_json::Value;
use tokio::time::Instant;

/// The tools a subagent is started with (`features/crew/live/liveModel.ts`).
pub(in crate::crew) const SUBAGENT_TOOLS: [&str; 2] = ["Task", "Agent"];
/// Subagents kept of a task, the newest; the counts take in all of them.
const MAX_KEPT: usize = 200;
/// The shortest time between two updates of a task's subagents.
const TOLD_EVERY: Duration = Duration::from_millis(500);
/// Longest `now`, `kind` and `model`, in characters.
const MAX_NOW_CHARS: usize = 80;
/// Ids of subagents let go of that a later panel is not to bring back: the newest.
const MAX_GONE: usize = 1_000;

/// What a task's run started.
#[derive(Debug, Clone, Default)]
pub(in crate::crew) struct Agents {
    /// The card whose runs started them.
    member: Option<String>,
    /// Let go of to keep the list short; their counts are in `dropped_*`.
    gone: VecDeque<String>,
    /// Oldest first.
    kept: VecDeque<CrewAgent>,
    /// Ended ones that are no longer kept.
    dropped_done: u32,
    dropped_failed: u32,
    /// When the task list was last told, and whether an update waits for its turn.
    told_at: Option<Instant>,
    is_due: bool,
}

impl Agents {
    /// The list as the task shows it; `None` when the run started none.
    pub(in crate::crew) fn view(&self) -> Option<CrewAgents> {
        if self.kept.is_empty() && self.dropped_done == 0 && self.dropped_failed == 0 {
            return None;
        }
        let count = |state| {
            let kept = self
                .kept
                .iter()
                .filter(|agent| agent.state == state)
                .count();
            u32::try_from(kept).unwrap_or(u32::MAX)
        };
        // Every running one, then the newest ended ones; shown in the order they began.
        let newest_first = (0..self.kept.len()).rev();
        let is_running = |at: &usize| self.kept[*at].state == CrewAgentState::Running;
        let mut chosen: Vec<usize> = newest_first
            .clone()
            .filter(is_running)
            .take(MAX_CREW_AGENT_ITEMS)
            .collect();
        let room = MAX_CREW_AGENT_ITEMS - chosen.len();
        chosen.extend(newest_first.filter(|at| !is_running(at)).take(room));
        chosen.sort_unstable();
        Some(CrewAgents {
            running: count(CrewAgentState::Running),
            done: count(CrewAgentState::Done).saturating_add(self.dropped_done),
            failed: count(CrewAgentState::Failed).saturating_add(self.dropped_failed),
            items: chosen.into_iter().map(|at| self.kept[at].clone()).collect(),
        })
    }

    /// What a program's items say of its subagents; whether anything changed.
    pub(in crate::crew) fn heard(&mut self, items: &[TeamJobItem], at: Timestamp) -> bool {
        let mut is_changed = false;
        for item in items {
            is_changed |= self.heard_one(item, at);
        }
        is_changed
    }

    fn heard_one(&mut self, item: &TeamJobItem, at: Timestamp) -> bool {
        match item {
            TeamJobItem::Tool {
                id,
                name,
                input,
                parent: None,
            } if SUBAGENT_TOOLS.contains(&name.as_str()) && starts_one(input) => {
                if self.find(id).is_some() || self.gone.contains(id) {
                    return false;
                }
                self.add(started(id, input, at));
                true
            }
            TeamJobItem::Tool {
                name,
                input,
                parent: Some(parent),
                ..
            } => {
                if self.find(parent).is_none() {
                    // Its call came before what was heard: it shows by what it does.
                    self.add(started(parent, &Value::Null, at));
                }
                let Some(agent) = self.find(parent) else {
                    return false;
                };
                agent.steps = agent.steps.saturating_add(1);
                if agent.state == CrewAgentState::Running {
                    agent.now = Some(step_title(name, input));
                }
                true
            }
            TeamJobItem::ToolResult { id, is_error, .. } => {
                let Some(agent) = self
                    .find(id)
                    .filter(|agent| agent.state == CrewAgentState::Running)
                else {
                    return false;
                };
                // A background one's call comes back once it is under way: it ends on its own,
                // or with its run.
                if agent.is_background && !*is_error {
                    return false;
                }
                agent.state = if *is_error {
                    CrewAgentState::Failed
                } else {
                    CrewAgentState::Done
                };
                agent.ended = Some(at);
                agent.now = None;
                true
            }
            _ => false,
        }
    }

    /// An account's conversation said its task panel: its subagents as they stand now, which
    /// join what is known of the task's.
    pub(in crate::crew) fn said(&mut self, tasks: Vec<CrewAgent>) -> bool {
        let mut is_changed = false;
        for agent in tasks {
            if self.gone.contains(&agent.id) {
                continue;
            }
            match self.find(&agent.id) {
                Some(known) if *known == agent => {}
                Some(known) => {
                    *known = agent;
                    is_changed = true;
                }
                None => {
                    self.add(agent);
                    is_changed = true;
                }
            }
        }
        is_changed
    }

    /// A run of the card starts: another card's starts the list anew.
    pub(in crate::crew) fn run_of(&mut self, member: Option<&str>) -> bool {
        if self.member.as_deref() == member {
            return false;
        }
        let had = self.view().is_some();
        self.anew();
        self.member = member.map(str::to_owned);
        had
    }

    /// The task starts over with another member.
    pub(in crate::crew) fn anew(&mut self) {
        let (told_at, is_due) = (self.told_at, self.is_due);
        *self = Self {
            told_at,
            is_due,
            ..Self::default()
        };
    }

    /// The run ended: what still runs of it was stopped with it.
    pub(in crate::crew) fn ended(&mut self, at: Timestamp) -> bool {
        let mut is_changed = false;
        for agent in self
            .kept
            .iter_mut()
            .filter(|agent| agent.state == CrewAgentState::Running)
        {
            agent.state = CrewAgentState::Failed;
            agent.ended = Some(at);
            agent.now = None;
            is_changed = true;
        }
        is_changed
    }

    fn find(&mut self, id: &str) -> Option<&mut CrewAgent> {
        self.kept.iter_mut().find(|agent| agent.id == id)
    }

    fn add(&mut self, agent: CrewAgent) {
        self.kept.push_back(agent);
        while self.kept.len() > MAX_KEPT {
            let Some(at) = self
                .kept
                .iter()
                .position(|agent| agent.state != CrewAgentState::Running)
            else {
                break;
            };
            if let Some(gone) = self.kept.remove(at) {
                match gone.state {
                    CrewAgentState::Done => self.dropped_done += 1,
                    _ => self.dropped_failed += 1,
                }
                self.gone.push_back(gone.id);
                if self.gone.len() > MAX_GONE {
                    self.gone.pop_front();
                }
            }
        }
    }

    /// Whether an update was due: it is told now.
    fn take_due(&mut self, now: Instant) -> bool {
        let was_due = std::mem::take(&mut self.is_due);
        if was_due {
            self.told_at = Some(now);
        }
        was_due
    }

    /// Whether the task list may be told now; else an update is due later, once.
    fn may_tell(&mut self, now: Instant) -> Result<(), Option<Duration>> {
        let wait = self
            .told_at
            .map_or(Duration::ZERO, |at| TOLD_EVERY.saturating_sub(now - at));
        if wait.is_zero() {
            self.told_at = Some(now);
            self.is_due = false;
            return Ok(());
        }
        if self.is_due {
            return Err(None);
        }
        self.is_due = true;
        Err(Some(wait))
    }
}

/// Whether a subagent tool's call starts one: Codex's helpers are also sent work, waited for
/// and closed by calls of their own (`engine/codex/items.rs` keeps which in `tool`).
fn starts_one(input: &Value) -> bool {
    input
        .get("tool")
        .and_then(Value::as_str)
        .is_none_or(|tool| matches!(tool, "spawnAgent" | "spawn_agent"))
}

/// A subagent its call just started.
fn started(id: &str, input: &Value, at: Timestamp) -> CrewAgent {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let kind = text("subagent_type").map(|kind| short(kind, MAX_NOW_CHARS));
    let title = text("description").or(kind.as_deref()).unwrap_or("Agent");
    CrewAgent {
        id: id.to_owned(),
        title: short(title, MAX_CREW_AGENT_TITLE_CHARS),
        model: text("model").map(|model| short(model, MAX_NOW_CHARS)),
        kind,
        state: CrewAgentState::Running,
        started: at,
        ended: None,
        steps: 0,
        now: None,
        is_background: input
            .get("run_in_background")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

/// A step as one line says it: the tool, and what it acts on.
fn step_title(name: &str, input: &Value) -> String {
    let target = [
        "file_path",
        "path",
        "pattern",
        "command",
        "url",
        "query",
        "description",
    ]
    .iter()
    .find_map(|key| input.get(*key).and_then(Value::as_str))
    .map(|target| {
        let target = target.trim();
        // A path says its file.
        target
            .rsplit('/')
            .next()
            .filter(|_| !target.contains(' '))
            .unwrap_or(target)
    });
    let said = match target {
        Some(target) if !target.is_empty() => format!("{name} {target}"),
        _ => name.to_owned(),
    };
    short(&said, MAX_NOW_CHARS)
}

/// On one line, at most `max` characters.
fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = line.chars().take(max).collect();
    if cut.len() < line.len() {
        cut.pop();
        cut.push('…');
    }
    cut
}

/// An account's task panel's subagents, as the task list shows them; its other tasks
/// (background commands, monitors) are not the member's helpers.
pub(in crate::crew) fn of_panel(tasks: &[DesktopTask]) -> Vec<CrewAgent> {
    tasks
        .iter()
        .filter(|task| task.kind == DesktopTaskKind::Agent)
        .map(|task| CrewAgent {
            id: task.id.clone(),
            title: short(
                if task.title.trim().is_empty() {
                    "Agent"
                } else {
                    &task.title
                },
                MAX_CREW_AGENT_TITLE_CHARS,
            ),
            kind: Some(short(&task.detail, MAX_NOW_CHARS)).filter(|detail| !detail.is_empty()),
            model: task
                .model
                .as_deref()
                .map(|model| short(model, MAX_NOW_CHARS)),
            state: match task.state {
                DesktopTaskState::Running => CrewAgentState::Running,
                DesktopTaskState::Done => CrewAgentState::Done,
                _ => CrewAgentState::Failed,
            },
            started: task.started_at.unwrap_or(Timestamp::UNIX_EPOCH),
            ended: task.ended_at,
            steps: task.step_count,
            now: (task.state == DesktopTaskState::Running)
                .then(|| task.steps.last())
                .flatten()
                .map(|step| step_title(&step.tool, step.input.as_ref().unwrap_or(&Value::Null))),
            is_background: task.is_background,
        })
        .collect()
}

#[cfg(test)]
mod tests;
