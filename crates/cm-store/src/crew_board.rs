//! 協作討論板 (`docs/crew-board.md`): goals' threads and posts, and how far each post got to each
//! recipient. The words are the daemon's to check; these keep and find them. A thread is never
//! written whole from an earlier read: each write reads it again and changes only what it says.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Transaction, params};

use crate::Store;
use crate::convert::millis;
use crate::crew_board_rows::{move_deliveries, put_delivery, thread_from_row};
use crate::error::StoreError;

/// Posts one goal keeps, the newest; pinned decisions and open questions stay besides.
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
    /// A question to a task: the milliseconds of its recipient's working time left.
    pub due_left: Option<i64>,
    pub created_at: Timestamp,
    /// A member without MCP wrote it as a `CM-POST` line, read out of its text.
    pub from_text: bool,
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

/// How a thread's count of members' posts changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CrewMemberPosts {
    #[default]
    Keep,
    AddOne,
    Reset,
}

/// What a write changes of a thread, applied to the thread as it is then.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrewThreadChange {
    pub state: Option<String>,
    /// The state, passed-up reason, person mark and wake mark change only while the thread is in
    /// one of these; empty: whatever it is in.
    pub only_from: Vec<String>,
    pub passed_up: Option<Option<String>>,
    pub is_for_you: Option<bool>,
    pub can_wake: Option<Option<String>>,
    pub member_posts: CrewMemberPosts,
}

/// A post that was not kept: its `once` key was said before in the goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrewSaidBefore;

pub(crate) const THREAD_COLUMNS: &str = "id, goal_id, kind, state, passed_up, is_for_you, \
    can_wake, member_posts, created_at, updated_at";
pub(crate) const POST_COLUMNS: &str = "seq, id, thread_id, goal_id, kind, author, author_task, \
    author_member, author_name, is_to_all, paths, text, fact, due_at, due_left, created_at, \
    from_text";
pub(crate) const DELIVERY_COLUMNS: &str = "post_id, recipient, recipient_name, stage, changed_at";

