//! What a conversation's subagents did, as the desktop's panel shows tasks. Each is an official
//! thread of its own, which the item that started it names. What is heard of one while it runs,
//! what the server has of it after a new connection and what an old page needs of one long over
//! all come in here, so that they show alike.

mod begun;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use cm_chat_proto::desktop::DesktopTask;
use cm_chat_proto::limits::cut_bytes;
use cm_chat_proto::{ItemBody, Timestamp, ToolState, TurnEndReason};
use serde_json::Value;

use super::ending::reason_of;
use super::rows::{Place, Row, rows_of};
use super::wire::{list, millis, seconds, text};
use crate::conversation::tasks::{Tasks, desktop_tasks};
use crate::conversation::{Step, Task, TaskState};

pub(crate) use begun::{Of, thread_in};

/// Subagents kept in mind that started in a turn long over.
const KEPT_BEGUN: usize = 200;
/// What is kept of what one says while it says it: the panel shows less.
const MAX_SAID_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default)]
pub(crate) struct Subagents {
    tasks: Tasks,
    /// Those nobody heard run here, by their threads: each is a task once it does.
    begun: BTreeMap<String, Task>,
    /// What each said last in the turn it runs, by their threads.
    said: BTreeMap<String, Said>,
}

#[derive(Debug, Clone, Default)]
struct Said {
    item: String,
    words: String,
}

impl Subagents {
    /// An item that may start a subagent, as it is heard: at its beginning, and once it is over.
    /// Whether that is news.
    pub(crate) fn starts(&mut self, of: Of<'_>, item: &Value) -> bool {
        let Some(mut task) = begun::by(of, item) else {
            return false;
        };
        if let Some(thread) = task.cli_id.clone() {
            self.begun.remove(&thread);
            if let Some(heard) = self.tasks.remove(&begun::unheard_id(&thread)) {
                task = begun::joined(task, heard);
            } else if self.is_known(&thread) {
                return false;
            }
        }
        match self.tasks.find_mut(|known| known.id == task.id) {
            // Only its end says which thread it is, or that there is none.
            Some(known) if known.cli_id.is_none() => {
                let started_at = known.started_at.or(task.started_at);
                *known = Task { started_at, ..task };
            }
            Some(_) => return false,
            None => self.tasks.add(task),
        }
        self.tasks.is_changed = true;
        true
    }

    /// The same, read from the history: whether it still runs is yet to be told, unless it was
    /// heard to run already.
    pub(crate) fn started_before(&mut self, of: Of<'_>, item: &Value) -> bool {
        let Some(task) = begun::by(of, item) else {
            return false;
        };
        let Some(thread) = task.cli_id.clone() else {
            return false;
        };
        if let Some(heard) = self.tasks.remove(&begun::unheard_id(&thread)) {
            self.tasks.add(begun::joined(task, heard));
            return true;
        }
        if self.is_known(&thread) {
            return false;
        }
        if self.begun.len() >= KEPT_BEGUN && !self.begun.contains_key(&thread) {
            self.begun.pop_first();
        }
        self.begun.insert(thread, task);
        false
    }

    /// What `parent` was about to start as its turn ended never came to be.
    pub(crate) fn unstarted_are_over(&mut self, parent: Option<&str>, now: Timestamp) {
        let is_left = |task: &Task| {
            task.cli_id.is_none()
                && task.state == TaskState::Running
                && task.parent.as_deref() == parent
        };
        while let Some(task) = self.tasks.find_mut(is_left) {
            task.state = TaskState::Stopped;
            task.ended_at = Some(now);
        }
    }

    /// A turn of `thread`, which goes by `name`, runs.
    pub(crate) fn runs(&mut self, thread: &str, name: &str, now: Timestamp) {
        self.said.remove(thread);
        if !self.is_known(thread) {
            let begun = self.begun.remove(thread);
            self.tasks
                .add(begun.unwrap_or_else(|| begun::unheard(thread, name, now)));
        }
        if let Some(task) = self.task_mut(thread) {
            task.state = TaskState::Running;
            task.ended_at = None;
            task.summary.clear();
        }
        self.tasks.is_changed = true;
    }

