//! Tasks of 協作 (`docs/crew.md`): what lists show of each, its spec and report apart, and its
//! history. Nothing here ever reads every task's spec or report.

use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, Row, Transaction, params, params_from_iter};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::crew_results::CrewResult;
use crate::error::StoreError;
use crate::teams::TeamWorkerRecord;

/// History entries kept per task; the oldest go first.
pub const MAX_CREW_HISTORY: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewTaskRecord {
    /// In the order they were made; set by the store when the task is added.
    pub seq: i64,
    pub id: String,
    pub goal: String,
    pub project: String,
    pub title: String,
    pub reference: Option<String>,
    pub member: Option<String>,
    pub member_name: String,
    /// `account:<uuid>`, `account:<uuid>#codex` or `agent:<id>`.
    pub worker: String,
    pub worker_name: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub tier: Option<String>,
    pub state: String,
    /// Order among waiting tasks, lowest first.
    pub rank: i64,
    /// JSON the daemon writes.
    pub question: Option<String>,
    pub stop: Option<String>,
    pub outcome: Option<String>,
    pub summary: Option<String>,
    pub closed: Option<String>,
    pub changes: Option<String>,
    pub depends_on: String,
    pub uses: String,
    pub workspace: String,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub worktree: Option<String>,
    pub session: Option<String>,
    pub has_transcript: bool,
    pub is_read_only: bool,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub settled_at: Option<Timestamp>,
    pub since: Timestamp,
    /// A JSON array of path prefixes.
    pub scope: String,
    /// JSON the daemon writes.
    pub variant: Option<String>,
    pub forked_from: Option<String>,
    /// JSON the daemon writes.
    pub review: Option<String>,
    pub standing: Option<String>,
    /// JSON the daemon writes.
    pub hand_in: Option<String>,
    /// JSON the daemon writes: who verifies it and how far that got.
    pub verification: Option<String>,
}

/// A task of before the rewrite: the ids made since have five characters after the `t`.
const IS_OLD: &str = "length(id) < 6";
/// The `crew_meta` key, before the project's id, of when its person agreed.
pub(crate) const OLD_AGREED: &str = "old_worktrees_agreed:";

/// A closed task of before the rewrite that still has a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewOldWorktreeRecord {
    pub id: String,
    pub title: String,
    pub worktree: String,
    /// Why it stayed when it was last tried.
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewHistoryRecord {
    pub at: Timestamp,
    /// `you`, `lead`, `member` or `plugin`; `None` is Claude Manager.
    pub speaker: Option<String>,
    pub what: String,
    pub text: Option<String>,
    /// With `plugin`: which, as JSON the daemon writes.
    pub plugin: Option<String>,
}

/// Which tasks a page lists, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrewTaskFilter {
    pub project: Option<String>,
    pub goal: Option<String>,
    /// Any of these; empty is any state.
    pub states: Vec<&'static str>,
    /// A member card's id.
    pub member: Option<String>,
    pub reference: Option<String>,
    /// In the id, title, summary, reference, spec, report, scope or a changed file's path, case
    /// aside.
    pub text: Option<String>,
    /// Tasks made before the one with this `seq`.
    pub before: Option<i64>,
    pub limit: u32,
    /// Only those of one result, whatever their state.
    pub result: Option<CrewResult>,
}

pub(crate) const COLUMNS: &str = "seq, id, goal_id, project_id, title, reference, member_id, member_name, \
    worker, worker_name, model, effort, tier, state, rank, question, stop, outcome, summary, \
    closed, changes, depends_on, uses, workspace, branch, base, worktree, session, \
    has_transcript, is_read_only, created_at, started_at, settled_at, since, scope, variant, \
    forked_from, review, standing, hand_in, verification";