impl Store {
    /// Keeps a post with its recipients, and changes its thread (`opened` is the thread when
    /// there is none yet), in one step; the goal lets go of its oldest posts past
    /// [`KEPT_CREW_POSTS`], never a pinned decision or an open question, and of threads left
    /// without posts. With `once`, nothing is kept when the goal said that key before.
    pub fn add_crew_post(
        &mut self,
        opened: &CrewThreadRecord,
        change: &CrewThreadChange,
        post: &CrewPostRecord,
        deliveries: &[CrewDeliveryRecord],
        once: Option<&str>,
    ) -> Result<Result<CrewThreadRecord, CrewSaidBefore>, StoreError> {
        let tx = self.conn.transaction()?;
        if let Some(key) = once {
            let added = tx.execute(
                "INSERT OR IGNORE INTO crew_board_once (goal_id, key, at) VALUES (?1, ?2, ?3)",
                params![post.goal, key, millis(post.created_at)],
            )?;
            if added == 0 {
                return Ok(Err(CrewSaidBefore));
            }
        }
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO crew_threads ({THREAD_COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                opened.id,
                opened.goal,
                opened.kind,
                opened.state,
                opened.passed_up,
                opened.is_for_you,
                opened.can_wake,
                0,
                millis(opened.created_at),
                millis(opened.updated_at),
            ],
        )?;
        let thread = change_thread(&tx, &opened.id, change, post.created_at)?.ok_or_else(|| {
            StoreError::NotFound {
                what: "board thread",
                id: opened.id.clone(),
            }
        })?;
        tx.execute(
            "INSERT INTO crew_posts (id, thread_id, goal_id, kind, author, author_task, \
             author_member, author_name, is_to_all, paths, text, fact, due_at, due_left, \
             created_at, from_text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, \
             ?13, ?14, ?15, ?16)",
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
                post.from_text,
            ],
        )?;
        for delivery in deliveries {
            put_delivery(&tx, delivery)?;
        }
        let kept = i64::try_from(KEPT_CREW_POSTS).unwrap_or(i64::MAX);
        tx.execute(
            "DELETE FROM crew_posts WHERE goal_id = ?1 \
             AND seq NOT IN (SELECT seq FROM crew_posts WHERE goal_id = ?1 \
               ORDER BY seq DESC LIMIT ?2) \
             AND NOT (kind = 'decision' AND thread_id IN (SELECT id FROM crew_threads \
               WHERE goal_id = ?1 AND state = 'decided')) \
             AND NOT (kind = 'question' AND thread_id IN (SELECT id FROM crew_threads \
               WHERE goal_id = ?1 AND state IN ('open', 'with_lead')))",
            params![post.goal, kept],
        )?;
        tx.execute(
            "DELETE FROM crew_threads WHERE goal_id = ?1 AND NOT EXISTS \
             (SELECT 1 FROM crew_posts WHERE crew_posts.thread_id = crew_threads.id)",
            [&post.goal],
        )?;
        tx.commit()?;
        Ok(Ok(thread))
    }

    /// Changes a thread as it is now; `None` when it is not there.
    pub fn change_crew_thread(
        &mut self,
        id: &str,
        change: &CrewThreadChange,
        at: Timestamp,
    ) -> Result<Option<CrewThreadRecord>, StoreError> {
        let tx = self.conn.transaction()?;
        let changed = change_thread(&tx, id, change, at)?;
        tx.commit()?;
        Ok(changed)
    }

    /// Closes the goal's threads that are not decided or closed (an archived goal), stops their
    /// questions' time and takes back what was on its way to anyone; the threads it closed.
    pub fn close_crew_threads(
        &mut self,
        goal: &str,
        at: Timestamp,
    ) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let closed: Vec<String> = {
            let mut statement = tx.prepare(
                "SELECT id FROM crew_threads WHERE goal_id = ?1 \
                 AND state NOT IN ('decided', 'closed') ORDER BY id",
            )?;
            statement
                .query_map([goal], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.execute(
            "UPDATE crew_threads SET state = 'closed', is_for_you = 0, can_wake = NULL, \
             updated_at = ?2 WHERE goal_id = ?1 AND state NOT IN ('decided', 'closed')",
            params![goal, millis(at)],
        )?;
        tx.execute(
            "UPDATE crew_posts SET due_at = NULL, due_left = NULL WHERE goal_id = ?1",
            [goal],
        )?;
        tx.execute(
            "UPDATE crew_post_deliveries SET stage = 'withdrawn', changed_at = ?2 \
             WHERE stage IN ('pending', 'delivered', 'later') \
             AND post_id IN (SELECT id FROM crew_posts WHERE goal_id = ?1)",
            params![goal, millis(at)],
        )?;
        tx.commit()?;
        Ok(closed)
    }

    pub fn set_crew_post_due(
        &mut self,
        post: &str,
        due_left: Option<i64>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE crew_posts SET due_at = NULL, due_left = ?2 WHERE id = ?1",
            params![post, due_left],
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
        let moved = move_deliveries(&tx, recipient, posts, from, to, at)?;
        tx.commit()?;
        Ok(moved)
    }

    /// Moves everyone's deliveries of the thread's posts that are in one of `from` to `to`,
    /// for `recipient` only when given; how many moved.
    pub fn move_crew_thread_deliveries(
        &mut self,
        thread: &str,
        recipient: &str,
        from: &[&str],
        to: &str,
        at: Timestamp,
    ) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let posts: Vec<String> = {
            let mut statement = tx.prepare("SELECT id FROM crew_posts WHERE thread_id = ?1")?;
            statement
                .query_map([thread], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        let moved = move_deliveries(&tx, recipient, &posts, from, to, at)?;
        tx.commit()?;
        Ok(moved)
    }
}

/// Reads the thread and changes what `change` says of it, from the state it is in now.
fn change_thread(
    tx: &Transaction<'_>,
    id: &str,
    change: &CrewThreadChange,
    at: Timestamp,
) -> Result<Option<CrewThreadRecord>, StoreError> {
    let Some(mut thread) = tx
        .query_row(
            &format!("SELECT {THREAD_COLUMNS} FROM crew_threads WHERE id = ?1"),
            [id],
            thread_from_row,
        )
        .optional()?
    else {
        return Ok(None);
    };
    let may_move = change.only_from.is_empty() || change.only_from.contains(&thread.state);
    if may_move {
        if let Some(state) = &change.state {
            thread.state.clone_from(state);
        }
        if let Some(passed_up) = &change.passed_up {
            thread.passed_up.clone_from(passed_up);
        }
        if let Some(is_for_you) = change.is_for_you {
            thread.is_for_you = is_for_you;
        }
        if let Some(can_wake) = &change.can_wake {
            thread.can_wake.clone_from(can_wake);
        }
    }
    match change.member_posts {
        CrewMemberPosts::Keep => {}
        CrewMemberPosts::AddOne => thread.member_posts = thread.member_posts.saturating_add(1),
        CrewMemberPosts::Reset if may_move => thread.member_posts = 0,
        CrewMemberPosts::Reset => {}
    }
    thread.updated_at = at;
    tx.execute(
        "UPDATE crew_threads SET state = ?2, passed_up = ?3, is_for_you = ?4, can_wake = ?5, \
         member_posts = ?6, updated_at = ?7 WHERE id = ?1",
        params![
            thread.id,
            thread.state,
            thread.passed_up,
            thread.is_for_you,
            thread.can_wake,
            thread.member_posts,
            millis(at),
        ],
    )?;
    Ok(Some(thread))
}

#[cfg(test)]
#[path = "crew_board_tests.rs"]
mod tests;
