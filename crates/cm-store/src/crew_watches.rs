//! External conditions the crew waits for (`docs/crew.md`): the lead's watches and members'
//! waits. `condition` is JSON the daemon writes and reads.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::error::StoreError;

/// Ended watches kept per project.
const KEPT_WATCHES: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewWatchRecord {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// A member's wait; `None`: the lead's watch.
    pub task: Option<String>,
    pub condition: String,
    pub note: Option<String>,
    pub deadline: Timestamp,
    /// `pending`, `met`, `expired` or `cancelled`.
    pub state: String,
    pub detail: Option<String>,
    pub created_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

const COLUMNS: &str = "id, project_id, goal_id, task_id, condition, note, deadline, state, \
    detail, created_at, ended_at";

impl Store {
    /// Adds a watch, and lets go of the project's oldest ended ones.
    pub fn add_crew_watch(&mut self, watch: &CrewWatchRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO crew_watches ({COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
            ),
            params![
                watch.id,
                watch.project,
                watch.goal,
                watch.task,
                watch.condition,
                watch.note,
                millis(watch.deadline),
                watch.state,
                watch.detail,
                millis(watch.created_at),
                watch.ended_at.map(millis),
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_watches WHERE project_id = ?1 AND state <> 'pending' AND id NOT IN \
             (SELECT id FROM crew_watches WHERE project_id = ?1 AND state <> 'pending' \
             ORDER BY ended_at DESC, id LIMIT ?2)",
            params![watch.project, KEPT_WATCHES],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn crew_watch(&self, id: &str) -> Result<Option<CrewWatchRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM crew_watches WHERE id = ?1"),
                [id],
                watch_from_row,
            )
            .optional()?)
    }

    /// Every pending watch, oldest first.
    pub fn pending_crew_watches(&self) -> Result<Vec<CrewWatchRecord>, StoreError> {
        self.watches_where("state = 'pending' ORDER BY created_at, id", [])
    }

    /// The project's pending watches and its latest ended ones, newest first.
    pub fn crew_project_watches(
        &self,
        project: &str,
        ended: u32,
    ) -> Result<Vec<CrewWatchRecord>, StoreError> {
        self.watches_where(
            "project_id = ?1 AND (state = 'pending' OR id IN (SELECT id FROM crew_watches \
             WHERE project_id = ?1 AND state <> 'pending' ORDER BY ended_at DESC, id LIMIT ?2)) \
             ORDER BY created_at DESC, id",
            params![project, ended],
        )
    }

    /// A task's waits, newest first.
    pub fn crew_task_watches(
        &self,
        task: &str,
        limit: u32,
    ) -> Result<Vec<CrewWatchRecord>, StoreError> {
        self.watches_where(
            "task_id = ?1 ORDER BY created_at DESC, id LIMIT ?2",
            params![task, limit],
        )
    }

    /// Ends a pending watch; whether it was pending.
    pub fn end_crew_watch(
        &mut self,
        id: &str,
        state: &str,
        detail: Option<&str>,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_watches SET state = ?2, detail = ?3, ended_at = ?4 \
             WHERE id = ?1 AND state = 'pending'",
            params![id, state, detail, millis(at)],
        )?;
        Ok(changed > 0)
    }

    /// Keeps what a pending watch that goes on saw last, and its condition as it is now; whether
    /// it was still pending.
    pub fn keep_crew_watch(
        &mut self,
        id: &str,
        condition: &str,
        detail: Option<&str>,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_watches SET condition = ?2, detail = ?3 \
             WHERE id = ?1 AND state = 'pending'",
            params![id, condition, detail],
        )?;
        Ok(changed > 0)
    }

    fn watches_where(
        &self,
        condition: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<CrewWatchRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_watches WHERE {condition}"
        ))?;
        let watches = statement
            .query_map(values, watch_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(watches)
    }
}

fn watch_from_row(row: &Row<'_>) -> rusqlite::Result<CrewWatchRecord> {
    Ok(CrewWatchRecord {
        id: row.get("id")?,
        project: row.get("project_id")?,
        goal: row.get("goal_id")?,
        task: row.get("task_id")?,
        condition: row.get("condition")?,
        note: row.get("note")?,
        deadline: timestamp(row, "deadline")?,
        state: row.get("state")?,
        detail: row.get("detail")?,
        created_at: timestamp(row, "created_at")?,
        ended_at: optional_timestamp(row, "ended_at")?,
    })
}
