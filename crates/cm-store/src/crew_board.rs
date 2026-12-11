//! 協作討論板 (`docs/crew-board.md`): goals' threads and posts, and how far each post got to each
//! recipient. The words are the daemon's to check; these keep and find them.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::error::StoreError;

/// Posts one goal keeps, the newest.
pub const KEPT_CREW_POSTS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewThreadRecord {
    pub id: String,
    pub goal: String,
    /// The kind of the post that opened it.
    pub kind: String,
    /// `open`, `answered`, `with_lead`, `decided` or `closed`.
    pub state: String,
    pub passed_up: Option<String>,
    pub is_for_you: bool,
    pub can_wake: Option<String>,
    pub member_posts: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewPostRecord {
    /// Its order in the store; anything on insert.
    pub seq: i64,
    pub id: String,
    pub thread: String,
    pub goal: String,
    pub kind: String,
    /// `task`, `lead`, `you` or `system`.
    pub author: String,
    pub author_task: Option<String>,
    pub author_member: Option<String>,
    pub author_name: Option<String>,
    pub is_to_all: bool,
    /// A JSON array of paths.
    pub paths: String,
    pub text: String,
    /// JSON the daemon writes.
    pub fact: Option<String>,
    pub due_at: Option<Timestamp>,
    pub due_left: Option<i64>,
    pub created_at: Timestamp,
}

/// How far a post got to one recipient: a task id, `:lead` or `:you`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewDeliveryRecord {
    pub post: String,
    pub recipient: String,
    pub name: Option<String>,
    /// `pending`, `delivered`, `read`, `later` or `withdrawn`.
    pub stage: String,
    pub changed_at: Timestamp,
}

/// What the board caused in a goal this hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrewBoardHour {
    pub hour: Timestamp,
    pub turns: u32,
    pub is_told: bool,
}

const THREAD_COLUMNS: &str = "id, goal_id, kind, state, passed_up, is_for_you, can_wake, \
    member_posts, created_at, updated_at";
const POST_COLUMNS: &str = "seq, id, thread_id, goal_id, kind, author, author_task, \
    author_member, author_name, is_to_all, paths, text, fact, due_at, due_left, created_at";
const DELIVERY_COLUMNS: &str = "post_id, recipient, recipient_name, stage, changed_at";
/// The stages of a post still on its way.
const WAITING: &str = "('pending', 'delivered', 'later')";