impl Store {
    /// Every task that is not closed, oldest first.
    pub fn open_crew_tasks(&self) -> Result<Vec<CrewTaskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_tasks WHERE state <> 'closed' ORDER BY seq"
        ))?;
        let tasks = statement
            .query_map([], task_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(tasks)
    }

    /// Whether the account's `provider` has a task that is not closed, by its card, or by the
    /// conversation it goes on in where the card is another worker's by now. One whose card is
    /// gone goes on only with another member.
    pub fn has_crew_work(
        &self,
        instance: InstanceId,
        provider: Provider,
    ) -> Result<bool, StoreError> {
        let worker = match provider {
            Provider::Claude => TeamWorkerRecord::Account(instance),
            Provider::Codex => TeamWorkerRecord::Codex(instance),
        };
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM crew_tasks t JOIN crew_members m ON m.id = t.member_id \
             WHERE t.state <> 'closed' \
             AND (t.worker = ?3 OR (m.instance_id = ?1 AND m.provider = ?2)))",
            params![instance.to_string(), provider.as_str(), worker.key()],
            |row| row.get(0),
        )?)
    }

    /// Closed tasks whose worktree is recorded still and may be cleaned up without asking, those
    /// made after `after` (a `seq`) first: those of before the rewrite only in projects whose
    /// person agreed.
    pub fn crew_tasks_with_worktrees(
        &self,
        after: i64,
        limit: u32,
    ) -> Result<Vec<CrewTaskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_tasks WHERE state = 'closed' AND worktree IS NOT NULL \
             AND seq > ?1 AND (NOT ({IS_OLD}) OR EXISTS \
             (SELECT 1 FROM crew_meta WHERE key = ?2 || project_id)) ORDER BY seq LIMIT ?3"
        ))?;
        let tasks = statement
            .query_map(params![after, OLD_AGREED, limit], task_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(tasks)
    }

    /// The project's closed tasks of before the rewrite whose worktree is recorded still, oldest
    /// first, and how many there are.
    pub fn crew_old_worktrees(
        &self,
        project: &str,
        limit: u32,
    ) -> Result<(Vec<CrewOldWorktreeRecord>, u32), StoreError> {
        let filter =
            format!("project_id = ?1 AND state = 'closed' AND worktree IS NOT NULL AND ({IS_OLD})");
        let total = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM crew_tasks WHERE {filter}"),
            [project],
            |row| row.get(0),
        )?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT id, title, worktree, (SELECT text FROM crew_task_history \
             WHERE task_id = crew_tasks.id AND what = 'kept' \
             ORDER BY crew_task_history.id DESC LIMIT 1) AS kept \
             FROM crew_tasks WHERE {filter} ORDER BY seq LIMIT ?2"
        ))?;
        let found = statement
            .query_map(params![project, limit], |row| {
                Ok(CrewOldWorktreeRecord {
                    id: row.get("id")?,
                    title: row.get("title")?,
                    worktree: row.get("worktree")?,
                    kept: row.get("kept")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok((found, total))
    }

    /// The goals of before the rewrite whose project's person did not agree to have what is left
    /// of it cleaned up.
    pub fn crew_old_goals_to_leave(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM crew_goals WHERE EXISTS \
             (SELECT 1 FROM team_goals WHERE team_goals.id = crew_goals.id) AND NOT EXISTS \
             (SELECT 1 FROM crew_meta WHERE key = ?1 || project_id)",
        )?;
        let goals = statement
            .query_map([OLD_AGREED], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(goals)
    }

    /// Whether the project's person agreed to have the worktrees of before the rewrite cleaned up.
    pub fn is_crew_cleanup_agreed(&self, project: &str) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM crew_meta WHERE key = ?1 || ?2)",
            [OLD_AGREED, project],
            |row| row.get(0),
        )?)
    }

    pub fn agree_crew_cleanup(&mut self, project: &str, at: Timestamp) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1 || ?2, ?3) ON CONFLICT(key) DO NOTHING",
            params![OLD_AGREED, project, at.to_string()],
        )?;
        Ok(())
    }

    /// The worktree of a closed task is gone; nothing changes once the task is open again, or
    /// works elsewhere.
    pub fn forget_crew_worktree(&mut self, id: &str, worktree: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_tasks SET worktree = NULL \
             WHERE id = ?1 AND state = 'closed' AND worktree = ?2",
            params![id, worktree],
        )?;
        Ok(())
    }

    pub fn crew_task(&self, id: &str) -> Result<Option<CrewTaskRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM crew_tasks WHERE id = ?1"),
                [id],
                task_from_row,
            )
            .optional()?)
    }

    /// Whether a task of 協作, or of the collaboration before it, has this id.
    pub fn is_crew_task_id_taken(&self, id: &str) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM crew_tasks WHERE id = ?1) \
             OR EXISTS(SELECT 1 FROM team_jobs WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?)
    }

    /// A page of tasks, and how many fit the filter without paging.
    pub fn crew_task_page(
        &self,
        filter: &CrewTaskFilter,
    ) -> Result<(Vec<CrewTaskRecord>, u32), StoreError> {
        let (mut wheres, mut values) = (Vec::new(), Vec::new());
        let mut equals = |column: &str, value: &Option<String>| {
            if let Some(value) = value {
                values.push(Value::Text(value.clone()));
                wheres.push(format!("{column} = ?{}", values.len()));
            }
        };
        equals("project_id", &filter.project);
        equals("goal_id", &filter.goal);
        equals("member_id", &filter.member);
        equals("reference", &filter.reference);
        if !filter.states.is_empty() {
            let marks: Vec<String> = filter
                .states
                .iter()
                .map(|state| {
                    values.push(Value::Text((*state).to_owned()));
                    format!("?{}", values.len())
                })
                .collect();
            wheres.push(format!("state IN ({})", marks.join(", ")));
        }
        if let Some(text) = &filter.text {
            values.push(Value::Text(format!("%{}%", escaped(text))));
            let mark = values.len();
            wheres.push(text_condition(mark));
        }
        if let Some(result) = filter.result {
            wheres.push(result.condition());
        }
        let condition = |wheres: &[String]| {
            if wheres.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", wheres.join(" AND "))
            }
        };
        let total = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM crew_tasks{}", condition(&wheres)),
            params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        if let Some(before) = filter.before {
            values.push(Value::Integer(before));
            wheres.push(format!("seq < ?{}", values.len()));
        }
        values.push(Value::Integer(i64::from(filter.limit)));
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_tasks{} ORDER BY seq DESC LIMIT ?{}",
            condition(&wheres),
            values.len()
        ))?;
        let tasks = statement
            .query_map(params_from_iter(values.iter()), task_from_row)?
            .collect::<Result<_, _>>()?;
        Ok((tasks, total))
    }

    /// The closed tasks among `ids`, with how each was closed (JSON).
    pub fn closed_crew_tasks(
        &self,
        ids: &[String],
    ) -> Result<Vec<(String, Option<String>)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT closed FROM crew_tasks WHERE id = ?1 AND state = 'closed'")?;
        let mut found = Vec::new();
        for id in ids {
            if let Some(closed) = statement.query_row([id], |row| row.get(0)).optional()? {
                found.push((id.clone(), closed));
            }
        }
        Ok(found)
    }

    /// Adds tasks with their specs in one step; their `seq`s come back.
    pub fn add_crew_tasks(
        &mut self,
        tasks: &[(CrewTaskRecord, String)],
    ) -> Result<Vec<i64>, StoreError> {
        self.add_crew_tasks_saving(tasks, None)
    }

    /// Like [`Self::add_crew_tasks`], with `saved` kept as [`Self::save_crew_task`] does in the
    /// same step: a task that comes of another's change is there with that change or not at all.
    pub fn add_crew_tasks_saving(
        &mut self,
        tasks: &[(CrewTaskRecord, String)],
        saved: Option<&CrewTaskRecord>,
    ) -> Result<Vec<i64>, StoreError> {
        let tx = self.conn.transaction()?;
        let mut seqs = Vec::with_capacity(tasks.len());
        for (task, spec) in tasks {
            seqs.push(insert_task(&tx, task, spec, None)?);
        }
        if let Some(saved) = saved {
            save_task(&tx, saved)?;
        }
        tx.commit()?;
        Ok(seqs)
    }

    /// Keeps what changes of a task; what a task never changes (its order and making) stays as
    /// it was added, and its goal changes only with [`Self::set_crew_task_goal`].
    pub fn save_crew_task(&mut self, task: &CrewTaskRecord) -> Result<(), StoreError> {
        save_task(&self.conn, task)
    }
}

