//! The commands the conversation and its subagents run, and those that go on once their turn is
//! over: the desktop's background tasks.

mod command;
mod over;
mod tail;
mod tasks;
#[cfg(test)]
mod tests;

use cm_chat_proto::Timestamp;
use serde_json::Value;

use super::rows::row_id;
use super::shell::plain;
use super::wire::{millis, text};
use crate::conversation::Task;

use command::{Command, Told, name};
use over::{Gone, Over};
use tasks::Tasks;

pub(crate) use command::Place;

#[derive(Debug, Clone, Default)]
pub(crate) struct Running {
    /// Those that run, in the order they were heard of.
    commands: Vec<Command>,
    tasks: Tasks,
    over: Over,
}

impl Running {
    /// `item/started` of a `commandExecution`, or one found running when the conversation was
    /// taken up. One known already stays what it is.
    pub(crate) fn started(&mut self, thread: &str, turn: &str, item: &Value) {
        let has_ended = text(item, "status").is_some_and(|status| status != "inProgress");
        let Some(id) = name(item, "id").filter(|_| !has_ended) else {
            return;
        };
        let told = Told {
            thread: Some(thread),
            ..Told::by(item)
        };
        if let Some(known) = self.find(turn, id, &told) {
            known.place.learn(told.process);
            return;
        }
        if self.over.has_run(turn, id, told.started_at) {
            return;
        }
        let place = Place {
            thread: thread.to_owned(),
            turn: turn.to_owned(),
            item: id.to_owned(),
            process: told.process.map(str::to_owned),
        };
        let line = plain(text(item, "command").unwrap_or_default());
        let command = Command::new(place, row_id(id, turn), &line, told.started_at);
        self.begin(command, self.over.has_turn(turn));
    }

    /// One of the server's list of what runs in `thread` (`thread/backgroundTerminals/list`),
    /// which does not tell the turn. One nobody heard of goes on from a turn long over, and is a
    /// task from now on; whether it was such a one.
    pub(crate) fn found(&mut self, thread: &str, listed: &Value, now: Timestamp) -> bool {
        let Some(item) = name(listed, "itemId") else {
            return false;
        };
        let process = name(listed, "processId");
        let line = text(listed, "command").unwrap_or_default();
        let known = self
            .commands
            .iter_mut()
            .filter(|known| known.place.thread == thread && known.place.item == item)
            .filter(|known| !known.place.is_not(process))
            .max_by_key(|known| (known.place.process.is_some(), known.line == line));
        if let Some(known) = known {
            known.place.learn(process);
            return false;
        }
        if self.over.has_process(item, process) {
            // The list is from before its end.
            return false;
        }
        let mut id = row_id(item, "");
        if self.commands.iter().any(|known| known.id == id) {
            id = row_id(item, process.unwrap_or_default());
        }
        let place = Place {
            thread: thread.to_owned(),
            turn: String::new(),
            item: item.to_owned(),
            process: process.map(str::to_owned),
        };
        self.begin(Command::new(place, id, line, Some(now)), true);
        true
    }

    /// `item/commandExecution/outputDelta`; whether a task shows it.
    pub(crate) fn wrote(&mut self, turn: &str, item: &str, piece: &str) -> bool {
        let known = self.position(turn, item, &Told::default());
        let Some(command) = known.and_then(|at| self.commands.get_mut(at)) else {
            return false;
        };
        if command.is_task {
            self.tasks.wrote(&command.id, piece);
        } else {
            tail::append(&mut command.tail, piece);
        }
        command.is_task
    }