impl Store {
    /// Keeps a post with its thread as it is now and its recipients, in one step; the goal
    /// lets go of its oldest posts past [`KEPT_CREW_POSTS`], and of threads left without any.
    pub fn add_crew_post(
        &mut self,
        thread: &CrewThreadRecord,
        post: &CrewPostRecord,
        deliveries: &[CrewDeliveryRecord],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        save_thread(&tx, thread)?;
        tx.execute(
            "INSERT INTO crew_posts (id, thread_id, goal_id, kind, author, author_task, \
             author_member, author_name, is_to_all, paths, text, fact, due_at, due_left, \
             created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                post.id,
                post.thread,
                post.goal,
                post.kind,
                post.author,
                post.author_task,
                post.author_member,
                post.author_name,
                post.is_to_all,
                post.paths,
                post.text,
                post.fact,
                post.due_at.map(millis),
                post.due_left,
                millis(post.created_at),
            ],
        )?;
        for delivery in deliveries {
            put_delivery(&tx, delivery)?;
        }
        tx.execute(
            "DELETE FROM crew_posts WHERE goal_id = ?1 AND seq NOT IN \
             (SELECT seq FROM crew_posts WHERE goal_id = ?1 ORDER BY seq DESC LIMIT ?2)",
            params![
                post.goal,
                i64::try_from(KEPT_CREW_POSTS).unwrap_or(i64::MAX)
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_threads WHERE goal_id = ?1 AND NOT EXISTS \
             (SELECT 1 FROM crew_posts WHERE crew_posts.thread_id = crew_threads.id)",
            [&post.goal],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_crew_thread(&mut self, thread: &CrewThreadRecord) -> Result<(), StoreError> {
        save_thread(&self.conn, thread)
    }

    pub fn crew_thread(&self, id: &str) -> Result<Option<CrewThreadRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {THREAD_COLUMNS} FROM crew_threads WHERE id = ?1"),
                [id],
                thread_from_row,
            )
            .optional()?)
    }

    /// The goal's threads, the latest changed first; `before` is the last of an earlier page
    /// (its time and id).
    pub fn crew_goal_threads(
        &self,
        goal: &str,
        before: Option<(Timestamp, &str)>,
        limit: u32,
    ) -> Result<Vec<CrewThreadRecord>, StoreError> {
        let order = "ORDER BY updated_at DESC, id DESC LIMIT";
        let threads = match before {
            Some((at, id)) => {
                let mut statement = self.conn.prepare(&format!(
                    "SELECT {THREAD_COLUMNS} FROM crew_threads WHERE goal_id = ?1 \
                     AND (updated_at < ?2 OR (updated_at = ?2 AND id < ?3)) {order} ?4"
                ))?;
                statement
                    .query_map(params![goal, millis(at), id, limit], thread_from_row)?
                    .collect::<Result<_, _>>()?
            }
            None => {
                let mut statement = self.conn.prepare(&format!(
                    "SELECT {THREAD_COLUMNS} FROM crew_threads WHERE goal_id = ?1 {order} ?2"
                ))?;
                statement
                    .query_map(params![goal, limit], thread_from_row)?
                    .collect::<Result<_, _>>()?
            }
        };
        Ok(threads)
    }

    /// The goal's threads in a state, oldest change first.
    pub fn crew_threads_in(
        &self,
        goal: &str,
        state: &str,
    ) -> Result<Vec<CrewThreadRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {THREAD_COLUMNS} FROM crew_threads WHERE goal_id = ?1 AND state = ?2 \
             ORDER BY updated_at, id"
        ))?;
        let threads = statement
            .query_map(params![goal, state], thread_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(threads)
    }

    /// Every thread that is with the lead or for the person, of every goal.
    pub fn crew_threads_waiting(&self) -> Result<Vec<CrewThreadRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {THREAD_COLUMNS} FROM crew_threads WHERE state = 'with_lead' \
             OR (is_for_you = 1 AND state IN ('open', 'with_lead')) ORDER BY updated_at, id"
        ))?;
        let threads = statement
            .query_map([], thread_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(threads)
    }

    /// Closes the goal's threads that are not decided or closed (an archived goal); how many.
    pub fn close_crew_threads(&mut self, goal: &str, at: Timestamp) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let closed = tx.execute(
            "UPDATE crew_threads SET state = 'closed', is_for_you = 0, can_wake = NULL, \
             updated_at = ?2 WHERE goal_id = ?1 AND state NOT IN ('decided', 'closed')",
            params![goal, millis(at)],
        )?;
        tx.execute(
            "UPDATE crew_posts SET due_at = NULL, due_left = NULL WHERE goal_id = ?1",
            [goal],
        )?;
        tx.commit()?;
        Ok(closed)
    }

    pub fn crew_post(&self, id: &str) -> Result<Option<CrewPostRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {POST_COLUMNS} FROM crew_posts WHERE id = ?1"),
                [id],
                post_from_row,
            )
            .optional()?)
    }

    /// A thread's posts, oldest first.
    pub fn crew_thread_posts(&self, thread: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where("thread_id = ?1 ORDER BY seq", [thread])
    }

    /// A task's posts since then, oldest first.
    pub fn crew_task_posts_since(
        &self,
        task: &str,
        since: Timestamp,
    ) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "author_task = ?1 AND created_at >= ?2 ORDER BY seq",
            params![task, millis(since)],
        )
    }

    /// The goal's posts since then, oldest first.
    pub fn crew_goal_posts_since(
        &self,
        goal: &str,
        since: Timestamp,
    ) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "goal_id = ?1 AND created_at >= ?2 ORDER BY seq",
            params![goal, millis(since)],
        )
    }

    /// The goal's posts whose words or paths have `words` in them, regardless of the case of
    /// ASCII letters; newest first.
    pub fn search_crew_posts(
        &self,
        goal: &str,
        words: &str,
        limit: u32,
    ) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "goal_id = ?1 AND kind <> 'claim' AND (instr(lower(text), lower(?2)) > 0 \
             OR instr(lower(paths), lower(?2)) > 0) ORDER BY seq DESC LIMIT ?3",
            params![goal, words, limit],
        )
    }

    /// The goal's claims, oldest first.
    pub fn crew_goal_claims(&self, goal: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where("goal_id = ?1 AND kind = 'claim' ORDER BY seq", [goal])
    }

    /// The goal's pinned decisions: the decisions in threads that stand decided, newest first.
    pub fn crew_goal_decisions(&self, goal: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "goal_id = ?1 AND kind = 'decision' AND thread_id IN \
             (SELECT id FROM crew_threads WHERE goal_id = ?1 AND state = 'decided') \
             ORDER BY seq DESC",
            [goal],
        )
    }

    /// Questions whose recipient's time runs, of every goal.
    pub fn crew_timed_questions(&self) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "kind = 'question' AND (due_at IS NOT NULL OR due_left IS NOT NULL) ORDER BY seq",
            [],
        )
    }

    pub fn set_crew_post_due(
        &mut self,
        post: &str,
        due_at: Option<Timestamp>,
        due_left: Option<i64>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_posts SET due_at = ?2, due_left = ?3 WHERE id = ?1",
            params![post, due_at.map(millis), due_left],
        )?;
        Ok(())
    }

    /// Stops the time of every question in the thread.
    pub fn end_crew_thread_dues(&mut self, thread: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_posts SET due_at = NULL, due_left = NULL WHERE thread_id = ?1",
            [thread],
        )?;
        Ok(())
    }

    /// Adds or changes how far a post got to one recipient.
    pub fn put_crew_delivery(&mut self, delivery: &CrewDeliveryRecord) -> Result<(), StoreError> {
        put_delivery(&self.conn, delivery)
    }

    /// Moves the recipient's deliveries of those posts that are in one of `from` to `to`; how
    /// many moved.
    pub fn move_crew_deliveries(
        &mut self,
        recipient: &str,
        posts: &[String],
        from: &[&str],
        to: &str,
        at: Timestamp,
    ) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let mut moved = 0;
        {
            let mut change = tx.prepare(
                "UPDATE crew_post_deliveries SET stage = ?3, changed_at = ?4 \
                 WHERE post_id = ?1 AND recipient = ?2 AND stage = ?5",
            )?;
            for post in posts {
                for stage in from {
                    moved += change.execute(params![post, recipient, to, millis(at), stage])?;
                }
            }
        }
        tx.commit()?;
        Ok(moved)
    }

    /// The deliveries of a thread's posts.
    pub fn crew_thread_deliveries(
        &self,
        thread: &str,
    ) -> Result<Vec<CrewDeliveryRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM crew_post_deliveries WHERE post_id IN \
             (SELECT id FROM crew_posts WHERE thread_id = ?1) ORDER BY post_id, recipient"
        ))?;
        let deliveries = statement
            .query_map([thread], delivery_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(deliveries)
    }

    /// What is still on its way to one recipient, oldest post first.
    pub fn crew_waiting_deliveries(
        &self,
        recipient: &str,
    ) -> Result<Vec<(CrewDeliveryRecord, CrewPostRecord)>, StoreError> {
        self.deliveries_where(
            &format!("deliveries.recipient = ?1 AND deliveries.stage IN {WAITING}"),
            [recipient],
        )
    }

    /// What is still on its way to anyone, oldest post first.
    pub fn crew_all_waiting_deliveries(
        &self,
    ) -> Result<Vec<(CrewDeliveryRecord, CrewPostRecord)>, StoreError> {
        self.deliveries_where(&format!("deliveries.stage IN {WAITING}"), [])
    }

    /// The deliveries to one recipient of the goal's posts of those kinds, oldest first, in
    /// any stage.
    pub fn crew_deliveries_to(
        &self,
        recipient: &str,
        goal: &str,
        kinds: &[&str],
    ) -> Result<Vec<(CrewDeliveryRecord, CrewPostRecord)>, StoreError> {
        let kinds = kinds
            .iter()
            .filter(|kind| kind.chars().all(|letter| letter.is_ascii_lowercase()))
            .map(|kind| format!("'{kind}'"))
            .collect::<Vec<_>>()
            .join(", ");
        self.deliveries_where(
            &format!(
                "deliveries.recipient = ?1 AND posts.goal_id = ?2 AND posts.kind IN ({kinds})"
            ),
            params![recipient, goal],
        )
    }

    /// Questions asked of the task that it has not answered, in threads that wait for an
    /// answer; oldest first.
    pub fn crew_owed_questions(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "kind = 'question' AND EXISTS (SELECT 1 FROM crew_post_deliveries AS deliveries \
             WHERE deliveries.post_id = crew_posts.id AND deliveries.recipient = ?1 \
             AND deliveries.stage <> 'withdrawn') AND thread_id IN (SELECT id FROM crew_threads \
             WHERE state IN ('open', 'with_lead')) AND NOT EXISTS (SELECT 1 FROM crew_posts AS \
             later WHERE later.thread_id = crew_posts.thread_id AND later.kind = 'answer' \
             AND later.author_task = ?1 AND later.seq > crew_posts.seq) ORDER BY seq",
            [task],
        )
    }

    /// The task's own questions that nobody answered yet, in threads that wait for one;
    /// oldest first.
    pub fn crew_asked_questions(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "kind = 'question' AND author_task = ?1 AND thread_id IN (SELECT id FROM \
             crew_threads WHERE state IN ('open', 'with_lead')) AND NOT EXISTS (SELECT 1 FROM \
             crew_posts AS later WHERE later.thread_id = crew_posts.thread_id \
             AND later.kind = 'answer' AND later.seq > crew_posts.seq) ORDER BY seq",
            [task],
        )
    }

    /// Warnings and Claude Manager's posts on their way to the task, oldest first.
    pub fn crew_unread_warnings(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "kind IN ('warning', 'system') AND EXISTS (SELECT 1 FROM crew_post_deliveries AS \
             deliveries WHERE deliveries.post_id = crew_posts.id AND deliveries.recipient = ?1 \
             AND deliveries.stage IN ('pending', 'delivered', 'later')) ORDER BY seq",
            [task],
        )
    }

    /// Says `key` in the goal once: whether it was not said before.
    pub fn mark_crew_board_once(
        &mut self,
        goal: &str,
        key: &str,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO crew_board_once (goal_id, key, at) VALUES (?1, ?2, ?3)",
            params![goal, key, millis(at)],
        )?;
        Ok(added > 0)
    }

    pub fn crew_board_hour(&self, goal: &str) -> Result<Option<CrewBoardHour>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT hour, turns, is_told FROM crew_board_hours WHERE goal_id = ?1",
                [goal],
                |row| {
                    Ok(CrewBoardHour {
                        hour: timestamp(row, "hour")?,
                        turns: row.get("turns")?,
                        is_told: row.get("is_told")?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_crew_board_hour(
        &mut self,
        goal: &str,
        hour: &CrewBoardHour,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_board_hours (goal_id, hour, turns, is_told) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(goal_id) DO UPDATE SET hour = excluded.hour, turns = excluded.turns, \
             is_told = excluded.is_told",
            params![goal, millis(hour.hour), hour.turns, hour.is_told],
        )?;
        Ok(())
    }

    fn posts_where(
        &self,
        condition: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<CrewPostRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {POST_COLUMNS} FROM crew_posts WHERE {condition}"
        ))?;
        let posts = statement
            .query_map(values, post_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(posts)
    }

    fn deliveries_where(
        &self,
        condition: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<(CrewDeliveryRecord, CrewPostRecord)>, StoreError> {
        let posts = POST_COLUMNS
            .split(", ")
            .map(|column| format!("posts.{column}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut statement = self.conn.prepare(&format!(
            "SELECT deliveries.post_id, deliveries.recipient, deliveries.recipient_name, \
             deliveries.stage, deliveries.changed_at, {posts} FROM crew_post_deliveries AS \
             deliveries JOIN crew_posts AS posts ON posts.id = deliveries.post_id \
             WHERE {condition} ORDER BY posts.seq, deliveries.recipient"
        ))?;
        let found = statement
            .query_map(values, |row| {
                Ok((delivery_from_row(row)?, post_from_row(row)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(found)
    }
}

fn save_thread(conn: &rusqlite::Connection, thread: &CrewThreadRecord) -> Result<(), StoreError> {
    conn.execute(
        &format!(
            "INSERT INTO crew_threads ({THREAD_COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT(id) DO UPDATE SET state = excluded.state, \
             passed_up = excluded.passed_up, is_for_you = excluded.is_for_you, \
             can_wake = excluded.can_wake, member_posts = excluded.member_posts, \
             updated_at = excluded.updated_at"
        ),
        params![
            thread.id,
            thread.goal,
            thread.kind,
            thread.state,
            thread.passed_up,
            thread.is_for_you,
            thread.can_wake,
            thread.member_posts,
            millis(thread.created_at),
            millis(thread.updated_at),
        ],
    )?;
    Ok(())
}

fn put_delivery(
    conn: &rusqlite::Connection,
    delivery: &CrewDeliveryRecord,
) -> Result<(), StoreError> {
    conn.execute(
        &format!(
            "INSERT INTO crew_post_deliveries ({DELIVERY_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(post_id, recipient) DO UPDATE SET stage = excluded.stage, \
             changed_at = excluded.changed_at"
        ),
        params![
            delivery.post,
            delivery.recipient,
            delivery.name,
            delivery.stage,
            millis(delivery.changed_at),
        ],
    )?;
    Ok(())
}

fn thread_from_row(row: &Row<'_>) -> rusqlite::Result<CrewThreadRecord> {
    Ok(CrewThreadRecord {
        id: row.get("id")?,
        goal: row.get("goal_id")?,
        kind: row.get("kind")?,
        state: row.get("state")?,
        passed_up: row.get("passed_up")?,
        is_for_you: row.get("is_for_you")?,
        can_wake: row.get("can_wake")?,
        member_posts: row.get("member_posts")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn post_from_row(row: &Row<'_>) -> rusqlite::Result<CrewPostRecord> {
    Ok(CrewPostRecord {
        seq: row.get("seq")?,
        id: row.get("id")?,
        thread: row.get("thread_id")?,
        goal: row.get("goal_id")?,
        kind: row.get("kind")?,
        author: row.get("author")?,
        author_task: row.get("author_task")?,
        author_member: row.get("author_member")?,
        author_name: row.get("author_name")?,
        is_to_all: row.get("is_to_all")?,
        paths: row.get("paths")?,
        text: row.get("text")?,
        fact: row.get("fact")?,
        due_at: optional_timestamp(row, "due_at")?,
        due_left: row.get("due_left")?,
        created_at: timestamp(row, "created_at")?,
    })
}

fn delivery_from_row(row: &Row<'_>) -> rusqlite::Result<CrewDeliveryRecord> {
    Ok(CrewDeliveryRecord {
        post: row.get("post_id")?,
        recipient: row.get("recipient")?,
        name: row.get("recipient_name")?,
        stage: row.get("stage")?,
        changed_at: timestamp(row, "changed_at")?,
    })
}

#[cfg(test)]
#[path = "crew_board_tests.rs"]
mod tests;
