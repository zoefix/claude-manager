//! What waits for the person without blocking anyone (`docs/crew.md`). Bodies are JSON the
//! daemon writes and reads.

use jiff::Timestamp;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, Row, params, params_from_iter};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::crew_tasks::escaped;
use crate::error::StoreError;

/// Settled asks kept per goal: as many decisions (questions and reports' lines) as commands.
pub const KEPT_CREW_ASKS: u32 = 200;

/// Which of a project's decisions to read, latest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewDecisionFilter {
    pub project: String,
    pub goal: Option<String>,
    /// In the question, its options, the answer or the goal's title, case aside.
    pub text: Option<String>,
    /// Decided before this one: when, and its id.
    pub before: Option<(Timestamp, String)>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewAskRecord {
    pub id: String,
    pub goal: String,
    pub task: Option<String>,
    /// `question`, `report`, `command` or `new_goal`.
    pub kind: String,
    pub body: String,
    /// `open`, `answered` or `dismissed`.
    pub state: String,
    pub answer: Option<String>,
    /// `user` or `lead`.
    pub answered_by: Option<String>,
    pub created_at: Timestamp,
    pub answered_at: Option<Timestamp>,
}

const COLUMNS: &str = "id, goal_id, task_id, kind, body, state, answer, answered_by, created_at, \
    answered_at";

impl Store {
    /// Adds an ask, and lets go of the goal's oldest settled ones.
    pub fn add_crew_ask(&mut self, ask: &CrewAskRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO crew_asks ({COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                ask.id,
                ask.goal,
                ask.task,
                ask.kind,
                ask.body,
                ask.state,
                ask.answer,
                ask.answered_by,
                millis(ask.created_at),
                ask.answered_at.map(millis),
            ],
        )?;
        // Commands, which come often, never push decisions out.
        tx.execute(
            "DELETE FROM crew_asks WHERE goal_id = ?1 AND state <> 'open' \
             AND (kind = 'command') = ?3 AND id NOT IN \
             (SELECT id FROM crew_asks WHERE goal_id = ?1 AND state <> 'open' \
             AND (kind = 'command') = ?3 ORDER BY created_at DESC, id LIMIT ?2)",
            params![ask.goal, KEPT_CREW_ASKS, ask.kind == "command"],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn crew_ask(&self, id: &str) -> Result<Option<CrewAskRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM crew_asks WHERE id = ?1"),
                [id],
                ask_from_row,
            )
            .optional()?)
    }

    /// Every open ask, oldest first.
    pub fn open_crew_asks(&self) -> Result<Vec<CrewAskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_asks WHERE state = 'open' ORDER BY created_at, id"
        ))?;
        let asks = statement
            .query_map([], ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(asks)
    }

    /// The goal's asks, newest first.
    pub fn crew_goal_asks(&self, goal: &str, limit: u32) -> Result<Vec<CrewAskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_asks WHERE goal_id = ?1 \
             ORDER BY created_at DESC, id LIMIT ?2"
        ))?;
        let asks = statement
            .query_map(params![goal, limit], ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(asks)
    }

    /// Rewrites an open ask's body; whether it was open.
    pub fn set_crew_ask_body(&mut self, id: &str, body: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_asks SET body = ?2 WHERE id = ?1 AND state = 'open'",
            params![id, body],
        )?;
        Ok(changed > 0)
    }

    /// The project's questions and reports' lines that someone answered or dismissed; a line a
    /// later report replaced is none.
    pub fn crew_decisions(
        &self,
        filter: &CrewDecisionFilter,
    ) -> Result<Vec<CrewAskRecord>, StoreError> {
        let mut values = vec![Value::Text(filter.project.clone())];
        let mut wheres = vec![
            "goal_id IN (SELECT id FROM crew_goals WHERE project_id = ?1)".to_owned(),
            "kind IN ('question', 'report') AND state <> 'open'".to_owned(),
            "answered_by IS NOT NULL AND answered_at IS NOT NULL".to_owned(),
        ];
        if let Some(goal) = &filter.goal {
            values.push(Value::Text(goal.clone()));
            wheres.push(format!("goal_id = ?{}", values.len()));
        }
        if let Some((at, id)) = &filter.before {
            values.push(Value::Integer(millis(*at)));
            values.push(Value::Text(id.clone()));
            let (at, id) = (values.len() - 1, values.len());
            wheres.push(format!(
                "(answered_at < ?{at} OR (answered_at = ?{at} AND id < ?{id}))"
            ));
        }
        if let Some(text) = &filter.text {
            values.push(Value::Text(format!("%{}%", escaped(text))));
            let like = |column: &str| format!("{column} LIKE ?{} ESCAPE '\\'", values.len());
            wheres.push(format!(
                "({} OR {} OR EXISTS (SELECT 1 FROM json_each(body, '$.options') WHERE {}) \
                 OR goal_id IN (SELECT id FROM crew_goals WHERE project_id = ?1 AND {}))",
                like("json_extract(body, '$.text')"),
                like("answer"),
                like("value"),
                like("title"),
            ));
        }
        values.push(Value::Integer(i64::from(filter.limit)));
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_asks WHERE {} ORDER BY answered_at DESC, id DESC LIMIT ?{}",
            wheres.join(" AND "),
            values.len()
        ))?;
        let decisions = statement
            .query_map(params_from_iter(values.iter()), ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(decisions)
    }

    /// Answers or dismisses an open ask; whether it was open.
    pub fn settle_crew_ask(
        &mut self,
        id: &str,
        state: &str,
        answer: Option<&str>,
        by: Option<&str>,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_asks SET state = ?2, answer = ?3, answered_by = ?4, answered_at = ?5 \
             WHERE id = ?1 AND state = 'open'",
            params![id, state, answer, by, millis(at)],
        )?;
        Ok(changed > 0)
    }
}

pub(crate) fn ask_from_row(row: &Row<'_>) -> rusqlite::Result<CrewAskRecord> {
    Ok(CrewAskRecord {
        id: row.get("id")?,
        goal: row.get("goal_id")?,
        task: row.get("task_id")?,
        kind: row.get("kind")?,
        body: row.get("body")?,
        state: row.get("state")?,
        answer: row.get("answer")?,
        answered_by: row.get("answered_by")?,
        created_at: timestamp(row, "created_at")?,
        answered_at: optional_timestamp(row, "answered_at")?,
    })
}
