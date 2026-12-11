//! Fewer approvals (`docs/crew.md`〈指令核准〉): approvals that hold beyond one question, the
//! scripts members asked to run as they read then, and a goal's rules.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::crew_asks::CrewAskRecord;
use crate::error::StoreError;

/// Commands one task keeps approved for the rest of it; the oldest go first.
pub const KEPT_CREW_TASK_ALLOWED: u32 = 32;
/// Scripts one goal keeps approved while they stay the same; the oldest go first.
pub const KEPT_CREW_GOAL_ALLOWED: u32 = 64;
/// Scripts one goal keeps as they were asked; the oldest go first.
pub const KEPT_CREW_SCRIPTS: u32 = 100;
/// Declined and revoked rules one goal keeps; the oldest go first.
pub const KEPT_CREW_SETTLED_RULES: u32 = 50;

/// A command approved for the rest of its task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewTaskAllowedRecord {
    pub task: String,
    pub command: String,
    /// `user` or `lead`.
    pub by: String,
    pub at: Timestamp,
}

/// A script as a member asked to run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewScriptRecord {
    pub goal: String,
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub text: Option<String>,
    pub asked_at: Timestamp,
    pub approved_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewRuleRecord {
    pub id: String,
    pub goal: String,
    /// `exact`, `prefix`, `read` or `tool`.
    pub kind: String,
    pub value: String,
    pub reason: Option<String>,
    /// `proposed`, `active`, `declined` or `revoked`.
    pub state: String,
    pub proposed_at: Timestamp,
    pub decided_at: Option<Timestamp>,
    pub hits: u32,
    pub hit_at: Option<Timestamp>,
}

const SCRIPT_COLUMNS: &str = "goal_id, path, sha256, bytes, text, asked_at, approved_at";
const RULE_COLUMNS: &str =
    "id, goal_id, kind, value, reason, state, proposed_at, decided_at, hits, hit_at";
const ASK_COLUMNS: &str = "id, goal_id, task_id, kind, body, state, answer, answered_by, \
    created_at, answered_at";

