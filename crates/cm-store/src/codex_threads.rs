//! Each account's conversations with Codex, as its Codex last listed them: the account's lists are
//! made from these, so they are there while its Linux is off too, and asking Codex each time is
//! not needed.

use std::collections::{HashMap, HashSet};

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::conversation_labels::{drop_title, has_title};
use crate::convert::{millis, timestamp, to_millis};
use crate::error::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexThreadRecord {
    pub thread: String,
    pub cwd: String,
    /// The name it was given.
    pub title: Option<String>,
    /// How what was first said in it begins.
    pub preview: Option<String>,
    /// It ran as `codex exec` runs one, and nobody was ever seen to talk in it.
    pub is_headless: bool,
    /// Codex keeps it, and lists it no more.
    pub is_archived: bool,
    pub created_at: Timestamp,
    /// When it was last spoken in.
    pub updated_at: Timestamp,
}

/// What saving an account's conversations changed of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum CodexThreadsChange {
    #[default]
    Nothing,
    /// Only when some were last spoken in.
    Times,
    /// Which there are, or how they read.
    Rows,
    /// That, and the title the person gave one here: it was renamed elsewhere since.
    Titles,
}

const COLUMNS: &str =
    "thread_id, cwd, title, preview, is_headless, is_archived, created_at, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<CodexThreadRecord> {
    Ok(CodexThreadRecord {
        thread: row.get("thread_id")?,
        cwd: row.get("cwd")?,
        title: row.get("title")?,
        preview: row.get("preview")?,
        is_headless: row.get("is_headless")?,
        is_archived: row.get("is_archived")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

impl Store {
    /// All of the account's, archived ones too, the last spoken in first.
    pub fn codex_threads(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<CodexThreadRecord>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM codex_threads WHERE instance_id = ?1 \
             ORDER BY updated_at DESC, thread_id"
        ))?;
        let threads = statement
            .query_map([instance.to_string()], from_row)?
            .collect::<Result<_, _>>()?;
        Ok(threads)
    }

    /// One of the account's, an archived one too; `None` for one its Codex did not list.
    pub fn codex_thread(
        &self,
        instance: InstanceId,
        thread: &str,
    ) -> Result<Option<CodexThreadRecord>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM codex_threads WHERE instance_id = ?1 AND thread_id = ?2"
        ))?;
        let thread = statement
            .query_row(params![instance.to_string(), thread], from_row)
            .optional()?;
        Ok(thread)
    }

    /// Takes in `found`, which is all that Codex has of those in `asked` now, or of all the
    /// account's without: what it does not have is forgotten. One it lists again is not to be
    /// deleted any more, one that was not headless never is, and where it calls one by another
    /// name than the one that the person gave it here, theirs gives way. It takes no name back:
    /// one that is gone went with its own database, so it is told of the person's again, and any
    /// other stays here. Nothing for an account that is gone, or has no Codex any more.
    pub fn save_codex_threads(
        &mut self,
        instance: InstanceId,
        asked: Option<&[String]>,
        found: &[CodexThreadRecord],
    ) -> Result<CodexThreadsChange, StoreError> {
        let tx = self.conn.transaction()?;
        let has_codex: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM instances WHERE id = ?1 AND has_codex = 1)",
            [instance.to_string()],
            |row| row.get(0),
        )?;
        if !has_codex {
            return Ok(CodexThreadsChange::Nothing);
        }
        let mut known = known(&tx, instance)?;
        if let Some(asked) = asked {
            let asked: HashSet<&str> = asked
                .iter()
                .map(String::as_str)
                .chain(found.iter().map(|thread| thread.thread.as_str()))
                .collect();
            known.retain(|thread, _| asked.contains(thread.as_str()));
        }
        let mut change = CodexThreadsChange::Nothing;
        for thread in found {
            let before = known.remove(&thread.thread);
            let was_headless = before.as_ref().is_none_or(|before| before.is_headless);
            let mut now = CodexThreadRecord {
                is_headless: thread.is_headless && was_headless,
                created_at: to_millis(thread.created_at),
                updated_at: to_millis(thread.updated_at),
                ..thread.clone()
            };
            if let Some(title) = before.as_ref().and_then(|before| before.title.as_ref()) {
                match &now.title {
                    Some(name) if name == title => {}
                    Some(_) => {
                        if drop_title(&tx, instance, &now.thread, title)? {
                            change = CodexThreadsChange::Titles;
                        }
                    }
                    None => {
                        if !has_title(&tx, instance, &now.thread)? {
                            now.title = Some(title.clone());
                        }
                    }
                }
            }
            if before.as_ref() == Some(&now) {
                continue;
            }
            change = change.max(difference(before, &now));
            save(&tx, instance, &now)?;
        }
        for thread in known.into_keys() {
            change = change.max(CodexThreadsChange::Rows);
            tx.execute(
                "DELETE FROM codex_threads WHERE instance_id = ?1 AND thread_id = ?2",
                params![instance.to_string(), thread],
            )?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Those of the account's conversations that Codex does not call yet what the person calls
    /// them here, each with its title. It names none that is archived.
    pub fn codex_titles_to_tell(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT thread.thread_id, label.title FROM codex_threads AS thread \
             JOIN conversation_labels AS label \
             ON label.instance_id = thread.instance_id AND label.session_id = thread.thread_id \
             WHERE thread.instance_id = ?1 AND thread.is_archived = 0 \
             AND label.title IS NOT NULL AND label.title IS NOT thread.title \
             ORDER BY thread.thread_id",
        )?;
        let titles = statement
            .query_map([instance.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(titles)
    }

    /// Codex was told of `title`, which the person gave `thread`, and calls it `name` now. Theirs
    /// is written that way too, where it is `title` still, or Codex would be told each time.
    pub fn codex_thread_titled(
        &mut self,
        instance: InstanceId,
        thread: &str,
        title: &str,
        name: &str,
    ) -> Result<(), StoreError> {
        let account = instance.to_string();
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE codex_threads SET title = ?3 WHERE instance_id = ?1 AND thread_id = ?2",
            params![account, thread, name],
        )?;
        tx.execute(
            "UPDATE conversation_labels SET title = ?4 \
             WHERE instance_id = ?1 AND session_id = ?2 AND title = ?3",
            params![account, thread, title, name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Forgets one that Codex deleted; whether it was known.
    pub fn forget_codex_thread(
        &mut self,
        instance: InstanceId,
        thread: &str,
    ) -> Result<bool, StoreError> {
        let forgotten = self.conn.execute(
            "DELETE FROM codex_threads WHERE instance_id = ?1 AND thread_id = ?2",
            params![instance.to_string(), thread],
        )?;
        Ok(forgotten > 0)
    }

    /// The person deleted `thread`, and Codex only archived it: it is deleted once nothing keeps
    /// Codex from it. Whether it was known.
    pub fn want_codex_thread_deleted(
        &mut self,
        instance: InstanceId,
        thread: &str,
    ) -> Result<bool, StoreError> {
        let marked = self.conn.execute(
            "UPDATE codex_threads SET is_archived = 1, wants_delete = 1 \
             WHERE instance_id = ?1 AND thread_id = ?2",
            params![instance.to_string(), thread],
        )?;
        Ok(marked > 0)
    }

    /// The person wants `thread` back after all.
    pub fn keep_codex_thread(
        &mut self,
        instance: InstanceId,
        thread: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE codex_threads SET wants_delete = 0 WHERE instance_id = ?1 AND thread_id = ?2",
            params![instance.to_string(), thread],
        )?;
        Ok(())
    }

    /// Those of the account's that the person deleted and Codex still has.
    pub fn codex_threads_to_delete(&self, instance: InstanceId) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT thread_id FROM codex_threads WHERE instance_id = ?1 AND wants_delete = 1 \
             ORDER BY updated_at DESC, thread_id",
        )?;
        let threads = statement
            .query_map([instance.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(threads)
    }
}

fn known(
    tx: &Transaction<'_>,
    instance: InstanceId,
) -> Result<HashMap<String, CodexThreadRecord>, StoreError> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM codex_threads WHERE instance_id = ?1"
    ))?;
    let known = statement
        .query_map([instance.to_string()], |row| {
            let thread = from_row(row)?;
            Ok((thread.thread.clone(), thread))
        })?
        .collect::<Result<_, _>>()?;
    Ok(known)
}

