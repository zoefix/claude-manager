//! What reviews (`/review`) leave with an account's Codex: each has a conversation of its own,
//! with the code it read, that no list shows. Codex deletes those of its subagents with the one
//! they worked for, but not these. Its list does not say whose they are either: each does when it
//! is read by itself, also once the conversation it was asked for in is gone.

use cm_model::InstanceId;
use serde_json::{Value, json};

use super::link::{Link, Unanswered};
use super::reading::next_cursor;
use super::removal::{is_missing, of};

/// The most that Codex lists at once.
const PAGE: usize = 100;
/// Far more than anybody has, for a list that would not end.
const MAX_PAGES: usize = 100;

/// Those of one account, for all that is deleted at one time: read once, and only when the first
/// of that is gone.
pub(super) struct Reviews {
    account: InstanceId,
    known: Option<Vec<Review>>,
}

struct Review {
    id: String,
    /// The conversation it was asked for in.
    asked_in: String,
}

/// What went wrong, as far as a log may tell.
#[derive(Default)]
struct Trouble {
    count: usize,
    /// Codex's own, of the last.
    code: Option<i64>,
    /// It does not answer any more, and whatever else it is asked would wait as long again.
    is_silent: bool,
}

impl Reviews {
    pub(super) fn new(account: InstanceId) -> Self {
        Self {
            account,
            known: None,
        }
    }

    /// Deletes those asked for in `thread`, which is gone itself, and stays so whatever comes of
    /// this: one that cannot be read or deleted is left, as is one that does not say whose it is.
    pub(super) async fn delete_of(&mut self, link: &Link, thread: &str) {
        let mut trouble = Trouble::default();
        let known = match self.known.take() {
            Some(known) => known,
            None => read(link, &mut trouble).await,
        };
        let (its, mut others): (Vec<_>, Vec<_>) = known
            .into_iter()
            .partition(|review| review.asked_in == thread);
        for review in its {
            if trouble.is_silent {
                break;
            }
            if let Err(why) = link.ask("thread/delete", of(&review.id)).await
                && !is_missing(&why)
            {
                trouble.add(&why);
            }
        }
        if trouble.is_silent {
            others.clear();
        }
        self.known = Some(others);
        if trouble.count > 0 {
            tracing::warn!(
                instance = %self.account,
                failed = trouble.count,
                code = trouble.code,
                "what reviews left of a deleted conversation with Codex may still be there"
            );
        }
    }
}

impl Trouble {
    fn add(&mut self, why: &Unanswered) {
        self.count += 1;
        match why {
            Unanswered::Refused(error) => self.code = error["code"].as_i64(),
            Unanswered::Gone => self.is_silent = true,
        }
    }
}

/// Those that say whose they are.
async fn read(link: &Link, trouble: &mut Trouble) -> Vec<Review> {
    let mut reviews = Vec::new();
    for id in list(link, trouble).await {
        if trouble.is_silent {
            break;
        }
        match link.ask("thread/read", of(&id)).await {
            // Only looked at: taking it out would panic where the answer is no object.
            Ok(read) => {
                if let Some(asked_in) = read["thread"]["parentThreadId"].as_str() {
                    let asked_in = asked_in.to_owned();
                    reviews.push(Review { id, asked_in });
                }
            }
            Err(why) if is_missing(&why) => {}
            Err(why) => trouble.add(&why),
        }
    }
    reviews
}

/// The ids of all that Codex has. None is ever in its archive: one that is put there leaves its
/// reviews where they are.
async fn list(link: &Link, trouble: &mut Trouble) -> Vec<String> {
    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let page = match link.ask("thread/list", request(cursor.as_deref())).await {
            Ok(page) => page,
            Err(why) => {
                trouble.add(&why);
                break;
            }
        };
        let rows = page["data"].as_array().into_iter().flatten();
        ids.extend(rows.filter_map(|row| row["id"].as_str().map(str::to_owned)));
        cursor = next_cursor(&page).map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    ids
}

