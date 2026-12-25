//! What the app keeps about an account's conversations beside Claude Code's own files: a title
//! the person gave one and whether it is pinned. Claude Code's transcripts are never touched for
//! either; a row is keyed by the session id the CLI gave the conversation.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp};
use crate::error::StoreError;

/// More labels than one account's list could ever show; past it nothing new is labelled.
pub const MAX_CONVERSATION_LABELS: usize = 2000;

/// One conversation's title and pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLabelRecord {
    pub session: String,
    /// The person's own title; `None` leaves the automatic one.
    pub title: Option<String>,
    /// When it was pinned; pinned conversations are listed in that order.
    pub pinned_at: Option<Timestamp>,
}

impl Store {
    /// The account's labels: pinned ones first, in the order they were pinned, then the rest.
    pub fn conversation_labels(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<ConversationLabelRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id, title, pinned_at FROM conversation_labels WHERE instance_id = ?1 \
             ORDER BY pinned_at IS NULL, pinned_at, session_id",
        )?;
        let labels = statement
            .query_map([instance.to_string()], label_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(labels)
    }

    /// Gives the conversation the person's own title, or with `None` takes it away.
    pub fn set_conversation_title(
        &mut self,
        instance: InstanceId,
        session: &str,
        title: Option<&str>,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let mut label = existing(&tx, instance, session)?;
        label.title = title.map(str::to_owned);
        save(&tx, instance, session, &label, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Pins or unpins the conversation. Pinning one already pinned keeps its place.
    pub fn set_conversation_pinned(
        &mut self,
        instance: InstanceId,
        session: &str,
        is_pinned: bool,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let mut label = existing(&tx, instance, session)?;
        label.pinned_at = match (is_pinned, label.pinned_at) {
            (true, Some(at)) => Some(at),
            (true, None) => Some(after_last_pin(&tx, instance, now)?),
            (false, _) => None,
        };
        save(&tx, instance, session, &label, now)?;
        tx.commit()?;
        Ok(())
    }

    /// The conversation that went by `former` goes by `session` from now on: its title and its
    /// pin go along, but for what `session` was given already. Whether it had any.
    pub fn carry_conversation_label(
        &mut self,
        instance: InstanceId,
        former: &str,
        session: &str,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let left = existing(&tx, instance, former)?;
        if left.title.is_none() && left.pinned_at.is_none() {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM conversation_labels WHERE instance_id = ?1 AND session_id = ?2",
            params![instance.to_string(), former],
        )?;
        let given = existing(&tx, instance, session)?;
        let label = ConversationLabelRecord {
            title: given.title.or(left.title),
            pinned_at: given.pinned_at.or(left.pinned_at),
            ..given
        };
        save(&tx, instance, session, &label, now)?;
        tx.commit()?;
        Ok(true)
    }

    /// Forgets the conversation's title and pin; whether there were any.
    pub fn forget_conversation(
        &mut self,
        instance: InstanceId,
        session: &str,
    ) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM conversation_labels WHERE instance_id = ?1 AND session_id = ?2",
            params![instance.to_string(), session],
        )?;
        self.forget_conversation_engines(session)?;
        Ok(removed > 0)
    }
}

/// Takes back the title the person gave the conversation, where that is `title` still. Whether
/// it was.
pub(crate) fn drop_title(
    tx: &Transaction<'_>,
    instance: InstanceId,
    session: &str,
    title: &str,
) -> Result<bool, StoreError> {
    let account = instance.to_string();
    let unpinned = tx.execute(
        "DELETE FROM conversation_labels WHERE instance_id = ?1 AND session_id = ?2 \
         AND title = ?3 AND pinned_at IS NULL",
        params![account, session, title],
    )?;
    let pinned = tx.execute(
        "UPDATE conversation_labels SET title = NULL WHERE instance_id = ?1 AND session_id = ?2 \
         AND title = ?3",
        params![account, session, title],
    )?;
    Ok(unpinned + pinned > 0)
}

/// Whether the person gave the conversation a title.
pub(crate) fn has_title(
    tx: &Transaction<'_>,
    instance: InstanceId,
    session: &str,
) -> Result<bool, StoreError> {
    let has_title = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM conversation_labels WHERE instance_id = ?1 \
         AND session_id = ?2 AND title IS NOT NULL)",
        params![instance.to_string(), session],
        |row| row.get(0),
    )?;
    Ok(has_title)
}

/// The conversation's label as stored, or an empty one; the account must exist.
fn existing(
    tx: &Transaction<'_>,
    instance: InstanceId,
    session: &str,
) -> Result<ConversationLabelRecord, StoreError> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
        [instance.to_string()],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(StoreError::NotFound {
            what: "account",
            id: instance.to_string(),
        });
    }
    let found = tx
        .query_row(
            "SELECT session_id, title, pinned_at FROM conversation_labels \
             WHERE instance_id = ?1 AND session_id = ?2",
            params![instance.to_string(), session],
            label_from_row,
        )
        .optional()?;
    Ok(found.unwrap_or_else(|| ConversationLabelRecord {
        session: session.to_owned(),
        title: None,
        pinned_at: None,
    }))
}

/// `now`, or just after the account's latest pin when the clock has not moved past it, so
/// that pins keep the order they were made in.
fn after_last_pin(
    tx: &Transaction<'_>,
    instance: InstanceId,
    now: Timestamp,
) -> Result<Timestamp, StoreError> {
    let last: Option<i64> = tx.query_row(
        "SELECT MAX(pinned_at) FROM conversation_labels WHERE instance_id = ?1",
        [instance.to_string()],
        |row| row.get(0),
    )?;
    let at = last.map_or(millis(now), |last| millis(now).max(last.saturating_add(1)));
    Timestamp::from_millisecond(at).map_err(|_| StoreError::Corrupt("pinned_at"))
}

/// Writes the label, or removes it when it holds nothing.
fn save(
    tx: &Transaction<'_>,
    instance: InstanceId,
    session: &str,
    label: &ConversationLabelRecord,
    now: Timestamp,
) -> Result<(), StoreError> {
    let account = instance.to_string();
    if label.title.is_none() && label.pinned_at.is_none() {
        tx.execute(
            "DELETE FROM conversation_labels WHERE instance_id = ?1 AND session_id = ?2",
            params![account, session],
        )?;
        return Ok(());
    }
    let is_new: bool = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM conversation_labels \
         WHERE instance_id = ?1 AND session_id = ?2)",
        params![account, session],
        |row| row.get(0),
    )?;
    if is_new {
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM conversation_labels WHERE instance_id = ?1",
            [&account],
            |row| row.get(0),
        )?;
        if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_CONVERSATION_LABELS {
            return Err(StoreError::ConversationLabelLimit);
        }
    }
    tx.execute(
        "INSERT INTO conversation_labels (instance_id, session_id, title, pinned_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (instance_id, session_id) DO UPDATE SET title = excluded.title, \
         pinned_at = excluded.pinned_at, updated_at = excluded.updated_at",
        params![
            account,
            session,
            label.title,
            label.pinned_at.map(millis),
            millis(now)
        ],
    )?;
    Ok(())
}

fn label_from_row(row: &Row<'_>) -> rusqlite::Result<ConversationLabelRecord> {
    Ok(ConversationLabelRecord {
        session: row.get("session_id")?,
        title: row.get("title")?,
        pinned_at: optional_timestamp(row, "pinned_at")?,
    })
}

#[cfg(test)]
#[path = "conversation_labels_tests.rs"]
mod tests;