fn difference(before: Option<CodexThreadRecord>, now: &CodexThreadRecord) -> CodexThreadsChange {
    let is_only_later = before.is_some_and(|before| {
        let at_the_same_time = CodexThreadRecord {
            updated_at: now.updated_at,
            ..before
        };
        at_the_same_time == *now
    });
    if is_only_later {
        CodexThreadsChange::Times
    } else {
        CodexThreadsChange::Rows
    }
}

fn save(
    tx: &Transaction<'_>,
    instance: InstanceId,
    thread: &CodexThreadRecord,
) -> Result<(), StoreError> {
    tx.prepare_cached(&format!(
        "INSERT INTO codex_threads (instance_id, {COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
         ON CONFLICT (instance_id, thread_id) DO UPDATE SET cwd = excluded.cwd, \
         title = excluded.title, preview = excluded.preview, \
         is_headless = excluded.is_headless, is_archived = excluded.is_archived, \
         wants_delete = min(wants_delete, excluded.is_archived), \
         created_at = excluded.created_at, updated_at = excluded.updated_at"
    ))?
    .execute(params![
        instance.to_string(),
        thread.thread,
        thread.cwd,
        thread.title,
        thread.preview,
        thread.is_headless,
        thread.is_archived,
        millis(thread.created_at),
        millis(thread.updated_at),
    ])?;
    Ok(())
}

#[cfg(test)]
#[path = "codex_threads_tests.rs"]
mod tests;
