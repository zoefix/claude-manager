//! What the crew keeps of a task beyond its row: its structured report, what it leaves for the
//! next conversation, the files it changed; and small marks of the crew's own (`docs/crew.md`).

use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::crew_tasks::{COLUMNS, CrewTaskRecord, task_from_row};
use crate::error::StoreError;

/// Most paths of one kind kept per task.
pub const MAX_CREW_TASK_PATHS: usize = 2000;

/// What a task's path says of it (`docs/crew-board.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrewPathKind {
    /// Its scope, as `start` gave it.
    Declared,
    /// What it claimed on the board.
    Claimed,
    /// What it changed, as last recorded.
    Changed,
}

impl CrewPathKind {
    fn word(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Claimed => "claimed",
            Self::Changed => "changed",
        }
    }
}

/// Adds the paths that fit, after `kept` of the kind; those that were new.
fn add_paths(
    tx: &rusqlite::Transaction<'_>,
    task: &str,
    kind: CrewPathKind,
    paths: &[String],
    kept: usize,
) -> Result<Vec<String>, StoreError> {
    let mut add = tx.prepare(
        "INSERT OR IGNORE INTO crew_task_paths (task_id, kind, path) VALUES (?1, ?2, ?3)",
    )?;
    let mut added = Vec::new();
    for path in paths.iter().filter(|path| path.len() <= 4096) {
        if kept + added.len() >= MAX_CREW_TASK_PATHS {
            break;
        }
        if add.execute(params![task, kind.word(), path])? > 0 {
            added.push(path.clone());
        }
    }
    Ok(added)
}
/// Before a mark's key in `crew_meta`.
const MARK: &str = "mark:";

impl Store {
    /// The task's latest structured report, as JSON.
    pub fn crew_task_card(&self, task: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT card FROM crew_task_texts WHERE task_id = ?1",
                [task],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_crew_task_card(&mut self, task: &str, card: Option<&str>) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_task_texts SET card = ?2 WHERE task_id = ?1",
            params![task, card],
        )?;
        Ok(())
    }

    /// What the task leaves for the conversation that takes it over, as JSON, and when it was
    /// saved.
    pub fn crew_task_digest(&self, task: &str) -> Result<Option<(String, Timestamp)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT body, at FROM crew_task_digests WHERE task_id = ?1",
                [task],
                |row| Ok((row.get("body")?, timestamp(row, "at")?)),
            )
            .optional()?)
    }

    pub fn set_crew_task_digest(
        &mut self,
        task: &str,
        body: &str,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_task_digests (task_id, body, at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(task_id) DO UPDATE SET body = excluded.body, at = excluded.at",
            params![task, body, millis(at)],
        )?;
        Ok(())
    }

    /// The files the task changed, as last recorded.
    pub fn crew_task_paths(&self, task: &str) -> Result<Vec<String>, StoreError> {
        self.crew_task_paths_of(task, CrewPathKind::Changed)
    }

    /// Replaces the files it changed, keeping at most [`MAX_CREW_TASK_PATHS`] of at most 4096
    /// bytes each; the other kinds stay.
    pub fn set_crew_task_paths(&mut self, task: &str, paths: &[String]) -> Result<(), StoreError> {
        self.set_crew_task_paths_of(task, CrewPathKind::Changed, paths)
    }

    /// The task's paths of one kind, in order.
    pub fn crew_task_paths_of(
        &self,
        task: &str,
        kind: CrewPathKind,
    ) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT path FROM crew_task_paths WHERE task_id = ?1 AND kind = ?2 ORDER BY path",
        )?;
        let paths = statement
            .query_map(params![task, kind.word()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(paths)
    }

    /// Replaces the task's paths of one kind.
    pub fn set_crew_task_paths_of(
        &mut self,
        task: &str,
        kind: CrewPathKind,
        paths: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM crew_task_paths WHERE task_id = ?1 AND kind = ?2",
            params![task, kind.word()],
        )?;
        add_paths(&tx, task, kind, paths, 0)?;
        tx.commit()?;
        Ok(())
    }

    /// Adds to the task's paths of one kind, up to [`MAX_CREW_TASK_PATHS`] of it; the paths
    /// that were new.
    pub fn add_crew_task_paths(
        &mut self,
        task: &str,
        kind: CrewPathKind,
        paths: &[String],
    ) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let kept: i64 = tx.query_row(
            "SELECT COUNT(*) FROM crew_task_paths WHERE task_id = ?1 AND kind = ?2",
            params![task, kind.word()],
            |row| row.get(0),
        )?;
        let kept = usize::try_from(kept).unwrap_or(usize::MAX);
        let added = add_paths(&tx, task, kind, paths, kept)?;
        tx.commit()?;
        Ok(added)
    }

    /// How long the member's latest tasks ran, in seconds, newest first.
    pub fn crew_member_run_seconds(
        &self,
        member: &str,
        limit: u32,
    ) -> Result<Vec<i64>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT (settled_at - started_at) / 1000 FROM crew_tasks WHERE member_id = ?1 \
             AND started_at IS NOT NULL AND settled_at IS NOT NULL AND settled_at >= started_at \
             ORDER BY seq DESC LIMIT ?2",
        )?;
        let seconds = statement
            .query_map(params![member, limit], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(seconds)
    }

    /// The project's tasks whose state changed at `since` or later, latest change first.
    pub fn crew_tasks_changed_since(
        &self,
        project: &str,
        since: Timestamp,
        limit: u32,
    ) -> Result<Vec<CrewTaskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_tasks WHERE project_id = ?1 AND since >= ?2 \
             ORDER BY since DESC, seq DESC LIMIT ?3"
        ))?;
        let tasks = statement
            .query_map(params![project, millis(since), limit], task_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(tasks)
    }

    /// A small value the crew keeps under `key`, such as what it has warned of.
    pub fn crew_mark(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1 || ?2",
                [MARK, key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_crew_mark(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1 || ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [MARK, key, value],
        )?;
        Ok(())
    }

    /// Forgets the marks whose key starts with `prefix`; how many.
    pub fn forget_crew_marks(&mut self, prefix: &str) -> Result<usize, StoreError> {
        let forgotten = self.conn.execute(
            "DELETE FROM crew_meta WHERE substr(key, 1, length(?1 || ?2)) = ?1 || ?2",
            [MARK, prefix],
        )?;
        Ok(forgotten)
    }
}

#[cfg(test)]
#[path = "crew_ops_tests.rs"]
mod tests;
