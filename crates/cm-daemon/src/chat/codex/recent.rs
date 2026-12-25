//! The conversations with Codex of one folder, which the first page of a new one there offers to
//! go on with. Claude's bridge reads its folder's records for that; an account's Codex has one
//! list of all, which the daemon has read already (`crate::codex`).

use cm_chat::wire::{BridgeMessage, HistoryMessage, SessionSummary};
use cm_proto::ApiError;
use cm_proto::chat::Provider;
use cm_store::CodexThreadRecord;

use crate::chat::Live;
use crate::chat::service::ChatService;
use crate::chat::worktree_paths::guest_folder;

/// As many as Claude's bridge lists.
const MOST: usize = 200;

impl ChatService {
    /// Those that ran where `live` does, the last spoken in first, as the bridge would list them.
    pub(in crate::chat) async fn codex_sessions(
        &self,
        live: &Live,
    ) -> Result<BridgeMessage, ApiError> {
        let archive = &self.surroundings.archive;
        let threads = archive.codex_threads(live.host.instance).await?;
        Ok(BridgeMessage::History(in_folder(threads, &live.host.cwd)))
    }
}

/// Those of `threads` that ran in `folder` of this computer, in their order.
fn in_folder(threads: Vec<CodexThreadRecord>, folder: &str) -> HistoryMessage {
    let folder = guest_folder(folder);
    let mut sessions: Vec<_> = threads
        .into_iter()
        .filter(|thread| !thread.is_archived && folder.as_deref() == Some(thread.cwd.as_str()))
        .map(summary_of)
        .collect();
    let is_partial = sessions.len() > MOST;
    sessions.truncate(MOST);
    HistoryMessage::HistoryList {
        // Whoever asked goes by the answer of its own request.
        request_id: "recent".to_owned(),
        sessions,
        is_partial,
    }
}

fn summary_of(thread: CodexThreadRecord) -> SessionSummary {
    let prompt = thread.preview.unwrap_or_default();
    SessionSummary {
        id: thread.thread,
        title: thread.title.unwrap_or_else(|| prompt.clone()),
        prompt,
        updated_at: thread.updated_at.as_millisecond() as f64,
        is_headless: thread.is_headless,
        provider: Provider::Codex,
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::*;

    const FOLDER: &str = "/Users/me/app";

    fn thread(number: i64, cwd: &str) -> CodexThreadRecord {
        let at = Timestamp::from_millisecond(1_798_000_000_000 - number).unwrap();
        CodexThreadRecord {
            thread: format!("01a2a27a-e147-7863-b5d1-{number:012}"),
            cwd: cwd.to_owned(),
            title: None,
            preview: Some(format!("Fix page {number}")),
            is_headless: false,
            is_archived: false,
            created_at: at,
            updated_at: at,
        }
    }

    fn listed(threads: Vec<CodexThreadRecord>, folder: &str) -> Value {
        serde_json::to_value(in_folder(threads, folder)).unwrap()
    }

    fn ids(list: &Value) -> Vec<&str> {
        let sessions = list["sessions"].as_array().unwrap().iter();
        sessions.map(|one| one["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn they_read_as_the_bridges_and_say_whom_they_are_with() {
        let named = CodexThreadRecord {
            title: Some("The login page".to_owned()),
            is_headless: true,
            ..thread(1, FOLDER)
        };
        // Nothing but a pasted text began it.
        let pasted = CodexThreadRecord {
            preview: Some(String::new()),
            ..thread(3, FOLDER)
        };
        let expected = json!({
            "type": "history_list",
            "requestId": "recent",
            "sessions": [
                {
                    "id": "01a2a27a-e147-7863-b5d1-000000000001",
                    "title": "The login page",
                    "prompt": "Fix page 1",
                    "updatedAt": 1_797_999_999_999.0,
                    "isHeadless": true,
                    "provider": "codex",
                },
                {
                    "id": "01a2a27a-e147-7863-b5d1-000000000002",
                    "title": "Fix page 2",
                    "prompt": "Fix page 2",
                    "updatedAt": 1_797_999_999_998.0,
                    "provider": "codex",
                },
                {
                    "id": "01a2a27a-e147-7863-b5d1-000000000003",
                    "title": "",
                    "prompt": "",
                    "updatedAt": 1_797_999_999_997.0,
                    "provider": "codex",
                },
            ],
            "isPartial": false,
        });
        assert_eq!(
            listed(vec![named, thread(2, FOLDER), pasted], FOLDER),
            expected
        );
    }

    #[test]
    fn only_those_of_the_folder_itself_that_are_in_the_list() {
        let archived = CodexThreadRecord {
            is_archived: true,
            ..thread(5, FOLDER)
        };
        let threads = vec![
            thread(1, FOLDER),
            thread(2, "/Users/me/app/.claude/worktrees/fix-login"),
            thread(3, "/Users/me/application"),
            thread(4, "/Users/me"),
            archived,
        ];
        let first = "01a2a27a-e147-7863-b5d1-000000000001";
        assert_eq!(ids(&listed(threads, FOLDER)), [first]);
    }

    #[test]
    fn a_folder_of_windows_is_found_by_the_name_linux_has_for_it() {
        let threads = vec![
            thread(1, "/mnt/cm-host/c/Users/me/app"),
            thread(2, "/mnt/cm-host/d/Users/me/app"),
        ];
        let list = listed(threads.clone(), r"C:\Users\me\app");
        assert_eq!(ids(&list), ["01a2a27a-e147-7863-b5d1-000000000001"]);
        let nowhere = listed(threads, "app");
        assert!(ids(&nowhere).is_empty());
    }

    #[test]
    fn only_so_many_are_listed_and_it_says_that_there_are_more() {
        let all = i64::try_from(MOST).unwrap() + 1;
        let threads: Vec<_> = (1..=all).map(|number| thread(number, FOLDER)).collect();
        let list = listed(threads.clone(), FOLDER);
        assert_eq!(ids(&list).len(), MOST);
        assert_eq!(list["isPartial"], true);
        let list = listed(threads[..MOST].to_vec(), FOLDER);
        assert_eq!(list["isPartial"], false);
    }
}
