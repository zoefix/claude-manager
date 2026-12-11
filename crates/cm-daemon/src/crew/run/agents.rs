//! The subagents a task's program started (Claude Code's `Task` or `Agent` tool, Codex's own
//! helpers), for the task list: counts, and the newest ones. Programs' items say them by their
//! calls; an account's conversation says them in its task panel. They are the member's own
//! helpers: nobody sends them anything. The list lasts the task's runs, until it starts over
//! with another member or a conversation of its own anew; a daemon that starts again starts it
//! empty (its runs' items are not read back).

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::chat::desktop::{DesktopTask, DesktopTaskKind, DesktopTaskState};
use cm_proto::{
    CrewAgent, CrewAgentState, CrewAgents, MAX_CREW_AGENT_ITEMS, MAX_CREW_AGENT_TITLE_CHARS,
    TeamJobItem, TeamMemberRef,
};
use jiff::Timestamp;
use serde_json::Value;
use tokio::time::Instant;

use crate::crew::Crew;

/// The tools a subagent is started with (`features/crew/live/liveModel.ts`).
pub(in crate::crew) const SUBAGENT_TOOLS: [&str; 2] = ["Task", "Agent"];
/// Subagents kept of a task, the newest; the counts take in all of them.
const MAX_KEPT: usize = 200;
/// The shortest time between two updates of a task's subagents.
const TOLD_EVERY: Duration = Duration::from_millis(500);
/// Longest `now`, in characters.
const MAX_NOW_CHARS: usize = 80;