    /// `item/completed` of a `commandExecution`; whether it was one of the tasks.
    pub(crate) fn ended(&mut self, turn: &str, item: &Value, now: Timestamp) -> bool {
        let Some(id) = name(item, "id") else {
            return false;
        };
        let told = Told::by(item);
        // Otherwise it is only missing among those that run, and its end may yet be told.
        let is_told = millis(item, "completedAtMs").is_some();
        let known = self.position(turn, id, &told);
        if known.is_none() && !is_told {
            return false;
        }
        let command = known.map(|at| self.commands.remove(at));
        let known = command.as_ref();
        let before = self.over.note(Gone {
            turn: turn.to_owned(),
            item: id.to_owned(),
            process: told.process.map(str::to_owned),
            started_at: told.started_at.or(known.and_then(|known| known.started_at)),
            missed: known.filter(|_| !is_told).map(|known| known.id.clone()),
        });
        let task = match command {
            Some(command) => command.is_task.then_some(command.id),
            None => before.and_then(|before| before.missed),
        };
        task.is_some_and(|task| self.tasks.end(&task, item, now))
    }

    /// `turn` is over: what it still runs goes on without it and is a task from now on, but for
    /// `ending`, the items a stop is about to end. How many go on.
    pub(crate) fn turn_over(&mut self, turn: &str, ending: &[String]) -> usize {
        if turn.is_empty() {
            return 0;
        }
        self.over.note_turn(turn);
        let mut left = 0;
        for command in &mut self.commands {
            if command.place.turn != turn || ending.contains(&command.place.item) {
                continue;
            }
            left += 1;
            if !command.is_task {
                self.tasks.begin(command);
            }
        }
        left
    }

    /// The tasks, oldest first: those that run, and the newest of those that ended.
    pub(crate) fn tasks(&self) -> &[Task] {
        self.tasks.all()
    }

    /// Whether a command of any turn runs, a task or not.
    pub(crate) fn is_any_running(&self) -> bool {
        !self.commands.is_empty()
    }

    /// Where the running task `id` runs; none for one that ended or was never there.
    pub(crate) fn place_of(&self, id: &str) -> Option<&Place> {
        self.commands
            .iter()
            .find(|command| command.is_task && command.id == id)
            .map(|command| &command.place)
    }

    /// The task `id` is asked to stop: the desktop shows it so.
    pub(crate) fn note_stopping(&mut self, id: &str) {
        self.mark(id, true);
    }

    /// The stop of the task `id` came to nothing: it runs as before.
    pub(crate) fn keep_running(&mut self, id: &str) {
        self.mark(id, false);
    }

    /// A stop could not end every command it was to: what is left of the turns that are over is
    /// on the list after all.
    pub(crate) fn list_all_left(&mut self) {
        for command in &mut self.commands {
            if !command.is_task && self.over.has_turn(&command.place.turn) {
                self.tasks.begin(command);
            }
        }
    }

    /// The tasks a stop is on its way for.
    pub(crate) fn stopping(&self) -> Vec<&str> {
        self.commands
            .iter()
            .filter(|command| command.is_task && command.is_stopping)
            .map(|command| command.id.as_str())
            .collect()
    }

    /// The conversation can no longer be followed.
    pub(crate) fn settle_all(&mut self, now: Timestamp) {
        self.commands.clear();
        self.tasks.give_up(now);
    }

    /// What it takes in memory, about.
    pub(crate) fn bytes(&self) -> usize {
        let commands: usize = self.commands.iter().map(Command::bytes).sum();
        commands + self.tasks.bytes() + self.over.bytes()
    }

    /// The command of `turn` under this id, else the one found without its turn.
    fn position(&self, turn: &str, item: &str, told: &Told<'_>) -> Option<usize> {
        let mut commands = self.commands.iter();
        let known = commands.position(|command| command.is(turn, item));
        known.or_else(|| {
            let mut commands = self.commands.iter();
            commands.position(|command| command.may_be(item, told))
        })
    }

    fn find(&mut self, turn: &str, item: &str, told: &Told<'_>) -> Option<&mut Command> {
        let at = self.position(turn, item, told)?;
        self.commands.get_mut(at)
    }

    fn begin(&mut self, mut command: Command, is_task: bool) {
        if is_task {
            self.tasks.begin(&mut command);
        }
        self.commands.push(command);
    }

    fn mark(&mut self, id: &str, is_stopping: bool) {
        let mut commands = self.commands.iter_mut();
        if let Some(command) = commands.find(|command| command.is_task && command.id == id) {
            command.is_stopping = is_stopping;
        }
    }
}
