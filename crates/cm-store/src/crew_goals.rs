//! Goals, lineups, the pause of all work and the workers' rests of 協作 (`docs/crew.md`).

use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed, parsed_optional, timestamp};
use crate::error::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewGoalRecord {
    pub id: String,
    pub project: String,
    pub title: String,
    pub folder: String,
    pub session: Option<String>,
    /// The account that leads it, or led it last.
    pub lead: Option<InstanceId>,
    /// Which of the account's two; Claude while there is no lead.
    pub lead_provider: Provider,
    /// `starting`, `running`, `idle` or `waiting`.
    pub state: String,
    /// `TeamLeadChange` entries as a JSON array.
    pub lead_changes: String,
    pub repository: Option<String>,
    pub branch: Option<String>,
    /// The commit its branch started from.
    pub base: Option<String>,
    pub work_branch: Option<String>,
    pub worktree: Option<String>,
    /// A `CrewLanding` as JSON.
    pub landing: Option<String>,
    pub is_archived: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewLineupRecord {
    pub id: String,
    pub project: String,
    pub goal: String,
    pub conversation: String,
    /// JSON the daemon writes.
    pub body: String,
    pub applied: Option<String>,
    /// `pending`, `applied`, `dismissed` or `superseded`.
    pub state: String,
    /// `user` or `lead`.
    pub decided_by: Option<String>,
    pub created_at: Timestamp,
    pub decided_at: Option<Timestamp>,
}

/// A worker that rests at a usage limit or cannot work at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewWorkerStateRecord {
    /// `account:<uuid>`, `account:<uuid>#codex` or `agent:<id>`, with what the daemon adds for a
    /// sign-in of its own.
    pub worker: String,
    /// `resting` or `unavailable`.
    pub state: String,
    pub until: Option<Timestamp>,
    pub problem: Option<String>,
    pub detail: Option<String>,
    pub since: Timestamp,
}

const GOAL_COLUMNS: &str = "id, project_id, title, folder, session, lead_instance, state, \
    lead_changes, repository, branch, base, work_branch, worktree, landing, is_archived, \
    created_at, updated_at, lead_provider";

const LINEUP_COLUMNS: &str = "id, project_id, goal_id, conversation, body, applied, state, \
    decided_by, created_at, decided_at";

