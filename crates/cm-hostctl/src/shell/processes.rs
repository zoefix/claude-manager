//! Process groups this connection started, so none outlives it unless asked to. What they
//! start is followed too (see [`Tree`]), and each command is recorded for the daemon.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::command::{group_alive, interrupt_tree, kill_tree};
use super::detached::Detached;
use super::jobs::JobSignal;
use super::log::OutputLog;
use super::recording::{Started, note_group_gone, now_ms, record_of, set_end, start_of};
use super::run::Exit;
use super::tree::Tree;
use crate::ledger::{Kind, Ledger, OUTPUT_BYTES};

/// How often running commands are looked at: what they started, and their output.
const LOOK_EVERY: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(50);
/// What survives SIGKILL for longer than this is left to the daemon.
const KILL_GRACE: Duration = Duration::from_secs(1);

#[derive(Clone, Default)]
pub(crate) struct Processes {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    live: HashMap<u32, Entry>,
    ledger: Option<Arc<Ledger>>,
    runs: u32,
    /// The connection is ending: whatever still starts is stopped at once.
    is_closed: bool,
}

struct Entry {
    record: Option<(String, Kind)>,
    tree: Tree,
    output: Option<Arc<Mutex<OutputLog>>>,
    /// How far into the output the record goes.
    recorded: u64,
    /// The command itself ended; its group may still hold what it left running.
    is_done: bool,
    /// Asked to stop: what left its group is stopped too, even after the command ends.
    is_stopping: bool,
}

impl Processes {
    /// Records every command from now on.
    pub(crate) fn record_into(&self, ledger: Arc<Ledger>) {
        self.lock().ledger = Some(ledger);
    }

    /// Remembers `pid` (the leader of its own group on Unix) until stopped or kept.
    pub(crate) fn track(&self, pid: u32, started: Started) -> Tracked {
        let start_us = start_of(pid);
        let mut state = self.lock();
        let tracked = Tracked {
            pid,
            processes: self.clone(),
            is_settled: state.is_closed,
        };
        if state.is_closed {
            drop(state);
            kill_tree(pid, true);
            return tracked;
        }
        let name = match started.id.clone() {
            Some(id) => id,
            None => {
                state.runs += 1;
                format!("r{}", state.runs)
            }
        };
        let record = state.ledger.as_ref().map(|ledger| {
            let record = record_of(&started, pid, start_us, now_ms());
            ledger.add(&name, record);
            (name, started.kind)
        });
        state.live.insert(
            pid,
            Entry {
                record,
                tree: Tree::default(),
                output: started.output,
                recorded: 0,
                is_done: false,
                is_stopping: false,
            },
        );
        tracked
    }

    /// Records a detached command, which is not this connection's to stop.
    pub(crate) fn record_detached(&self, job: &Detached, cwd: &std::path::Path) {
        let Some(ledger) = self.lock().ledger.clone() else {
            return;
        };
        let id = detached_name(job.pid);
        let started = Started {
            kind: Kind::Detached,
            id: Some(id.clone()),
            command: job.command.clone(),
            cwd: cwd.to_owned(),
            output: None,
        };
        let mut record = record_of(&started, job.pid, job.start_us, job.started * 1000);
        record.log = Some(job.log.clone());
        ledger.add(&id, record);
    }

    /// Takes back [`Self::record_detached`] for one that never got to run.
    pub(crate) fn forget_detached(&self, pid: u32) {
        if let Some(ledger) = self.lock().ledger.clone() {
            ledger.remove(&detached_name(pid));
        }
    }

    /// Interrupts a command's group, or stops it with everything seen below it.
    pub(crate) fn signal(&self, pid: u32, signal: JobSignal) {
        if signal == JobSignal::Interrupt {
            interrupt_tree(pid);
            return;
        }
        let is_forceful = signal == JobSignal::Kill;
        let mut state = self.lock();
        match state.live.get_mut(&pid) {
            Some(entry) => {
                entry.is_stopping = true;
                entry.tree.refresh((!entry.is_done).then_some(pid));
                kill_tree(pid, is_forceful);
                entry.tree.signal(is_forceful);
            }
            None => {
                let mut tree = Tree::default();
                tree.refresh(Some(pid));
                kill_tree(pid, is_forceful);
                tree.signal(is_forceful);
            }
        }
    }