fn save_task(conn: &rusqlite::Connection, task: &CrewTaskRecord) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE crew_tasks SET title = ?2, reference = ?3, member_id = ?4, member_name = ?5, \
             worker = ?6, worker_name = ?7, model = ?8, effort = ?9, tier = ?10, state = ?11, \
             rank = ?12, question = ?13, stop = ?14, outcome = ?15, summary = ?16, \
             closed = ?17, changes = ?18, depends_on = ?19, uses = ?20, branch = ?21, \
             base = ?22, worktree = ?23, session = ?24, \
             has_transcript = ?25, started_at = ?26, settled_at = ?27, since = ?28, \
             scope = ?29, variant = ?30, forked_from = ?31, review = ?32, standing = ?33, \
             hand_in = ?34, verification = ?35 WHERE id = ?1",
        params![
            task.id,
            task.title,
            task.reference,
            task.member,
            task.member_name,
            task.worker,
            task.worker_name,
            task.model,
            task.effort,
            task.tier,
            task.state,
            task.rank,
            task.question,
            task.stop,
            task.outcome,
            task.summary,
            task.closed,
            task.changes,
            task.depends_on,
            task.uses,
            task.branch,
            task.base,
            task.worktree,
            task.session,
            task.has_transcript,
            task.started_at.map(millis),
            task.settled_at.map(millis),
            millis(task.since),
            task.scope,
            task.variant,
            task.forked_from,
            task.review,
            task.standing,
            task.hand_in,
            task.verification,
        ],
    )?;
    Ok(())
}