fn request(cursor: Option<&str>) -> Value {
    let mut asked = json!({
        "limit": PAGE,
        "sortKey": "created_at",
        // Else only those with the model provider that is set now.
        "modelProviders": [],
        "sourceKinds": ["subAgentReview"],
        // Else it goes through all of their files too.
        "useStateDbOnly": true,
    });
    if let Some(cursor) = cursor {
        asked["cursor"] = json!(cursor);
    }
    asked
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use bytes::Bytes;
    use tokio::sync::{broadcast, mpsc};
    use tokio::time::Instant;
    use tracing::subscriber::NoSubscriber;

    use super::*;
    use crate::mcp::{GuestPipe, ToGuest};

    const TALK: &str = "talk";
    const OTHER: &str = "other talk";

    type Asked = Arc<Mutex<Vec<(String, Value)>>>;

    /// A Codex that says to each request what `answer` does, and nothing where that is nothing;
    /// with what it was asked.
    async fn codex(
        answer: impl Fn(&str, &Value) -> Option<Result<Value, Value>> + Send + 'static,
    ) -> (Link, Asked) {
        let (input, mut inputs) = mpsc::channel(16);
        let (outputs, output) = mpsc::channel(16);
        let asked = Asked::default();
        let log = Arc::clone(&asked);
        tokio::spawn(async move {
            let ready = Bytes::from_static(b"{\"type\":\"ready\"}\n");
            outputs.send(ready).await.unwrap();
            while let Some(ToGuest::Data(line)) = inputs.recv().await {
                let request: Value = serde_json::from_slice(&line).unwrap();
                let method = request["method"].as_str().unwrap();
                let said = answer(method, &request["params"]);
                let known = (method.to_owned(), request["params"].clone());
                log.lock().unwrap().push(known);
                let line = match said {
                    Some(Ok(result)) => json!({ "id": request["id"], "result": result }),
                    Some(Err(error)) => json!({ "id": request["id"], "error": error }),
                    None => continue,
                };
                let _ = outputs.send(format!("{line}\n").into()).await;
            }
        });
        let link = Link::open(GuestPipe { input, output }, broadcast::channel(8).0).await;
        (link.unwrap(), asked)
    }

    /// What the log has.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn page(ids: &[&str], next: Option<&str>) -> Value {
        let rows: Vec<_> = ids
            .iter()
            .map(|id| json!({ "id": id, "parentThreadId": null }))
            .collect();
        json!({ "data": rows, "nextCursor": next })
    }

    fn asked_in(talk: Option<&str>) -> Value {
        json!({ "thread": { "parentThreadId": talk } })
    }

    fn broken() -> Value {
        json!({ "code": -32603, "message": "failed to read a secret plan" })
    }

    /// The ids that `method` was asked with, in turn.
    fn asked_with(asked: &Asked, method: &str) -> Vec<String> {
        let asked = asked.lock().unwrap();
        let of_it = asked.iter().filter(|(known, _)| known == method);
        of_it
            .map(|(_, params)| params["threadId"].as_str().unwrap_or("").to_owned())
            .collect()
    }

    #[tokio::test]
    async fn one_that_cannot_be_read_or_deleted_keeps_none_of_the_others() {
        let capture = Capture::default();
        let writer = capture.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        // Were this the only subscriber, a line that a test on another thread reaches first would
        // be taken to have no listener, from then on.
        let _second = tracing::Dispatch::new(NoSubscriber::new());
        let _guard = tracing::subscriber::set_default(subscriber);
        let (link, asked) = codex(|method, params| {
            let id = params["threadId"].as_str().unwrap_or_default();
            Some(match (method, id) {
                ("thread/list", _) => Ok(page(&["torn", "lost", "stuck", "one", "two"], None)),
                ("thread/read", "torn") | ("thread/delete", "stuck") => Err(broken()),
                ("thread/read", "lost") => Ok(asked_in(None)),
                ("thread/read", "two") => Ok(asked_in(Some(OTHER))),
                ("thread/read", _) => Ok(asked_in(Some(TALK))),
                _ => Ok(json!({})),
            })
        })
        .await;
        let mut reviews = Reviews::new(InstanceId::generate());
        reviews.delete_of(&link, TALK).await;
        assert_eq!(asked_with(&asked, "thread/delete"), ["stuck", "one"]);
        let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        assert!(logs.contains("failed=2 code=-32603"), "{logs}");
        for said in ["torn", "stuck", TALK, "secret"] {
            assert!(!logs.contains(said), "{logs}");
        }

        // Of what is known by now nothing is asked again.
        reviews.delete_of(&link, OTHER).await;
        assert_eq!(asked_with(&asked, "thread/delete"), ["stuck", "one", "two"]);
        assert_eq!(asked_with(&asked, "thread/list").len(), 1);
        assert_eq!(asked_with(&asked, "thread/read").len(), 5);
    }

    #[tokio::test]
    async fn what_a_broken_list_had_goes_all_the_same() {
        let (link, asked) = codex(|method, params| {
            Some(match (method, params["cursor"].as_str()) {
                ("thread/list", None) => Ok(page(&["one"], Some("next"))),
                ("thread/list", Some(_)) => Err(broken()),
                ("thread/read", _) => Ok(asked_in(Some(TALK))),
                _ => Ok(json!({})),
            })
        })
        .await;
        let mut reviews = Reviews::new(InstanceId::generate());
        reviews.delete_of(&link, TALK).await;
        assert_eq!(asked_with(&asked, "thread/list").len(), 2);
        assert_eq!(asked_with(&asked, "thread/delete"), ["one"]);
    }

    /// Whatever runs in the account's Linux may take the place of the official program there.
    #[tokio::test]
    async fn one_that_is_answered_with_anything_else_is_left() {
        let (link, asked) = codex(|method, params| {
            let id = params["threadId"].as_str().unwrap_or_default();
            Some(Ok(match (method, id) {
                ("thread/list", _) => page(&["word", "inner word", "one"], None),
                ("thread/read", "word") => json!("a word"),
                ("thread/read", "inner word") => json!({ "thread": "a word" }),
                ("thread/read", _) => asked_in(Some(TALK)),
                _ => json!({}),
            }))
        })
        .await;
        let mut reviews = Reviews::new(InstanceId::generate());
        reviews.delete_of(&link, TALK).await;
        assert_eq!(asked_with(&asked, "thread/delete"), ["one"]);
    }

    /// Each answer is waited for most of a minute, in which the account's list stands still.
    #[tokio::test(start_paused = true)]
    async fn a_codex_that_does_not_answer_is_asked_no_more() {
        for silent in ["thread/list", "thread/read", "thread/delete"] {
            let (link, asked) = codex(move |method, params| {
                let is_first = params["threadId"] == "one";
                match method {
                    _ if method == silent => None,
                    "thread/list" => Some(Ok(page(&["one", "two", "three"], None))),
                    "thread/read" if is_first => Some(Ok(asked_in(Some(TALK)))),
                    "thread/read" => Some(Ok(asked_in(Some(OTHER)))),
                    _ => Some(Ok(json!({}))),
                }
            })
            .await;
            let began = Instant::now();
            let mut reviews = Reviews::new(InstanceId::generate());
            reviews.delete_of(&link, TALK).await;
            reviews.delete_of(&link, OTHER).await;
            assert_eq!(asked_with(&asked, silent).len(), 1, "{silent}");
            assert!(began.elapsed() < Duration::from_secs(60), "{silent}");
        }
    }
}