impl Store {
    /// Every goal, newest first.
    pub fn crew_goals(&self) -> Result<Vec<CrewGoalRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {GOAL_COLUMNS} FROM crew_goals ORDER BY created_at DESC, id"
        ))?;
        let goals = statement
            .query_map([], goal_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(goals)
    }

    pub fn save_crew_goal(&mut self, goal: &CrewGoalRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        write_goal(&tx, goal)?;
        tx.commit()?;
        Ok(())
    }

    /// How many closed tasks each goal has.
    pub fn crew_closed_counts(&self) -> Result<Vec<(String, u32)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT goal_id, COUNT(*) FROM crew_tasks WHERE state = 'closed' GROUP BY goal_id",
        )?;
        let counts = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(counts)
    }

    /// When the last of a goal's tasks was done, stopped or closed, or moved: one moved in from
    /// another goal is new work for it.
    pub fn crew_goal_settled_at(&self, goal: &str) -> Result<Option<Timestamp>, StoreError> {
        Ok(self.conn.query_row(
            "SELECT MAX(at) AS settled_at FROM ( \
             SELECT settled_at AS at FROM crew_tasks WHERE goal_id = ?1 \
             UNION ALL SELECT history.at FROM crew_task_history AS history \
             JOIN crew_tasks AS task ON task.id = history.task_id \
             WHERE task.goal_id = ?1 AND history.what = 'moved')",
            [goal],
            |row| optional_timestamp(row, "settled_at"),
        )?)
    }

    /// Adds a pending lineup; the goal's other pending ones, superseded by it, come back.
    pub fn add_crew_lineup(
        &mut self,
        lineup: &CrewLineupRecord,
    ) -> Result<Vec<CrewLineupRecord>, StoreError> {
        let tx = self.conn.transaction()?;
        let superseded: Vec<String> = {
            let mut statement =
                tx.prepare("SELECT id FROM crew_lineups WHERE goal_id = ?1 AND state = 'pending'")?;
            statement
                .query_map([&lineup.goal], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.execute(
            "UPDATE crew_lineups SET state = 'superseded', decided_at = ?2 \
             WHERE goal_id = ?1 AND state = 'pending'",
            params![lineup.goal, millis(lineup.created_at)],
        )?;
        tx.execute(
            &format!(
                "INSERT INTO crew_lineups ({LINEUP_COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                lineup.id,
                lineup.project,
                lineup.goal,
                lineup.conversation,
                lineup.body,
                lineup.applied,
                lineup.state,
                lineup.decided_by,
                millis(lineup.created_at),
                lineup.decided_at.map(millis),
            ],
        )?;
        tx.commit()?;
        let mut found = Vec::new();
        for id in superseded {
            found.extend(self.crew_lineup(&id)?);
        }
        Ok(found)
    }

    pub fn crew_lineup(&self, id: &str) -> Result<Option<CrewLineupRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {LINEUP_COLUMNS} FROM crew_lineups WHERE id = ?1"),
                [id],
                lineup_from_row,
            )
            .optional()?)
    }

    /// A project's pending lineups and those decided since `since`, newest first.
    pub fn crew_lineups(
        &self,
        project: &str,
        since: Timestamp,
    ) -> Result<Vec<CrewLineupRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {LINEUP_COLUMNS} FROM crew_lineups WHERE project_id = ?1 \
             AND (state = 'pending' OR decided_at >= ?2) ORDER BY created_at DESC, rowid DESC LIMIT 100"
        ))?;
        let lineups = statement
            .query_map(params![project, millis(since)], lineup_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(lineups)
    }

    /// Decides a pending lineup; `None` when it is not pending (or not there).
    pub fn decide_crew_lineup(
        &mut self,
        id: &str,
        state: &str,
        by: &str,
        at: Timestamp,
        applied: Option<&str>,
    ) -> Result<Option<CrewLineupRecord>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_lineups SET state = ?2, decided_by = ?3, decided_at = ?4, applied = ?5 \
             WHERE id = ?1 AND state = 'pending'",
            params![id, state, by, millis(at), applied],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.crew_lineup(id)
    }

    /// Since when all work is paused.
    pub fn crew_pause(&self) -> Result<Option<Timestamp>, StoreError> {
        Ok(self.crew_pause_by()?.map(|(since, _)| since))
    }

    /// Since when all work is paused, and the plugin that paused it (JSON the daemon writes;
    /// `None`: the person).
    pub fn crew_pause_by(&self) -> Result<Option<(Timestamp, Option<String>)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT since, plugin FROM crew_pause WHERE id = 1",
                [],
                |row| Ok((timestamp(row, "since")?, row.get("plugin")?)),
            )
            .optional()?)
    }

    pub fn set_crew_pause(&mut self, since: Option<Timestamp>) -> Result<(), StoreError> {
        self.set_crew_pause_by(since, None)
    }

    /// Pauses all work as `plugin` (`None`: the person) unless it is paused already, or lets
    /// it go on.
    pub fn set_crew_pause_by(
        &mut self,
        since: Option<Timestamp>,
        plugin: Option<&str>,
    ) -> Result<(), StoreError> {
        match since {
            Some(since) => pause_by(&self.conn, since, plugin),
            None => {
                self.conn.execute("DELETE FROM crew_pause", [])?;
                Ok(())
            }
        }
    }

    pub fn crew_worker_states(&self) -> Result<Vec<CrewWorkerStateRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT worker, state, until, problem, detail, since FROM crew_worker_states",
        )?;
        let states = statement
            .query_map([], |row| {
                Ok(CrewWorkerStateRecord {
                    worker: row.get("worker")?,
                    state: row.get("state")?,
                    until: optional_timestamp(row, "until")?,
                    problem: row.get("problem")?,
                    detail: row.get("detail")?,
                    since: timestamp(row, "since")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(states)
    }

    pub fn save_crew_worker_state(
        &mut self,
        record: &CrewWorkerStateRecord,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO crew_worker_states (worker, state, until, problem, detail, \
             since) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                record.worker,
                record.state,
                record.until.map(millis),
                record.problem,
                record.detail,
                millis(record.since),
            ],
        )?;
        Ok(())
    }

    pub fn clear_crew_worker_state(&mut self, worker: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM crew_worker_states WHERE worker = ?1", [worker])?;
        Ok(())
    }
}