impl Store {
    /// Moves the task to another goal of its project, with its open asks, and adds `entry` to
    /// its history, all at once; whether it moved.
    pub fn set_crew_task_goal(
        &mut self,
        id: &str,
        goal: &str,
        entry: &CrewHistoryRecord,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE crew_tasks SET goal_id = ?2 WHERE id = ?1 AND project_id = \
             (SELECT project_id FROM crew_goals WHERE id = ?2)",
            params![id, goal],
        )?;
        if changed != 1 {
            return Ok(false);
        }
        tx.execute(
            "UPDATE crew_asks SET goal_id = ?2 WHERE task_id = ?1 AND state = 'open'",
            params![id, goal],
        )?;
        insert_history(&tx, id, entry)?;
        keep_latest_history(&tx, id)?;
        tx.commit()?;
        Ok(true)
    }

    /// The task's spec and its latest report.
    pub fn crew_task_texts(
        &self,
        id: &str,
    ) -> Result<Option<(String, Option<String>)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT spec, report FROM crew_task_texts WHERE task_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn set_crew_task_report(&mut self, id: &str, report: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_task_texts SET report = ?2 WHERE task_id = ?1",
            params![id, report],
        )?;
        Ok(())
    }

    pub fn add_crew_history(
        &mut self,
        task: &str,
        entry: &CrewHistoryRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        insert_history(&tx, task, entry)?;
        keep_latest_history(&tx, task)?;
        tx.commit()?;
        Ok(())
    }

    /// The task's latest entries, oldest first.
    pub fn crew_history(&self, task: &str) -> Result<Vec<CrewHistoryRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT at, speaker, what, text, plugin FROM crew_task_history WHERE task_id = ?1 \
             ORDER BY id",
        )?;
        let entries = statement
            .query_map([task], |row| {
                Ok(CrewHistoryRecord {
                    at: timestamp(row, "at")?,
                    speaker: row.get("speaker")?,
                    what: row.get("what")?,
                    text: row.get("text")?,
                    plugin: row.get("plugin")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(entries)
    }
}

/// Where `?mark`, escaped, is looked for.
fn text_condition(mark: usize) -> String {
    let like = |column: &str| format!("{column} LIKE ?{mark} ESCAPE '\\'");
    format!(
        "({} OR {} OR {} OR {} OR {} OR EXISTS (SELECT 1 FROM crew_task_texts AS texts \
         WHERE texts.task_id = crew_tasks.id AND ({} OR {})) OR EXISTS \
         (SELECT 1 FROM crew_task_paths AS paths WHERE paths.task_id = crew_tasks.id AND {}))",
        like("title"),
        like("summary"),
        like("reference"),
        like("id"),
        like("scope"),
        like("texts.spec"),
        like("texts.report"),
        like("paths.path"),
    )
}

pub(crate) fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Lets go of the task's oldest history past [`MAX_CREW_HISTORY`], but for when it last moved:
/// a goal's landing goes by that (`crew_goal_settled_at`).
fn keep_latest_history(tx: &Transaction<'_>, task: &str) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM crew_task_history WHERE task_id = ?1 AND id NOT IN \
         (SELECT id FROM crew_task_history WHERE task_id = ?1 ORDER BY id DESC LIMIT ?2) \
         AND id IS NOT \
         (SELECT MAX(id) FROM crew_task_history WHERE task_id = ?1 AND what = 'moved')",
        params![task, MAX_CREW_HISTORY],
    )?;
    Ok(())
}

pub(crate) fn insert_history(
    tx: &Transaction<'_>,
    task: &str,
    entry: &CrewHistoryRecord,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO crew_task_history (task_id, at, speaker, what, text, plugin) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            task,
            millis(entry.at),
            entry.speaker,
            entry.what,
            entry.text,
            entry.plugin
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_task(
    tx: &Transaction<'_>,
    task: &CrewTaskRecord,
    spec: &str,
    report: Option<&str>,
) -> Result<i64, StoreError> {
    tx.execute(
        &format!(
            "INSERT INTO crew_tasks ({COLUMNS}) VALUES (NULL, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
             ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, \
             ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40)"
        ),
        params![
            task.id,
            task.goal,
            task.project,
            task.title,
            task.reference,
            task.member,
            task.member_name,
            task.worker,
            task.worker_name,
            task.model,
            task.effort,
            task.tier,
            task.state,
            task.rank,
            task.question,
            task.stop,
            task.outcome,
            task.summary,
            task.closed,
            task.changes,
            task.depends_on,
            task.uses,
            task.workspace,
            task.branch,
            task.base,
            task.worktree,
            task.session,
            task.has_transcript,
            task.is_read_only,
            millis(task.created_at),
            task.started_at.map(millis),
            task.settled_at.map(millis),
            millis(task.since),
            task.scope,
            task.variant,
            task.forked_from,
            task.review,
            task.standing,
            task.hand_in,
            task.verification,
        ],
    )?;
    let seq = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO crew_task_texts (task_id, spec, report) VALUES (?1, ?2, ?3)",
        params![task.id, spec, report],
    )?;
    Ok(seq)
}