    /// An item of `thread` as it stands: a call is one of its steps, and what it says may be its
    /// last word. Whether its task shows something new.
    pub(crate) fn does(
        &mut self,
        thread: &str,
        (turn, is_over): (&str, bool),
        item: &Value,
        now: Timestamp,
    ) -> bool {
        if text(item, "type") == Some("agentMessage") {
            let words = text(item, "text").unwrap_or_default();
            let said = Said {
                item: text(item, "id").unwrap_or_default().to_owned(),
                words: cut_bytes(words, MAX_SAID_BYTES).to_owned(),
            };
            self.said.insert(thread.to_owned(), said);
            return false;
        }
        self.put_steps(thread, steps_of(item, turn, is_over, now))
    }

    /// The turn of `thread` ended before `item` did. `is_ended` says that it is ended with it,
    /// and `left` how one stands that can be nothing else.
    pub(crate) fn leaves(
        &mut self,
        thread: &str,
        turn: &str,
        item: &Value,
        (is_ended, left): (bool, ToolState),
        now: Timestamp,
    ) {
        let steps = steps_of(item, turn, true, now).into_iter().map(|step| {
            let state = match step.state {
                _ if is_ended => ToolState::Stopped,
                ToolState::Running => left,
                _ => return step,
            };
            let output = step.output.clone();
            step.ended((state, &output), now)
        });
        self.put_steps(thread, steps.collect());
    }

    /// `item/agentMessage/delta`: of one that is interrupted there is nothing else.
    pub(crate) fn says(&mut self, thread: &str, item: &str, piece: &str) {
        let said = self.said.entry(thread.to_owned()).or_default();
        if said.item != item {
            item.clone_into(&mut said.item);
            said.words.clear();
        }
        let room = MAX_SAID_BYTES.saturating_sub(said.words.len());
        said.words.push_str(cut_bytes(piece, room));
    }

    /// The turn of `thread` is over since `at`, as the server tells it.
    pub(crate) fn ends(&mut self, thread: &str, turn: &Value, at: Timestamp) {
        let said = self.said.remove(thread).unwrap_or_default();
        let last = list(turn, "items").iter().rev().find_map(words_of);
        let words = last.unwrap_or(&said.words);
        let Some(task) = self.task_mut(thread) else {
            return;
        };
        let reason = reason_of(turn);
        task.state = match reason {
            TurnEndReason::Stopped => TaskState::Stopped,
            TurnEndReason::Error => TaskState::Failed,
            TurnEndReason::Done | TurnEndReason::Unknown => TaskState::Done,
        };
        task.ended_at = Some(at).max(task.started_at);
        if !words.is_empty() {
            task.set_result(words);
        }
        let why = turn.get("error").and_then(|error| text(error, "message"));
        task.summary = why
            .filter(|_| reason == TurnEndReason::Error)
            .unwrap_or_default()
            .to_owned();
        self.tasks.is_changed = true;
    }

    /// A turn of `thread` as the history has it, one that runs among them.
    pub(crate) fn rereads(&mut self, thread: &str, turn: &Value, now: Timestamp) {
        let id = text(turn, "id").unwrap_or_default();
        let is_over = text(turn, "status") != Some("inProgress");
        for item in list(turn, "items") {
            self.does(thread, (id, is_over), item, now);
        }
    }

    /// The tasks, oldest first.
    pub(crate) fn tasks(&self) -> &[Task] {
        self.tasks.list()
    }

    pub(crate) fn is_known(&self, thread: &str) -> bool {
        self.tasks
            .find(|task| task.cli_id.as_deref() == Some(thread))
            .is_some()
    }