/// All work is paused, since `since` unless it was already.
pub(crate) fn pause(conn: &Connection, since: Timestamp) -> Result<(), StoreError> {
    pause_by(conn, since, None)
}

fn pause_by(conn: &Connection, since: Timestamp, plugin: Option<&str>) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO crew_pause (id, since, plugin) VALUES (1, ?1, ?2) \
         ON CONFLICT(id) DO NOTHING",
        params![millis(since), plugin],
    )?;
    Ok(())
}

pub(crate) fn write_goal(tx: &Transaction<'_>, goal: &CrewGoalRecord) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "INSERT INTO crew_goals ({GOAL_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
             ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18) ON CONFLICT(id) DO UPDATE SET \
             title = excluded.title, session = excluded.session, \
             lead_instance = excluded.lead_instance, lead_provider = excluded.lead_provider, \
             state = excluded.state, \
             lead_changes = excluded.lead_changes, repository = excluded.repository, \
             branch = excluded.branch, base = excluded.base, \
             work_branch = excluded.work_branch, worktree = excluded.worktree, \
             landing = excluded.landing, is_archived = excluded.is_archived, \
             updated_at = excluded.updated_at"
        ),
        params![
            goal.id,
            goal.project,
            goal.title,
            goal.folder,
            goal.session,
            goal.lead.map(|id| id.to_string()),
            goal.state,
            goal.lead_changes,
            goal.repository,
            goal.branch,
            goal.base,
            goal.work_branch,
            goal.worktree,
            goal.landing,
            goal.is_archived,
            millis(goal.created_at),
            millis(goal.updated_at),
            goal.lead_provider.as_str(),
        ],
    )?;
    Ok(())
}

fn goal_from_row(row: &Row<'_>) -> rusqlite::Result<CrewGoalRecord> {
    Ok(CrewGoalRecord {
        id: row.get("id")?,
        project: row.get("project_id")?,
        title: row.get("title")?,
        folder: row.get("folder")?,
        session: row.get("session")?,
        lead: parsed_optional(row, "lead_instance", str::parse::<InstanceId>)?,
        lead_provider: parsed(row, "lead_provider", str::parse::<Provider>)?,
        state: row.get("state")?,
        lead_changes: row.get("lead_changes")?,
        repository: row.get("repository")?,
        branch: row.get("branch")?,
        base: row.get("base")?,
        work_branch: row.get("work_branch")?,
        worktree: row.get("worktree")?,
        landing: row.get("landing")?,
        is_archived: row.get("is_archived")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn lineup_from_row(row: &Row<'_>) -> rusqlite::Result<CrewLineupRecord> {
    Ok(CrewLineupRecord {
        id: row.get("id")?,
        project: row.get("project_id")?,
        goal: row.get("goal_id")?,
        conversation: row.get("conversation")?,
        body: row.get("body")?,
        applied: row.get("applied")?,
        state: row.get("state")?,
        decided_by: row.get("decided_by")?,
        created_at: timestamp(row, "created_at")?,
        decided_at: optional_timestamp(row, "decided_at")?,
    })
}
