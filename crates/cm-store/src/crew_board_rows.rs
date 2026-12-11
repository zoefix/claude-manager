//! The board's rows as the store reads and writes them, and the hour's board turns.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::crew_board::{
    CrewBoardHour, CrewDeliveryRecord, CrewPostRecord, CrewThreadRecord, DELIVERY_COLUMNS,
};
use crate::error::StoreError;

impl Store {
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
             ON CONFLICT(goal_id) DO UPDATE SET \
             turns = CASE WHEN hour = excluded.hour THEN MAX(turns, excluded.turns) \
               ELSE excluded.turns END, \
             is_told = CASE WHEN hour = excluded.hour THEN MAX(is_told, excluded.is_told) \
               ELSE excluded.is_told END, \
             hour = excluded.hour",
            params![goal, millis(hour.hour), hour.turns, hour.is_told],
        )?;
        Ok(())
    }
}

pub(crate) fn move_deliveries(
    tx: &Transaction<'_>,
    recipient: &str,
    posts: &[String],
    from: &[&str],
    to: &str,
    at: Timestamp,
) -> Result<usize, StoreError> {
    let mut change = tx.prepare(
        "UPDATE crew_post_deliveries SET stage = ?3, changed_at = ?4 \
         WHERE post_id = ?1 AND recipient = ?2 AND stage = ?5",
    )?;
    let mut moved = 0;
    for post in posts {
        for stage in from {
            moved += change.execute(params![post, recipient, to, millis(at), stage])?;
        }
    }
    Ok(moved)
}

pub(crate) fn put_delivery(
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

pub(crate) fn thread_from_row(row: &Row<'_>) -> rusqlite::Result<CrewThreadRecord> {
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

pub(crate) fn post_from_row(row: &Row<'_>) -> rusqlite::Result<CrewPostRecord> {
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
        from_text: row.get("from_text")?,
    })
}

pub(crate) fn delivery_from_row(row: &Row<'_>) -> rusqlite::Result<CrewDeliveryRecord> {
    Ok(CrewDeliveryRecord {
        post: row.get("post_id")?,
        recipient: row.get("recipient")?,
        name: row.get("recipient_name")?,
        stage: row.get("stage")?,
        changed_at: timestamp(row, "changed_at")?,
    })
}