    /// Whether something of the command `pid` started may still run.
    pub(crate) fn holds(&self, pid: u32) -> bool {
        self.lock().live.contains_key(&pid)
    }

    /// Whether the daemon stopped the command recorded as `name`, as the person asked in the app.
    pub(crate) fn is_stopped_by_daemon(&self, name: &str) -> bool {
        let ledger = self.lock().ledger.clone();
        ledger.is_some_and(|ledger| ledger.is_stopped(name))
    }

    /// Looks at what runs: what it started since the last look, and its newest output.
    pub(crate) fn observe(&self) {
        let mut state = self.lock();
        let ledger = state.ledger.clone();
        let mut gone = Vec::new();
        for (&pid, entry) in &mut state.live {
            if !entry.is_done || entry.is_stopping {
                entry.tree.refresh((!entry.is_done).then_some(pid));
            }
            if entry.is_done {
                if !group_alive(pid) {
                    if let (Some(ledger), Some((name, _))) = (&ledger, &entry.record) {
                        ledger.change(name, note_group_gone);
                    }
                    if !entry.tree.is_running() {
                        gone.push(pid);
                    }
                }
                continue;
            }
            let outside = entry.tree.outside(pid);
            let output = entry.newer_output();
            if let (Some(ledger), Some((name, _))) = (&ledger, &entry.record) {
                ledger.change(name, |record| {
                    let mut is_changed = record.descendants != outside;
                    record.descendants = outside;
                    if let Some(output) = output {
                        record.output = output;
                        is_changed = true;
                    }
                    is_changed
                });
            }
        }
        for pid in gone {
            let Some(entry) = state.live.remove(&pid) else {
                continue;
            };
            if let (Some(ledger), Some((name, Kind::Run))) = (&ledger, &entry.record) {
                ledger.remove(name);
            }
        }
    }

    /// Stops everything still remembered at once.
    #[cfg(test)]
    pub(crate) fn stop_all(&self) {
        self.close();
        self.signal_all(true);
    }

    /// The connection is ending: asks everything it still holds to stop, forces what has not
    /// after `grace`, and records how each ended.
    pub(crate) async fn shutdown(&self, grace: Duration) {
        self.close();
        // Windows has no polite way to stop a program without a console.
        if cfg!(unix) {
            self.signal_all(false);
            self.wait_until_over(grace).await;
        }
        self.signal_all(true);
        self.wait_until_over(KILL_GRACE).await;
        self.record_ends();
    }

    fn close(&self) {
        let mut state = self.lock();
        state.is_closed = true;
        for (&pid, entry) in &mut state.live {
            entry.is_stopping = true;
            entry.tree.refresh((!entry.is_done).then_some(pid));
        }
    }

    fn signal_all(&self, is_forceful: bool) {
        let mut state = self.lock();
        for (&pid, entry) in &mut state.live {
            entry.tree.refresh((!entry.is_done).then_some(pid));
            if !entry.is_done || group_alive(pid) {
                kill_tree(pid, is_forceful);
            }
            entry.tree.signal(is_forceful);
        }
    }

    async fn wait_until_over(&self, grace: Duration) {
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline && !self.is_over() {
            tokio::time::sleep(POLL).await;
        }
    }

    fn is_over(&self) -> bool {
        let mut state = self.lock();
        state.live.iter_mut().all(|(&pid, entry)| {
            entry.tree.refresh((!entry.is_done).then_some(pid));
            entry.is_done && !group_alive(pid) && !entry.tree.is_running()
        })
    }

