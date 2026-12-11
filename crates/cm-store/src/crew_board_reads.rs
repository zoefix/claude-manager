//! Finding what the boards keep: threads, posts and deliveries.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::millis;
use crate::crew_board::{
    CrewDeliveryRecord, CrewPostRecord, CrewThreadRecord, DELIVERY_COLUMNS, POST_COLUMNS,
    THREAD_COLUMNS,
};
use crate::crew_board_rows::{delivery_from_row, post_from_row, thread_from_row};
use crate::error::StoreError;

/// The stages of a post still on its way.
const WAITING: &str = "('pending', 'delivered', 'later')";
/// A question nobody answered yet, of a thread that waits for one, from `crew_posts`.
const UNANSWERED: &str = "kind = 'question' AND thread_id IN (SELECT id FROM crew_threads \
    WHERE state IN ('open', 'with_lead'))";

impl Store {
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
        match before {
            Some((at, id)) => self.threads_where(
                &format!(
                    "goal_id = ?1 AND (updated_at < ?2 OR (updated_at = ?2 AND id < ?3)) \
                     {order} ?4"
                ),
                params![goal, millis(at), id, limit],
            ),
            None => self.threads_where(&format!("goal_id = ?1 {order} ?2"), params![goal, limit]),
        }
    }

    /// The goal's threads in a state, oldest change first.
    pub fn crew_threads_in(
        &self,
        goal: &str,
        state: &str,
    ) -> Result<Vec<CrewThreadRecord>, StoreError> {
        self.threads_where(
            "goal_id = ?1 AND state = ?2 ORDER BY updated_at, id",
            params![goal, state],
        )
    }

    /// The goal's threads that are with the lead or for the person, oldest change first.
    pub fn crew_threads_waiting(&self, goal: &str) -> Result<Vec<CrewThreadRecord>, StoreError> {
        self.threads_where(
            "goal_id = ?1 AND (state = 'with_lead' OR is_for_you = 1) \
             AND state IN ('open', 'answered', 'with_lead') ORDER BY updated_at, id",
            [goal],
        )
    }

    /// The same, newest change first, at most `limit`.
    pub fn crew_passed_threads(
        &self,
        goal: &str,
        limit: u32,
    ) -> Result<Vec<CrewThreadRecord>, StoreError> {
        self.threads_where(
            "goal_id = ?1 AND (state = 'with_lead' OR is_for_you = 1) \
             AND state IN ('open', 'answered', 'with_lead') \
             ORDER BY updated_at DESC, id DESC LIMIT ?2",
            params![goal, limit],
        )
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

    /// The goal's pinned decisions: the latest decision of each thread that stands decided,
    /// newest first.
    pub fn crew_goal_decisions(&self, goal: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "goal_id = ?1 AND kind = 'decision' AND thread_id IN \
             (SELECT id FROM crew_threads WHERE goal_id = ?1 AND state = 'decided') \
             AND seq = (SELECT MAX(later.seq) FROM crew_posts AS later \
               WHERE later.thread_id = crew_posts.thread_id AND later.kind = 'decision') \
             ORDER BY seq DESC",
            [goal],
        )
    }

    /// Questions whose recipient's time runs, of every goal.
    pub fn crew_timed_questions(&self) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            "kind = 'question' AND due_left IS NOT NULL ORDER BY seq",
            [],
        )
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

    /// Questions asked of the task that it has not answered, in threads that wait for an
    /// answer; oldest first.
    pub fn crew_owed_questions(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            &format!(
                "{UNANSWERED} AND EXISTS (SELECT 1 FROM crew_post_deliveries AS deliveries \
                 WHERE deliveries.post_id = crew_posts.id AND deliveries.recipient = ?1 \
                 AND deliveries.stage <> 'withdrawn') AND NOT EXISTS (SELECT 1 FROM crew_posts \
                 AS later WHERE later.thread_id = crew_posts.thread_id \
                 AND later.kind IN ('answer', 'decision') AND later.seq > crew_posts.seq) \
                 ORDER BY seq"
            ),
            [task],
        )
    }

    /// The task's own questions that nobody answered yet, in threads that wait for one;
    /// oldest first.
    pub fn crew_asked_questions(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            &format!(
                "{UNANSWERED} AND author_task = ?1 AND NOT EXISTS (SELECT 1 FROM crew_posts AS \
                 later WHERE later.thread_id = crew_posts.thread_id \
                 AND later.kind IN ('answer', 'decision') AND later.seq > crew_posts.seq) \
                 ORDER BY seq"
            ),
            [task],
        )
    }

    /// Warnings and Claude Manager's posts on their way to the task, oldest first.
    pub fn crew_unread_warnings(&self, task: &str) -> Result<Vec<CrewPostRecord>, StoreError> {
        self.posts_where(
            &format!(
                "kind IN ('warning', 'system') AND EXISTS (SELECT 1 FROM crew_post_deliveries \
                 AS deliveries WHERE deliveries.post_id = crew_posts.id \
                 AND deliveries.recipient = ?1 AND deliveries.stage IN {WAITING}) ORDER BY seq"
            ),
            [task],
        )
    }

    /// The tasks a member card was given, whatever became of them.
    pub fn crew_tasks_of_member(&self, member: &str) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM crew_tasks WHERE member_id = ?1 ORDER BY seq")?;
        let tasks = statement
            .query_map([member], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(tasks)
    }

    fn threads_where(
        &self,
        condition: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<CrewThreadRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {THREAD_COLUMNS} FROM crew_threads WHERE {condition}"
        ))?;
        let threads = statement
            .query_map(values, thread_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(threads)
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