    /// The thread of the subagent that task `id` shows, while it runs.
    pub(crate) fn running(&self, id: &str) -> Option<&str> {
        let is_it = |task: &Task| task.id == id && task.state == TaskState::Running;
        self.tasks.find(is_it)?.cli_id.as_deref()
    }

    /// The conversation can no longer be followed.
    pub(crate) fn settle_all(&mut self, now: Timestamp) {
        self.said.clear();
        self.begun.clear();
        self.tasks.settle_all(now);
    }

    /// Keeps the tasks within their bound, once something changed since the last time.
    pub(crate) fn fit(&mut self) {
        self.tasks.fit();
    }

    /// What it takes in memory, about.
    pub(crate) fn bytes(&self) -> usize {
        let begun: usize = self.begun.values().map(Task::bytes).sum();
        let said = self.said.values();
        let said: usize = said.map(|said| said.item.len() + said.words.len()).sum();
        self.tasks.bytes() + begun + said
    }

    fn task_mut(&mut self, thread: &str) -> Option<&mut Task> {
        self.tasks
            .find_mut(|task| task.cli_id.as_deref() == Some(thread))
    }

    fn put_steps(&mut self, thread: &str, steps: Vec<Step>) -> bool {
        let Some(task) = self.task_mut(thread).filter(|_| !steps.is_empty()) else {
            return false;
        };
        for step in steps {
            task.put_step(step);
        }
        self.tasks.is_changed = true;
        true
    }
}

/// What the subagent did that `item` started, by `turns` of its thread, the oldest first; none
/// where the item started none.
pub(crate) fn read(of: Of<'_>, item: &Value, turns: &[Value]) -> Option<DesktopTask> {
    let thread = thread_in(item)?;
    let mut all = Subagents::default();
    if !all.starts(of, item) {
        return None;
    }
    // One whose thread the server has nothing of runs no more.
    let began = millis(item, "startedAtMs").unwrap_or(Timestamp::UNIX_EPOCH);
    all.ends(thread, &Value::Null, began);
    for turn in turns {
        let at = seconds(turn, "startedAt").unwrap_or(began);
        all.runs(thread, "", at);
        all.rereads(thread, turn, at);
        if text(turn, "status") != Some("inProgress") {
            all.ends(thread, turn, ended_at(turn).unwrap_or(at));
        }
    }
    desktop_tasks(all.tasks(), usize::MAX, &[]).pop()
}

/// When a turn of the history ended, as exactly as that tells: its own times are whole seconds.
pub(crate) fn ended_at(turn: &Value) -> Option<Timestamp> {
    let items = list(turn, "items").iter();
    let last = items.filter_map(|item| millis(item, "completedAtMs")).max();
    seconds(turn, "completedAt").max(last)
}

fn words_of(item: &Value) -> Option<&str> {
    let is_said = text(item, "type") == Some("agentMessage");
    text(item, "text").filter(|words| is_said && !words.is_empty())
}

/// The calls an item of a subagent's shows: several for a change to several files.
fn steps_of(item: &Value, turn: &str, is_over: bool, now: Timestamp) -> Vec<Step> {
    let place = Place {
        turn,
        is_opening: false,
        is_over,
        is_review: false,
    };
    let rows = rows_of(item, place).into_iter();
    rows.filter_map(|row| step_of(row, now)).collect()
}

fn step_of(row: Row, now: Timestamp) -> Option<Step> {
    let ItemBody::Tool(call) = row.body else {
        return None;
    };
    let input = call.input.unwrap_or_default();
    let mut step = Step::new(&row.id, &call.name, input, row.at.unwrap_or(now));
    if call.state != ToolState::Running {
        let output = call.output.as_deref().unwrap_or_default();
        step = step.ended((call.state, output), call.ended_at.unwrap_or(now));
    }
    step.is_refused = call.is_refused;
    Some(step)
}