    /// For whatever has not said how it ended.
    fn record_ends(&self) {
        let mut state = self.lock();
        let ledger = state.ledger.clone();
        for (pid, mut entry) in state.live.drain() {
            let output = entry.newer_output();
            let is_group_gone = !group_alive(pid);
            match (&ledger, &entry.record) {
                (Some(ledger), Some((name, Kind::Run))) => ledger.remove(name),
                (Some(ledger), Some((name, _))) => ledger.change(name, |record| {
                    if let Some(output) = output {
                        record.output = output;
                    }
                    record.group_gone |= is_group_gone;
                    set_end(record, None, true)
                }),
                _ => {}
            }
        }
    }

    /// The command itself ended (`exit`), or was given up on.
    fn settle(&self, pid: u32, exit: Option<&Exit>) {
        let mut state = self.lock();
        let ledger = state.ledger.clone();
        let by_connection = state.is_closed;
        let Some(entry) = state.live.get_mut(&pid) else {
            return;
        };
        entry.is_done = true;
        // What left the group of a command that ended by itself meant to; leave it be.
        if !entry.is_stopping {
            entry.tree = Tree::default();
        }
        let is_group_gone = !group_alive(pid);
        let has_leftovers = !is_group_gone || entry.tree.is_running();
        let output = entry.newer_output();
        if let (Some(ledger), Some((name, kind))) = (&ledger, &entry.record) {
            if *kind == Kind::Run && !has_leftovers {
                ledger.remove(name);
            } else {
                ledger.change(name, |record| {
                    if let Some(output) = output {
                        record.output = output;
                    }
                    record.group_gone |= is_group_gone;
                    set_end(record, exit, by_connection)
                });
            }
        }
        if !has_leftovers {
            state.live.remove(&pid);
        }
    }

    fn forget(&self, pid: u32) {
        let mut state = self.lock();
        let Some(entry) = state.live.remove(&pid) else {
            return;
        };
        if let (Some(ledger), Some((name, kind))) = (state.ledger.clone(), &entry.record) {
            if *kind == Kind::Run {
                ledger.remove(name);
            } else {
                let by_connection = state.is_closed;
                let is_group_gone = !group_alive(pid);
                ledger.change(name, |record| {
                    record.group_gone |= is_group_gone;
                    set_end(record, None, by_connection)
                });
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Entry {
    /// The end of the output, when it grew since it was last recorded.
    fn newer_output(&mut self) -> Option<String> {
        let log = self.output.as_ref()?;
        let log = log.lock().unwrap_or_else(PoisonError::into_inner);
        if log.end() == self.recorded {
            return None;
        }
        self.recorded = log.end();
        Some(log.tail(OUTPUT_BYTES))
    }
}

/// Looks at what `processes` runs every second until dropped.
pub(crate) async fn watch(processes: Processes) {
    let mut every = tokio::time::interval(LOOK_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let looked = processes.clone();
        let _ = tokio::task::spawn_blocking(move || looked.observe()).await;
    }
}

/// A started process group. Dropped without [`Tracked::keep`] or [`Tracked::release`] (a
/// cancelled call), it is stopped at once.
pub(crate) struct Tracked {
    pid: u32,
    processes: Processes,
    is_settled: bool,
}

impl Tracked {
    /// The command finished; whatever it left running in its group stops with the connection.
    pub(crate) fn keep(mut self, exit: Option<&Exit>) {
        self.is_settled = true;
        self.processes.settle(self.pid, exit);
    }

    /// Nothing of it is left to stop.
    pub(crate) fn release(mut self) {
        self.is_settled = true;
        self.processes.forget(self.pid);
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        if !self.is_settled {
            self.processes.signal(self.pid, JobSignal::Kill);
            self.processes.forget(self.pid);
        }
    }
}

/// Its job id, which is its record's name too.
fn detached_name(pid: u32) -> String {
    format!("d{pid}")
}

#[cfg(all(test, unix))]
#[path = "processes_tests.rs"]
mod tests;
