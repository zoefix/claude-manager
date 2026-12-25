//! One conversation as read from its transcript, before the list places it: the same shape for
//! this computer's copies, for those Linux keeps and for those the account's Codex lists, so all
//! are placed alike, and a list Linux gave can be saved and served while it is stopped.

use std::collections::HashMap;

use cm_conversations::{MAX_CWD, MAX_TITLE, Transcript};
use cm_model::Provider;
use cm_store::CodexThreadRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::super::is_session;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Found {
    pub(super) session: String,
    /// Where it started, as the transcript says; empty until a neighbour tells.
    pub(super) cwd: String,
    pub(super) updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) created_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    #[serde(default)]
    pub(super) is_title_custom: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) prompt: Option<String>,
    #[serde(default)]
    pub(super) is_paste_only: bool,
    /// Only ever ran headless (`Transcript::is_headless`); lists saved before it was told say
    /// it did not.
    #[serde(default)]
    pub(super) is_headless: bool,
    /// Kept in this computer's library, where who started it is recorded.
    #[serde(skip)]
    pub(super) is_library: bool,
    /// Whom it is with. Those with Codex are never saved with a list Linux gave.
    #[serde(skip)]
    pub(super) provider: Provider,
}

impl From<CodexThreadRecord> for Found {
    fn from(thread: CodexThreadRecord) -> Self {
        let is_paste_only = thread.preview.as_deref() == Some("");
        Self {
            session: thread.thread,
            cwd: thread.cwd,
            updated_at: thread.updated_at,
            created_at: Some(thread.created_at),
            is_title_custom: thread.title.is_some(),
            title: thread.title,
            prompt: thread.preview.filter(|preview| !preview.is_empty()),
            is_paste_only,
            is_headless: thread.is_headless,
            is_library: false,
            provider: Provider::Codex,
        }
    }
}

impl Found {
    /// `None` for a transcript that is no conversation: nobody wrote in it, had Claude answer a
    /// command, or named it.
    pub(super) fn of(
        session: &str,
        transcript: &Transcript,
        updated_at: Timestamp,
        is_library: bool,
    ) -> Option<Self> {
        if !transcript.is_conversation() {
            return None;
        }
        let (title, is_title_custom) = transcript.titles.best();
        let prompt = transcript.prompt.as_ref();
        Some(Self {
            session: session.to_owned(),
            cwd: transcript.cwd.clone().unwrap_or_default(),
            updated_at,
            created_at: transcript
                .created_at
                .as_deref()
                .and_then(|at| at.parse().ok()),
            title: title.map(str::to_owned),
            is_title_custom,
            prompt: prompt.and_then(|prompt| prompt.title.clone()),
            is_paste_only: prompt.is_some_and(|prompt| prompt.is_paste_only),
            is_headless: transcript.is_headless(),
            is_library,
            provider: Provider::Claude,
        })
    }

    /// Whether what was read back from a saved list is one the list could have made.
    pub(super) fn is_valid(&self) -> bool {
        let is_short = |text: &Option<String>| {
            text.as_ref()
                .is_none_or(|text| text.chars().count() <= MAX_TITLE)
        };
        is_session(&self.session)
            && self.session == self.session.to_ascii_lowercase()
            && !self.cwd.is_empty()
            && self.cwd.len() <= MAX_CWD
            && is_short(&self.title)
            && is_short(&self.prompt)
    }
}

/// Gives a conversation whose transcript does not say where it started the folder the newest
/// one in the same project folder started in: Claude Code names a project folder after that
/// folder. Those left without one are dropped, since their folder's name cannot be read back
/// (`/a/b-c` and `/a/b/c` share one). `found` pairs each with its project folder, in any order:
/// the same conversations always fill alike.
pub(super) fn fill_unknown_folders(found: Vec<(String, Found)>) -> Vec<Found> {
    let mut known: HashMap<&str, &Found> = HashMap::new();
    for (folder, conversation) in &found {
        if conversation.cwd.is_empty() {
            continue;
        }
        let newest = known.entry(folder).or_insert(conversation);
        if is_newer(conversation, newest) {
            *newest = conversation;
        }
    }
    let known: HashMap<String, String> = known
        .into_iter()
        .map(|(folder, newest)| (folder.to_owned(), newest.cwd.clone()))
        .collect();
    found
        .into_iter()
        .filter_map(|(folder, mut conversation)| {
            if conversation.cwd.is_empty() {
                conversation.cwd = known.get(&folder)?.clone();
            }
            Some(conversation)
        })
        .collect()
}

/// The list's order: the newest first, then by id.
fn is_newer(first: &Found, second: &Found) -> bool {
    (first.updated_at, std::cmp::Reverse(&first.session))
        > (second.updated_at, std::cmp::Reverse(&second.session))
}

