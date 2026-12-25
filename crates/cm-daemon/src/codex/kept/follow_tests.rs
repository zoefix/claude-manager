use std::sync::Mutex;

use pretty_assertions::assert_eq;
use serde_json::json;

use super::super::tests::row;
use super::*;
use crate::codex::link::testing::{Asked, answering};

const FIRST: &str = "01a2a5b0-1dad-7f70-a177-de70cc159190";
const SECOND: &str = "01a2a5b0-2222-7f70-a177-de70cc159190";
const THIRD: &str = "01a2a5b0-3333-7f70-a177-de70cc159190";

struct Given {
    _account: tempfile::TempDir,
    copies: Arc<Copies>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Given {
    /// What there is once `listed` were gone through, Codex giving `answer` for each of them,
    /// and somebody waiting for it as long as `is_wanted` says.
    async fn after(
        listed: Vec<Listed>,
        mut answer: impl FnMut(&str) -> Option<Result<Value, Value>> + Send + 'static,
        is_wanted: impl Fn(&Mutex<Vec<Asked>>) -> bool + Send + 'static,
    ) -> Self {
        let account = tempfile::tempdir().unwrap();
        let copies = Arc::new(Copies::new(account.path()));
        let (link, asked) = answering(move |method, params| {
            // Nothing else is asked for, and nothing opened.
            assert_eq!(method, "thread/turns/list");
            answer(params["threadId"].as_str().unwrap())
        })
        .await;
        let log = Arc::clone(&asked);
        let reader = Reader {
            copies: Arc::clone(&copies),
            link: Arc::new(link),
            runtime: Handle::current(),
            is_wanted: Box::new(move || is_wanted(&log)),
        };
        let through = tokio::task::spawn_blocking(move || reader.go_through(listed));
        through.await.unwrap();
        Self {
            _account: account,
            copies,
            asked,
        }
    }

    /// Those that were asked for, in the order that they were.
    fn asked_for(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        let threads = asked.iter().map(|(_, params)| &params["threadId"]);
        let mut threads: Vec<_> = threads.map(|id| id.as_str().unwrap().to_owned()).collect();
        threads.dedup();
        threads
    }

    fn is_kept(&self, thread: &str) -> bool {
        self.copies.bytes(thread) > 0
    }
}

/// The history of a conversation in which one thing was said.
fn history() -> Value {
    let turn = json!({
        "id": "01a2a5b1-0000-7000-8000-000000000001",
        "status": "completed",
        "items": [{ "type": "agentMessage", "id": "msg-1", "text": "done" }],
        "startedAt": 1_798_073_664,
        "completedAt": 1_798_073_668,
        "durationMs": 4000,
    });
    json!({ "data": [turn], "nextCursor": null })
}

#[tokio::test]
async fn the_last_spoken_in_comes_first_and_what_is_in_no_list_last() {
    let mut listed = [(FIRST, 9), (SECOND, 8), (THIRD, 7)].map(|(id, at)| row(id, at));
    listed[0].row.is_headless = true;
    let mut archived = row("01a2a5b0-4444-7f70-a177-de70cc159190", 10);
    archived.row.is_archived = true;
    let listed = [vec![archived], listed.to_vec()].concat();
    let given = Given::after(listed.clone(), |_| Some(Ok(history())), |_| true).await;
    assert_eq!(given.asked_for(), [SECOND, THIRD, FIRST]);
    let due = listed[1..].iter().filter(|one| given.copies.is_due(one));
    assert_eq!(due.count(), 0);
}

#[tokio::test]
async fn a_line_that_closes_ends_it() {
    let listed = [(FIRST, 9), (SECOND, 8), (THIRD, 7)].map(|(id, at)| row(id, at));
    let answer = |thread: &str| (thread != SECOND).then(|| Ok(history()));
    let given = Given::after(listed.to_vec(), answer, |_| true).await;
    assert_eq!(given.asked_for(), [FIRST, SECOND]);
    let is_due = listed.map(|one| given.copies.is_due(&one));
    // They are read once the line opens again.
    assert_eq!(is_due, [false, true, true]);
}

#[tokio::test]
async fn one_that_codex_does_not_give_keeps_none_from_the_others() {
    let listed = [(FIRST, 9), (SECOND, 8)].map(|(id, at)| row(id, at));
    let answer = |thread: &str| {
        Some(if thread == FIRST {
            Err(json!({ "code": -32600, "message": "thread not loaded" }))
        } else {
            Ok(history())
        })
    };
    let given = Given::after(listed.to_vec(), answer, |_| true).await;
    let is_kept = [FIRST, SECOND].map(|thread| given.is_kept(thread));
    assert_eq!(is_kept, [false, true]);
    // Nor is it asked for again before it changes.
    assert!(!given.copies.is_due(&listed[0]));
    assert!(given.copies.is_due(&row(FIRST, 10)));
}

#[tokio::test]
async fn it_begins_anew_once_they_are_listed_anew() {
    let listed = [(FIRST, 9), (SECOND, 8), (THIRD, 7)].map(|(id, at)| row(id, at));
    let until_one_was_read = |asked: &Mutex<Vec<Asked>>| asked.lock().unwrap().is_empty();
    let given = Given::after(listed.to_vec(), |_| Some(Ok(history())), until_one_was_read).await;
    assert_eq!(given.asked_for(), [FIRST]);
    let is_due = listed.map(|one| given.copies.is_due(&one));
    assert_eq!(is_due, [false, true, true]);
}