pub(crate) fn task_from_row(row: &Row<'_>) -> rusqlite::Result<CrewTaskRecord> {
    Ok(CrewTaskRecord {
        seq: row.get("seq")?,
        id: row.get("id")?,
        goal: row.get("goal_id")?,
        project: row.get("project_id")?,
        title: row.get("title")?,
        reference: row.get("reference")?,
        member: row.get("member_id")?,
        member_name: row.get("member_name")?,
        worker: row.get("worker")?,
        worker_name: row.get("worker_name")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        tier: row.get("tier")?,
        state: row.get("state")?,
        rank: row.get("rank")?,
        question: row.get("question")?,
        stop: row.get("stop")?,
        outcome: row.get("outcome")?,
        summary: row.get("summary")?,
        closed: row.get("closed")?,
        changes: row.get("changes")?,
        depends_on: row.get("depends_on")?,
        uses: row.get("uses")?,
        workspace: row.get("workspace")?,
        branch: row.get("branch")?,
        base: row.get("base")?,
        worktree: row.get("worktree")?,
        session: row.get("session")?,
        has_transcript: row.get("has_transcript")?,
        is_read_only: row.get("is_read_only")?,
        created_at: timestamp(row, "created_at")?,
        started_at: optional_timestamp(row, "started_at")?,
        settled_at: optional_timestamp(row, "settled_at")?,
        since: timestamp(row, "since")?,
        scope: row.get("scope")?,
        variant: row.get("variant")?,
        forked_from: row.get("forked_from")?,
        review: row.get("review")?,
        standing: row.get("standing")?,
        hand_in: row.get("hand_in")?,
        verification: row.get("verification")?,
    })
}

#[cfg(test)]
#[path = "crew_tests.rs"]
pub(crate) mod tests;