/// Unix milliseconds as a time; out of range is the epoch.
pub(super) fn from_millis(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap_or(Timestamp::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use cm_conversations::{Launch, PromptTitle, Titles};

    use super::*;

    const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

    fn transcript(cwd: Option<&str>) -> Transcript {
        Transcript {
            cwd: cwd.map(str::to_owned),
            created_at: Some("2026-11-17T08:00:00.000Z".into()),
            prompt: Some(PromptTitle {
                title: Some("Fix it".into()),
                is_paste_only: false,
            }),
            titles: Titles {
                custom: None,
                ai: Some("Fixing".into()),
                summary: None,
            },
            launch: Launch::Headless,
        }
    }

    #[test]
    fn a_conversation_takes_its_titles_and_times() {
        let found = Found::of(SESSION, &transcript(Some("/a")), from_millis(5), true).unwrap();
        assert_eq!(found.title.as_deref(), Some("Fixing"));
        assert!(!found.is_title_custom);
        assert_eq!(found.prompt.as_deref(), Some("Fix it"));
        assert_eq!(
            found.created_at,
            Some("2026-11-17T08:00:00Z".parse().unwrap())
        );
        assert_eq!(found.updated_at.as_millisecond(), 5);
        assert!(found.is_headless);
        assert!(found.is_valid());
        let interactive = Transcript {
            launch: Launch::Interactive,
            ..transcript(Some("/a"))
        };
        let found = Found::of(SESSION, &interactive, from_millis(5), true).unwrap();
        assert!(!found.is_headless);
        assert!(Found::of(SESSION, &Transcript::default(), from_millis(5), true).is_none());
    }

    #[test]
    fn one_with_codex_reads_as_codex_listed_it() {
        let thread = CodexThreadRecord {
            thread: SESSION.into(),
            cwd: "/a".into(),
            title: Some("Login page".into()),
            preview: Some("Fix it".into()),
            is_headless: true,
            is_archived: false,
            created_at: from_millis(5),
            updated_at: from_millis(9),
        };
        let found = Found::from(thread.clone());
        let read = Found::of(SESSION, &transcript(Some("/a")), from_millis(9), false).unwrap();
        let expected = Found {
            created_at: Some(from_millis(5)),
            title: Some("Login page".into()),
            is_title_custom: true,
            provider: Provider::Codex,
            ..read
        };
        assert_eq!(found, expected);
        assert!(found.is_valid());
        for (preview, is_paste_only) in [(None, false), (Some(String::new()), true)] {
            let unnamed = CodexThreadRecord {
                title: None,
                preview,
                ..thread.clone()
            };
            let found = Found::from(unnamed);
            let names = (found.title, found.is_title_custom, found.prompt);
            assert_eq!(names, (None, false, None));
            assert_eq!(found.is_paste_only, is_paste_only);
        }
    }

    #[test]
    fn a_neighbour_tells_where_a_conversation_started() {
        let known = Found::of(SESSION, &transcript(Some("/a")), from_millis(1), false).unwrap();
        let unknown = Found::of(SESSION, &transcript(None), from_millis(2), false).unwrap();
        let alone = unknown.clone();
        let filled = fill_unknown_folders(vec![
            ("-a".into(), unknown),
            ("-a".into(), known),
            ("-b".into(), alone),
        ]);
        assert_eq!(filled.len(), 2, "one with no neighbour is dropped");
        assert_eq!(filled[0].cwd, "/a");
    }

    #[test]
    fn the_newest_neighbour_tells_whatever_the_order() {
        const OTHER: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
        const TIED: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
        const UNKNOWN: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
        let older = Found::of(SESSION, &transcript(Some("/a-b")), from_millis(1), false).unwrap();
        let newer = Found::of(OTHER, &transcript(Some("/a/b")), from_millis(2), false).unwrap();
        let tied = Found::of(TIED, &transcript(Some("/a-b")), from_millis(2), false).unwrap();
        let unknown = Found::of(UNKNOWN, &transcript(None), from_millis(3), false).unwrap();
        let filled = |order: Vec<Found>| {
            let found = order.into_iter().map(|found| ("-a-b".to_owned(), found));
            let filled =
                fill_unknown_folders(found.chain([("-a-b".into(), unknown.clone())]).collect());
            filled.last().unwrap().cwd.clone()
        };
        assert_eq!(filled(vec![older.clone(), newer.clone()]), "/a/b");
        assert_eq!(filled(vec![newer.clone(), older.clone()]), "/a/b");
        // Equally new: the first by id, as the list orders them.
        assert_eq!(filled(vec![tied.clone(), newer.clone()]), "/a/b");
        assert_eq!(filled(vec![newer, tied]), "/a/b");
    }
}