/// What a task's run started.
#[derive(Debug, Clone, Default)]
pub(in crate::crew) struct Agents {
    /// Whose runs started them.
    worker: Option<TeamMemberRef>,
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
        let mut chosen: Vec<&CrewAgent> = self
            .kept
            .iter()
            .rev()
            .filter(|agent| agent.state == CrewAgentState::Running)
            .take(MAX_CREW_AGENT_ITEMS)
            .collect();
        let room = MAX_CREW_AGENT_ITEMS - chosen.len();
        chosen.extend(
            self.kept
                .iter()
                .rev()
                .filter(|agent| agent.state != CrewAgentState::Running)
                .take(room),
        );
        chosen.sort_by_key(|agent| agent.started);
        Some(CrewAgents {
            running: count(CrewAgentState::Running),
            done: count(CrewAgentState::Done).saturating_add(self.dropped_done),
            failed: count(CrewAgentState::Failed).saturating_add(self.dropped_failed),
            items: chosen.into_iter().cloned().collect(),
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
            } if SUBAGENT_TOOLS.contains(&name.as_str()) => {
                if self.find(id).is_some() {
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

    /// A run of `worker` starts: another member's run starts the list anew.
    pub(in crate::crew) fn run_of(&mut self, worker: &TeamMemberRef) -> bool {
        if self.worker.as_ref() == Some(worker) {
            return false;
        }
        let had = self.view().is_some();
        self.anew();
        self.worker = Some(worker.clone());
        had
    }

    /// The task starts over in a conversation of its own anew.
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
            }
        }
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

/// A subagent its call just started.
fn started(id: &str, input: &Value, at: Timestamp) -> CrewAgent {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let kind = text("subagent_type").map(str::to_owned);
    let title = text("description").or(kind.as_deref()).unwrap_or("Agent");
    CrewAgent {
        id: id.to_owned(),
        title: short(title, MAX_CREW_AGENT_TITLE_CHARS),
        model: text("model").map(str::to_owned),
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
            kind: Some(task.detail.trim().to_owned()).filter(|detail| !detail.is_empty()),
            model: task.model.clone(),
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

impl Crew {
    /// A program's items: its subagents' calls and results.
    pub(super) fn heard_agents(&self, id: &str, items: &[TeamJobItem]) {
        let at = Timestamp::now();
        if self.edit(id, |task| task.live.agents.heard(items, at)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// An account's conversation's subagents, as its task panel has them now.
    pub(super) fn said_agents(&self, id: &str, agents: Vec<CrewAgent>) {
        if self.edit(id, |task| task.live.agents.said(agents)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// A run starts: one of another member's starts the list anew.
    pub(super) fn agents_of_run(&self, id: &str) {
        let had = self.edit(id, |task| {
            let worker = task.worker.clone();
            task.live.agents.run_of(&worker)
        });
        if had == Some(true) {
            self.tell_agents(id);
        }
    }

    /// The task starts over in a conversation of its own anew.
    pub(super) fn agents_anew(&self, id: &str) {
        let had = self.edit(id, |task| {
            let had = task.live.agents.view().is_some();
            task.live.agents.anew();
            had
        });
        if had == Some(true) {
            self.tell_agents(id);
        }
    }

    /// A run ended: what still ran of it stopped.
    pub(super) fn ended_agents(&self, id: &str) {
        let at = Timestamp::now();
        if self.edit(id, |task| task.live.agents.ended(at)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// Tells the task list, at most every [`TOLD_EVERY`]; what changed meanwhile goes with the
    /// next update, which is always made.
    fn tell_agents(&self, id: &str) {
        let Some(may) = self.edit(id, |task| task.live.agents.may_tell(Instant::now())) else {
            return;
        };
        match may {
            Ok(()) => self.publish_task(id),
            Err(None) => {}
            Err(Some(wait)) => {
                let (Some(crew), id) = (self.arc(), id.to_owned()) else {
                    return;
                };
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    if crew.edit(&id, |task| task.live.agents.may_tell(Instant::now()))
                        == Some(Ok(()))
                    {
                        crew.publish_task(&id);
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    fn call(id: &str, name: &str, input: Value, parent: Option<&str>) -> TeamJobItem {
        TeamJobItem::Tool {
            id: id.into(),
            name: name.into(),
            input,
            parent: parent.map(str::to_owned),
        }
    }

    fn result(id: &str, is_error: bool) -> TeamJobItem {
        TeamJobItem::ToolResult {
            id: id.into(),
            output: String::new(),
            is_error,
            images: 0,
        }
    }

    fn counts(agents: &Agents) -> (u32, u32, u32) {
        let view = agents.view().unwrap_or_default();
        (view.running, view.done, view.failed)
    }

    #[test]
    fn a_subagent_runs_with_its_steps_until_its_result() {
        let mut agents = Agents::default();
        assert!(agents.view().is_none());
        let input = json!({"description": "Find the login handlers", "subagent_type": "Explore",
            "model": "haiku"});
        assert!(agents.heard(&[call("a1", "Task", input, None)], at(0)));
        assert!(
            !agents.heard(&[call("b1", "Read", json!({}), None)], at(1)),
            "its own call"
        );
        agents.heard(
            &[
                call("s1", "Grep", json!({"pattern": "auth"}), Some("a1")),
                call(
                    "s2",
                    "Read",
                    json!({"file_path": "/w/src/login.rs"}),
                    Some("a1"),
                ),
                TeamJobItem::Text {
                    text: "hm".into(),
                    group: None,
                    parent: Some("a1".into()),
                },
                result("s2", false),
            ],
            at(2),
        );
        let view = agents.view().unwrap();
        assert_eq!((view.running, view.done, view.failed), (1, 0, 0));
        let agent = &view.items[0];
        assert_eq!(agent.title, "Find the login handlers");
        assert_eq!(agent.kind.as_deref(), Some("Explore"));
        assert_eq!(agent.model.as_deref(), Some("haiku"));
        assert_eq!(
            (agent.steps, agent.now.as_deref()),
            (2, Some("Read login.rs"))
        );
        agents.heard(&[result("a1", false)], at(3));
        let view = agents.view().unwrap();
        assert_eq!((view.running, view.done), (0, 1));
        assert_eq!(
            (view.items[0].ended, view.items[0].now.clone()),
            (Some(at(3)), None)
        );
    }

    #[test]
    fn errors_cancels_and_a_run_that_ends_fail_them() {
        let mut agents = Agents::default();
        agents.heard(
            &[
                call("a1", "Agent", json!({"description": "one"}), None),
                call(
                    "a2",
                    "Task",
                    json!({"description": "two", "run_in_background": true}),
                    None,
                ),
                call("a3", "Task", json!({}), None),
            ],
            at(0),
        );
        agents.heard(&[result("a1", true)], at(1));
        assert_eq!(counts(&agents), (2, 0, 1));
        assert!(agents.view().unwrap().items[1].is_background);
        assert_eq!(agents.view().unwrap().items[2].title, "Agent");
        assert!(agents.ended(at(2)));
        assert_eq!(counts(&agents), (0, 0, 3));
        assert!(!agents.ended(at(3)));
    }

    #[test]
    fn steps_of_a_call_not_heard_still_show_a_subagent() {
        let mut agents = Agents::default();
        agents.heard(
            &[call(
                "s1",
                "Bash",
                json!({"command": "cargo test"}),
                Some("a9"),
            )],
            at(0),
        );
        let view = agents.view().unwrap();
        assert_eq!((view.running, view.items[0].steps), (1, 1));
        assert_eq!(view.items[0].now.as_deref(), Some("Bash cargo test"));
        // Its nested calls are its steps, not subagents of their own.
        agents.heard(&[call("s2", "Task", json!({}), Some("a9"))], at(1));
        assert_eq!(counts(&agents), (1, 0, 0));
        assert_eq!(agents.view().unwrap().items[0].steps, 2);
    }

    #[test]
    fn the_list_holds_every_running_one_then_the_newest_ended_oldest_first() {
        let mut agents = Agents::default();
        for index in 0..20 {
            let id = format!("a{index:02}");
            agents.heard(&[call(&id, "Task", json!({}), None)], at(index));
            if index % 2 == 0 {
                agents.heard(&[result(&id, false)], at(index));
            }
        }
        let view = agents.view().unwrap();
        assert_eq!((view.running, view.done), (10, 10));
        assert_eq!(view.items.len(), MAX_CREW_AGENT_ITEMS);
        let ids: Vec<&str> = view.items.iter().map(|agent| agent.id.as_str()).collect();
        let running: Vec<&str> = ids
            .iter()
            .copied()
            .filter(|id| {
                view.items
                    .iter()
                    .any(|agent| agent.id == *id && agent.state == CrewAgentState::Running)
            })
            .collect();
        assert_eq!(running.len(), 10, "every running one");
        assert!(ids.contains(&"a18") && ids.contains(&"a16") && !ids.contains(&"a14"));
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}");
    }

    #[test]
    fn many_ended_ones_are_counted_after_they_are_let_go() {
        let mut agents = Agents::default();
        for index in 0..(MAX_KEPT as i64 + 50) {
            let id = format!("a{index:04}");
            agents.heard(
                &[
                    call(&id, "Task", json!({}), None),
                    result(&id, index % 5 == 0),
                ],
                at(index),
            );
        }
        let view = agents.view().unwrap();
        assert_eq!(view.done + view.failed, MAX_KEPT as u32 + 50);
        assert_eq!(view.failed, 50);
        assert!(agents.kept.len() <= MAX_KEPT);
    }

    #[test]
    fn an_account_panel_is_taken_as_it_stands() {
        let task = |id: &str, kind, state| DesktopTask {
            id: id.into(),
            kind,
            title: "Review the diff".into(),
            detail: "code-reviewer".into(),
            command: String::new(),
            state,
            is_background: false,
            started_at: Some(at(0)),
            ended_at: None,
            cli_id: None,
            steps: Vec::new(),
            step_count: 3,
            summary: String::new(),
            result: String::new(),
            result_total: None,
            is_handed_back: false,
            model: Some("opus".into()),
            effort: None,
            branch: None,
            parent: None,
            is_stopping: false,
        };
        let panel = [
            task("t1", DesktopTaskKind::Agent, DesktopTaskState::Running),
            task("t2", DesktopTaskKind::Shell, DesktopTaskState::Running),
            task("t3", DesktopTaskKind::Agent, DesktopTaskState::Stopped),
        ];
        let mut agents = Agents::default();
        assert!(agents.said(of_panel(&panel)));
        assert_eq!(counts(&agents), (1, 0, 1));
        let first = &agents.view().unwrap().items[0];
        assert_eq!(
            (first.kind.as_deref(), first.steps),
            (Some("code-reviewer"), 3)
        );
        assert!(!agents.said(of_panel(&panel)), "nothing new");
        // A later panel joins what is known: the one it no longer holds stays.
        let mut done = task("t1", DesktopTaskKind::Agent, DesktopTaskState::Done);
        done.ended_at = Some(at(5));
        assert!(agents.said(of_panel(&[done])));
        assert_eq!(counts(&agents), (0, 1, 1));
    }

    #[test]
    fn updates_come_at_most_twice_a_second_and_the_last_one_always() {
        let mut agents = Agents::default();
        let start = Instant::now();
        assert_eq!(agents.may_tell(start), Ok(()));
        let wait = agents.may_tell(start + Duration::from_millis(100));
        assert_eq!(wait, Err(Some(Duration::from_millis(400))));
        assert_eq!(
            agents.may_tell(start + Duration::from_millis(200)),
            Err(None),
            "one waits"
        );
        assert_eq!(agents.may_tell(start + Duration::from_millis(500)), Ok(()));
    }

    #[test]
    fn the_list_lasts_the_task_until_another_member_or_a_new_conversation() {
        let mut agents = Agents::default();
        let codex = TeamMemberRef::Agent("a0001".into());
        assert!(!agents.run_of(&codex), "nothing to start anew");
        agents.heard(
            &[call("a1", "Task", json!({}), None), result("a1", false)],
            at(0),
        );
        assert!(!agents.run_of(&codex), "its next run keeps them");
        assert_eq!(counts(&agents), (0, 1, 0));
        assert!(
            agents.run_of(&TeamMemberRef::Agent("a0002".into())),
            "another member"
        );
        assert!(agents.view().is_none());
        agents.heard(&[call("a2", "Task", json!({}), None)], at(1));
        agents.anew();
        assert!(agents.view().is_none(), "a conversation anew");
    }
}