impl Store {
    /// The command is approved for the rest of the task, now; the task's oldest such go past
    /// the most kept.
    pub fn allow_crew_task_command(
        &mut self,
        allowed: &CrewTaskAllowedRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO crew_task_allowed (task_id, command, approved_by, at) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT (task_id, command) DO UPDATE SET \
             approved_by = excluded.approved_by, at = excluded.at",
            params![
                allowed.task,
                allowed.command,
                allowed.by,
                millis(allowed.at)
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_task_allowed WHERE task_id = ?1 AND command NOT IN \
             (SELECT command FROM crew_task_allowed WHERE task_id = ?1 \
             ORDER BY at DESC, command LIMIT ?2)",
            params![allowed.task, KEPT_CREW_TASK_ALLOWED],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every task's commands approved for the rest of it, oldest first.
    pub fn crew_task_allowed(&self) -> Result<Vec<CrewTaskAllowedRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT task_id, command, approved_by, at FROM crew_task_allowed \
             ORDER BY task_id, at, command",
        )?;
        let allowed = statement
            .query_map([], |row| {
                Ok(CrewTaskAllowedRecord {
                    task: row.get("task_id")?,
                    command: row.get("command")?,
                    by: row.get("approved_by")?,
                    at: timestamp(row, "at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(allowed)
    }

    /// What was approved for the rest of the task ends with it; how many.
    pub fn forget_crew_task_allowed(&mut self, task: &str) -> Result<usize, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM crew_task_allowed WHERE task_id = ?1", [task])?)
    }

    /// `command` with the script of `sha256` is approved for every task of the goal; the goal's
    /// oldest such go past the most kept.
    pub fn allow_crew_goal_script(
        &mut self,
        goal: &str,
        command: &str,
        sha256: &str,
        by: &str,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO crew_goal_allowed (goal_id, command, sha256, approved_by, at) \
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (goal_id, command, sha256) DO UPDATE SET \
             approved_by = excluded.approved_by, at = excluded.at",
            params![goal, command, sha256, by, millis(at)],
        )?;
        tx.execute(
            "DELETE FROM crew_goal_allowed WHERE goal_id = ?1 AND (command, sha256) NOT IN \
             (SELECT command, sha256 FROM crew_goal_allowed WHERE goal_id = ?1 \
             ORDER BY at DESC, command, sha256 LIMIT ?2)",
            params![goal, KEPT_CREW_GOAL_ALLOWED],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Who approved `command` with the script of `sha256` for the goal, if anyone did: `user`
    /// or `lead`.
    pub fn crew_goal_script_allowed_by(
        &self,
        goal: &str,
        command: &str,
        sha256: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT approved_by FROM crew_goal_allowed \
                 WHERE goal_id = ?1 AND command = ?2 AND sha256 = ?3",
                params![goal, command, sha256],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Keeps a script as it was asked to run; one kept already keeps its approval and gets the
    /// later time. The goal's oldest go past the most kept.
    pub fn keep_crew_script(&mut self, script: &CrewScriptRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO crew_scripts ({SCRIPT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (goal_id, path, sha256) DO UPDATE SET \
                 asked_at = max(asked_at, excluded.asked_at), \
                 text = coalesce(text, excluded.text)"
            ),
            params![
                script.goal,
                script.path,
                script.sha256,
                i64::try_from(script.bytes).unwrap_or(i64::MAX),
                script.text,
                millis(script.asked_at),
                script.approved_at.map(millis),
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_scripts WHERE goal_id = ?1 AND id NOT IN \
             (SELECT id FROM crew_scripts WHERE goal_id = ?1 \
             ORDER BY max(asked_at, coalesce(approved_at, 0)) DESC, id DESC LIMIT ?2)",
            params![script.goal, KEPT_CREW_SCRIPTS],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn crew_script(
        &self,
        goal: &str,
        path: &str,
        sha256: &str,
    ) -> Result<Option<CrewScriptRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SCRIPT_COLUMNS} FROM crew_scripts \
                     WHERE goal_id = ?1 AND path = ?2 AND sha256 = ?3"
                ),
                params![goal, path, sha256],
                script_from_row,
            )
            .optional()?)
    }

    /// The version of the goal's script at `path` approved last.
    pub fn last_approved_crew_script(
        &self,
        goal: &str,
        path: &str,
    ) -> Result<Option<CrewScriptRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SCRIPT_COLUMNS} FROM crew_scripts WHERE goal_id = ?1 AND path = ?2 \
                     AND approved_at IS NOT NULL ORDER BY approved_at DESC, id DESC LIMIT 1"
                ),
                params![goal, path],
                script_from_row,
            )
            .optional()?)
    }

    /// That version of the script was approved now; whether it was kept.
    pub fn approve_crew_script(
        &mut self,
        goal: &str,
        path: &str,
        sha256: &str,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_scripts SET approved_at = ?4 \
             WHERE goal_id = ?1 AND path = ?2 AND sha256 = ?3",
            params![goal, path, sha256, millis(at)],
        )?;
        Ok(changed > 0)
    }

    /// Adds a rule; the goal's oldest declined and revoked ones go past the most kept.
    pub fn add_crew_rule(&mut self, rule: &CrewRuleRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO crew_rules ({RULE_COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                rule.id,
                rule.goal,
                rule.kind,
                rule.value,
                rule.reason,
                rule.state,
                millis(rule.proposed_at),
                rule.decided_at.map(millis),
                rule.hits,
                rule.hit_at.map(millis),
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_rules WHERE goal_id = ?1 AND state IN ('declined', 'revoked') \
             AND id NOT IN (SELECT id FROM crew_rules WHERE goal_id = ?1 \
             AND state IN ('declined', 'revoked') \
             ORDER BY coalesce(decided_at, proposed_at) DESC, id LIMIT ?2)",
            params![rule.goal, KEPT_CREW_SETTLED_RULES],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every goal's rules that are proposed or active, oldest first.
    pub fn open_crew_rules(&self) -> Result<Vec<CrewRuleRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {RULE_COLUMNS} FROM crew_rules WHERE state IN ('proposed', 'active') \
             ORDER BY proposed_at, id"
        ))?;
        let rules = statement
            .query_map([], rule_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rules)
    }

    pub fn crew_rule(&self, id: &str) -> Result<Option<CrewRuleRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {RULE_COLUMNS} FROM crew_rules WHERE id = ?1"),
                [id],
                rule_from_row,
            )
            .optional()?)
    }

    /// The rule goes from `from` to `to`, decided now; whether it was in `from`.
    pub fn decide_crew_rule(
        &mut self,
        id: &str,
        from: &str,
        to: &str,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_rules SET state = ?3, decided_at = ?4 WHERE id = ?1 AND state = ?2",
            params![id, from, to, millis(at)],
        )?;
        Ok(changed > 0)
    }

    /// The active rule approved one more command, now; whether it is active.
    pub fn count_crew_rule_hit(&mut self, id: &str, at: Timestamp) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_rules SET hits = hits + 1, hit_at = ?2 WHERE id = ?1 AND state = 'active'",
            params![id, millis(at)],
        )?;
        Ok(changed > 0)
    }

    /// The commands the goal's rules (or that one) approved, as the record of decisions keeps
    /// them, newest first.
    pub fn crew_rule_hits(
        &self,
        goal: &str,
        rule: Option<&str>,
        limit: u32,
    ) -> Result<Vec<CrewAskRecord>, StoreError> {
        // Only a body that is JSON is read for its rule: a CASE decides that first.
        let mut statement = self.conn.prepare(&format!(
            "SELECT {ASK_COLUMNS} FROM (SELECT *, CASE WHEN json_valid(body) \
             THEN json_extract(body, '$.rule') END AS rule FROM crew_asks \
             WHERE goal_id = ?1 AND kind = 'command') \
             WHERE typeof(rule) = 'text' AND (?2 IS NULL OR rule = ?2) \
             ORDER BY created_at DESC, id DESC LIMIT ?3"
        ))?;
        let hits = statement
            .query_map(params![goal, rule, limit], crate::crew_asks::ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(hits)
    }
}

fn script_from_row(row: &Row<'_>) -> rusqlite::Result<CrewScriptRecord> {
    Ok(CrewScriptRecord {
        goal: row.get("goal_id")?,
        path: row.get("path")?,
        sha256: row.get("sha256")?,
        bytes: u64::try_from(row.get::<_, i64>("bytes")?).unwrap_or_default(),
        text: row.get("text")?,
        asked_at: timestamp(row, "asked_at")?,
        approved_at: optional_timestamp(row, "approved_at")?,
    })
}

fn rule_from_row(row: &Row<'_>) -> rusqlite::Result<CrewRuleRecord> {
    Ok(CrewRuleRecord {
        id: row.get("id")?,
        goal: row.get("goal_id")?,
        kind: row.get("kind")?,
        value: row.get("value")?,
        reason: row.get("reason")?,
        state: row.get("state")?,
        proposed_at: timestamp(row, "proposed_at")?,
        decided_at: optional_timestamp(row, "decided_at")?,
        hits: row.get("hits")?,
        hit_at: optional_timestamp(row, "hit_at")?,
    })
}

#[cfg(test)]
#[path = "crew_approvals_tests.rs"]
mod tests;
