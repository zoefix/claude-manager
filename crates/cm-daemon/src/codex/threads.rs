//! Which conversations an account's Codex has, as it lists them itself, kept in the database: the
//! account's list is made from there (`crate::conversations`), so they are in it while Linux is
//! off too.
//!
//! All of them are read each time the account's line opens, for nothing was heard while it was
//! closed, and from then on the ones that Codex tells something of. What the official program
//! does by itself in a terminal, as `codex exec` and `codex archive` do, nobody tells: whoever
//! looks at the list has all of them read again now and then ([`is_old`]).

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use cm_conversations::{MAX_CWD, MAX_TITLE, is_uuid, one_line, prompt_title};
use cm_proto::MAX_INDEXED_CONVERSATIONS;
use cm_store::CodexThreadRecord;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::link::Link;
use super::reading::next_cursor;

/// The most that Codex lists at once, and that it can be asked for by their ids.
const PAGE: usize = 100;
/// A list shows no more.
const MAX_PAGES: usize = MAX_INDEXED_CONVERSATIONS.div_ceil(PAGE);
/// What Codex lists a conversation with that a message of pictures alone began.
const ONLY_PICTURES: &str = "[Image]";
/// Every kind but Codex's own helpers, which are part of the conversation they help.
const KINDS: [&str; 5] = ["cli", "vscode", "exec", "appServer", "unknown"];
/// How old what was read may be for whoever looks at the list: while the line is open, and while
/// it would be opened for that, which has Codex's service run for some minutes.
const AGE: Duration = Duration::from_secs(60);
const AGE_AT_REST: Duration = Duration::from_secs(10 * 60);

/// Which of the account's conversations to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Which {
    All,
    These(BTreeSet<String>),
}

impl Which {
    pub(super) fn one(thread: &str) -> Self {
        Self::These(BTreeSet::from([thread.to_owned()]))
    }

    /// More than Codex can be asked for at once are read with all the others.
    pub(super) fn these(threads: Vec<String>) -> Self {
        if threads.len() > PAGE {
            return Self::All;
        }
        Self::These(threads.into_iter().collect())
    }

    /// Of one reading that does for both.
    pub(super) fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::These(these), Self::These(others)) => {
                Self::these(these.union(&others).cloned().collect())
            }
            _ => Self::All,
        }
    }

    /// Those asked for by their ids; `None` for all.
    pub(super) fn ids(&self) -> Option<Vec<String>> {
        match self {
            Self::All => None,
            Self::These(these) => Some(these.iter().cloned().collect()),
        }
    }
}

/// Whether whoever looks at the list `now` has all of them read again, `read_at` being when they
/// last were.
pub(super) fn is_old(read_at: Option<Instant>, now: Instant, is_open: bool) -> bool {
    let age = if is_open { AGE } else { AGE_AT_REST };
    read_at.is_none_or(|at| now >= at + age)
}

/// The one that a notification of Codex's tells something of, which its row may show.
pub(super) fn told_of(news: &Value) -> Option<&str> {
    let params = &news["params"];
    let id = match news["method"].as_str()? {
        "thread/started" => &params["thread"]["id"],
        "thread/status/changed"
        | "thread/name/updated"
        | "thread/archived"
        | "thread/unarchived"
        | "thread/deleted" => &params["threadId"],
        _ => return None,
    };
    // One that is none would have Codex refuse the others asked for with it.
    id.as_str().filter(|id| is_uuid(id))
}

/// Conversations as Codex lists them.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) threads: HashMap<String, CodexThreadRecord>,
    /// When each last changed. That is later than when it was last spoken in once a turn has
    /// ended, or was taken back.
    pub(super) changed: HashMap<String, Timestamp>,
}

/// Those of `which` that Codex has, archived ones too; `None` when that could not be read whole.
pub(super) async fn read(link: &Link, which: &Which) -> Option<Found> {
    let mut found = Found::default();
    // One that is archived meanwhile comes twice, the second time as it is now.
    for is_archived in [false, true] {
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let asked = request(which, is_archived, cursor.as_deref());
            let page = link.ask("thread/list", asked).await.ok()?;
            for row in page["data"].as_array()? {
                let Some(thread) = thread(row, is_archived) else {
                    continue;
                };
                let changed = time(row, "updatedAt").map(|at| (thread.thread.clone(), at));
                found.changed.extend(changed);
                found.threads.insert(thread.thread.clone(), thread);
            }
            cursor = next_cursor(&page).map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
    }
    Some(found)
}

fn request(which: &Which, is_archived: bool, cursor: Option<&str>) -> Value {
    let mut asked = json!({
        "archived": is_archived,
        "limit": PAGE,
        // By when each was last spoken in, one spoken in meanwhile would be missed.
        "sortKey": "created_at",
        // Else only those with the model provider that is set now.
        "modelProviders": [],
        "sourceKinds": KINDS,
        // Else it goes through all of their files too, for seconds where there are thousands.
        "useStateDbOnly": true,
    });
    if let Some(ids) = which.ids() {
        asked["includedThreadIds"] = json!(ids);
    }
    if let Some(cursor) = cursor {
        asked["cursor"] = json!(cursor);
    }
    asked
}

/// `None` for one that is not the person's, or that cannot be read.
fn thread(row: &Value, is_archived: bool) -> Option<CodexThreadRecord> {
    let is_part_of_another = ["parentThreadId", "attachedToThreadId"]
        .iter()
        .any(|parent| !row[parent].is_null());
    if is_part_of_another || row["ephemeral"] == true {
        return None;
    }
    let text = |field: &str| row[field].as_str();
    let created_at = time(row, "createdAt")?;
    let first = prompt_title(first_words(text("preview").unwrap_or_default()));
    Some(CodexThreadRecord {
        thread: text("id").filter(|id| is_uuid(id))?.to_ascii_lowercase(),
        cwd: text("cwd")
            .filter(|cwd| !cwd.is_empty() && cwd.len() <= MAX_CWD)?
            .to_owned(),
        title: text("name")
            .map(|name| one_line(name, MAX_TITLE))
            .filter(|name| !name.is_empty()),
        preview: if first.is_paste_only {
            Some(String::new())
        } else {
            first.title
        },
        is_headless: text("source") == Some("exec"),
        is_archived,
        created_at,
        // `updatedAt` changes as one is brought back from the archive as well.
        updated_at: time(row, "recencyAt")
            .or_else(|| time(row, "updatedAt"))
            .unwrap_or(created_at),
    })
}

/// The words that began a conversation of which Codex gives this `preview`: none where it was
/// pictures alone, so that it goes by its folder, as one with Claude does.
pub(crate) fn first_words(preview: &str) -> &str {
    if preview.trim() == ONLY_PICTURES {
        ""
    } else {
        preview
    }
}

fn time(row: &Value, field: &str) -> Option<Timestamp> {
    Timestamp::from_second(row[field].as_i64()?).ok()
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
