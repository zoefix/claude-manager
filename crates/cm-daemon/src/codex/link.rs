//! One account's own relay to its Codex server while it is open: requests with their answers,
//! what the server tells by itself, and the pictures the relay reads. Its lines name who is signed
//! in and carry sign-in pages, so they are kept nowhere, and a log has at most what kind of thing
//! went wrong.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_chat::codex::hand_down_cuts;
use cm_proto::{ApiError, ErrorCode};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use tokio_util::task::AbortOnDropHandle;

use super::pictures::{self, Awaited, PictureOf};
use crate::mcp::{GuestPipe, ToGuest};
use crate::team::lines::Lines;

/// The relay itself waits 10 seconds for the server, then 30 for its first answer.
const OPEN_LIMIT: Duration = Duration::from_secs(45);
/// Of one answer: who is signed in may be asked of OpenAI first.
const ANSWER_LIMIT: Duration = Duration::from_secs(45);
/// A relay that takes nothing for so long is broken.
const WRITE_LIMIT: Duration = Duration::from_secs(10);
const REQUESTS_QUEUED: usize = 16;
/// JSON-RPC's code for a request this side does not know.
const UNKNOWN_METHOD: i64 = -32601;

/// The official notifications that come over an account's relay.
pub(super) type Heard = broadcast::Sender<Arc<Value>>;

/// Why a request came to nothing. Not `Debug`: the server's words may name somebody.
pub(super) enum Unanswered {
    /// The error the server answered with, as it is.
    Refused(Value),
    /// The relay ended, or no answer came in time.
    Gone,
}

struct Request {
    method: String,
    params: Value,
    answer: oneshot::Sender<Result<Value, Unanswered>>,
}

enum Ask {
    /// Of the server.
    Official(Request),
    /// Of the relay itself.
    Picture(PictureOf, pictures::Answer),
}

/// Dropping it ends the relay.
pub(super) struct Link {
    asks: mpsc::Sender<Ask>,
    pictures: Semaphore,
    is_over: watch::Receiver<bool>,
    _task: AbortOnDropHandle<()>,
}

impl Link {
    /// Over `pipe`, whose relay has just begun to run; `heard` gets what the server tells.
    pub(super) async fn open(mut pipe: GuestPipe, heard: Heard) -> Result<Self, ApiError> {
        let mut lines = Lines::default();
        let early = tokio::time::timeout(OPEN_LIMIT, greeted(&mut pipe, &mut lines))
            .await
            .map_err(|_| no_relay("it took too long"))??;
        let GuestPipe { input, output } = pipe;
        let (asks, mut asked) = mpsc::channel(REQUESTS_QUEUED);
        let (over, is_over) = watch::channel(false);
        let mut pump = Pump {
            input,
            heard,
            waiting: HashMap::new(),
            pictures: Awaited::default(),
            last_id: 0,
        };
        let task = tokio::spawn(async move {
            pump.run(output, lines, early, &mut asked).await;
            // Whoever waits for an answer hears of it after this, as the pump goes.
            over.send_replace(true);
        });
        Ok(Self {
            asks,
            pictures: Semaphore::new(pictures::AT_ONCE),
            is_over,
            _task: AbortOnDropHandle::new(task),
        })
    }

    /// The server's answer to one official request, whose parameters it wants even when there
    /// are none.
    pub(super) async fn ask(&self, method: &str, params: Value) -> Result<Value, Unanswered> {
        let (answer, answered) = oneshot::channel();
        let request = Request {
            method: method.to_owned(),
            params: if params.is_null() { json!({}) } else { params },
            answer,
        };
        in_time(self.put(Ask::Official(request), answered)).await?
    }

    /// A picture of an old message, in base64; nothing where the relay finds none.
    pub(super) async fn picture(&self, picture: PictureOf) -> Result<Option<String>, Unanswered> {
        in_time(async {
            let turn = self.pictures.acquire().await;
            let _turn = turn.map_err(|_| Unanswered::Gone)?;
            let (answer, answered) = oneshot::channel();
            self.put(Ask::Picture(picture, answer), answered).await
        })
        .await
    }

    async fn put<T>(&self, ask: Ask, answered: oneshot::Receiver<T>) -> Result<T, Unanswered> {
        let sent = self.asks.send(ask).await;
        sent.map_err(|_| Unanswered::Gone)?;
        answered.await.map_err(|_| Unanswered::Gone)
    }

    /// Once the relay ended by itself, as when the server did.
    pub(super) async fn over(&self) {
        let mut is_over = self.is_over.clone();
        // Without its sender it is over just as well.
        let _ = is_over.wait_for(|is_over| *is_over).await;
    }

    pub(super) fn is_over(&self) -> bool {
        *self.is_over.borrow()
    }
}

async fn in_time<T>(answer: impl Future<Output = Result<T, Unanswered>>) -> Result<T, Unanswered> {
    let answer = tokio::time::timeout(ANSWER_LIMIT, answer).await;
    answer.unwrap_or(Err(Unanswered::Gone))
}

/// What came with the relay's word that it is connected, or why it is not.
async fn greeted(pipe: &mut GuestPipe, lines: &mut Lines) -> Result<Vec<Value>, ApiError> {
    let mut early = None::<Vec<Value>>;
    while early.is_none() {
        let Some(chunk) = pipe.output.recv().await else {
            return Err(no_relay("the relay ended"));
        };
        let mut failure = None;
        lines.push(&chunk, |line| {
            let Some(message) = parsed(line) else {
                return;
            };
            if let Some(early) = &mut early {
                early.push(message);
                return;
            }
            match message["type"].as_str() {
                Some("ready") => early = Some(Vec::new()),
                Some("failed") => {
                    // One of the relay's own words, never what the server said.
                    let reason = message["reason"].as_str().unwrap_or("unknown");
                    failure.get_or_insert_with(|| no_relay(reason));
                }
                _ => {}
            }
        });
        if let Some(failure) = failure {
            return Err(failure);
        }
    }
    Ok(early.unwrap_or_default())
}

struct Pump {
    input: mpsc::Sender<ToGuest>,
    heard: Heard,
    waiting: HashMap<u64, oneshot::Sender<Result<Value, Unanswered>>>,
    pictures: Awaited,
    last_id: u64,
}

impl Pump {
    /// Until the relay ends, or nobody has the link any more.
    async fn run(
        &mut self,
        mut output: mpsc::Receiver<Bytes>,
        mut lines: Lines,
        early: Vec<Value>,
        asks: &mut mpsc::Receiver<Ask>,
    ) {
        for message in early {
            if self.take(message).await.is_break() {
                return;
            }
        }
        loop {
            let chunk = tokio::select! {
                ask = asks.recv() => {
                    let Some(ask) = ask else {
                        return;
                    };
                    if self.send(ask).await.is_break() {
                        return;
                    }
                    continue;
                }
                chunk = output.recv() => chunk,
            };
            let Some(chunk) = chunk else {
                return;
            };
            let mut messages = Vec::new();
            lines.push(&chunk, |line| messages.extend(parsed(line)));
            for message in messages {
                if self.take(message).await.is_break() {
                    return;
                }
            }
        }
    }

    async fn send(&mut self, ask: Ask) -> ControlFlow<()> {
        self.last_id += 1;
        let id = self.last_id;
        let message = match ask {
            Ask::Official(request) => {
                // Whoever gave up on an answer needs its place no more.
                self.waiting.retain(|_, answer| !answer.is_closed());
                self.waiting.insert(id, request.answer);
                json!({ "id": id, "method": request.method, "params": request.params })
            }
            Ask::Picture(picture, answer) => self.pictures.ask(id, &picture, answer),
        };
        self.write(&message).await
    }

    async fn write(&self, message: &Value) -> ControlFlow<()> {
        let line = ToGuest::Data(format!("{message}\n").into());
        match tokio::time::timeout(WRITE_LIMIT, self.input.send(line)).await {
            Ok(Ok(())) => ControlFlow::Continue(()),
            Ok(Err(_)) | Err(_) => ControlFlow::Break(()),
        }
    }

    async fn take(&mut self, mut message: Value) -> ControlFlow<()> {
        if let Some(kind) = message["type"].as_str() {
            // The relay's own words; what is left out of the rest matters to nobody here.
            if matches!(kind, "closed" | "failed") {
                return ControlFlow::Break(());
            }
            self.pictures.take(&message);
            return ControlFlow::Continue(());
        }
        let id = message.get("id").cloned();
        match (message.get("method").is_some(), id) {
            (true, None) => {
                let _ = self.heard.send(Arc::new(message));
            }
            // Asked for things only the app of another maker has.
            (true, Some(id)) => {
                let error = json!({ "code": UNKNOWN_METHOD, "message": "not supported" });
                let refusal = json!({ "id": id, "error": error });
                return self.write(&refusal).await;
            }
            (false, id) => {
                let id = id.as_ref().and_then(Value::as_u64);
                if let Some(answer) = id.and_then(|id| self.waiting.remove(&id)) {
                    // Each thing it cut says so itself.
                    hand_down_cuts(&mut message);
                    let _ = answer.send(match message.get_mut("error") {
                        Some(error) => Err(Unanswered::Refused(error.take())),
                        None => Ok(message["result"].take()),
                    });
                }
            }
        }
        ControlFlow::Continue(())
    }
}

fn parsed(line: &[u8]) -> Option<Value> {
    serde_json::from_slice(line).ok().filter(Value::is_object)
}

pub(super) fn no_relay(why: &str) -> ApiError {
    ApiError::new(
        ErrorCode::CodexServerFailed,
        "cannot reach the account's Codex service",
    )
    .with_param("detail", why)
}

/// A link whose server answers as a test says.
#[cfg(test)]
pub(super) mod testing {
    use std::sync::Mutex;

    use super::*;

    /// A request it got: its method and parameters.
    pub(in crate::codex) type Asked = (String, Value);

    /// Answers each method with the next answer listed for it, and says what it was asked.
    pub(in crate::codex) async fn scripted(
        mut answers: Vec<(&'static str, Result<Value, Value>)>,
    ) -> (Link, Arc<Mutex<Vec<Asked>>>) {
        answering(move |method, _| {
            let next = answers.iter().position(|(of, _)| *of == method);
            let next = next.unwrap_or_else(|| panic!("nobody expected {method}"));
            Some(answers.remove(next).1)
        })
        .await
    }

    /// Answers a method and its parameters as `answer` does, until that is nothing: the relay
    /// ends then. Says what it was asked.
    pub(in crate::codex) async fn answering(
        mut answer: impl FnMut(&str, &Value) -> Option<Result<Value, Value>> + Send + 'static,
    ) -> (Link, Arc<Mutex<Vec<Asked>>>) {
        let (input, mut inputs) = mpsc::channel(16);
        let (outputs, output) = mpsc::channel(16);
        let asked = Arc::<Mutex<Vec<Asked>>>::default();
        let log = Arc::clone(&asked);
        tokio::spawn(async move {
            let ready = Bytes::from_static(b"{\"type\":\"ready\"}\n");
            let _ = outputs.send(ready).await;
            while let Some(ToGuest::Data(line)) = inputs.recv().await {
                let request: Value = serde_json::from_slice(&line).unwrap();
                let method = request["method"].as_str().unwrap().to_owned();
                let params = request["params"].clone();
                let answered = answer(&method, &params);
                log.lock().unwrap().push((method, params));
                let mut line = json!({ "id": request["id"] });
                match answered {
                    Some(Ok(result)) => line["result"] = result,
                    Some(Err(error)) => line["error"] = error,
                    None => return,
                }
                let _ = outputs.send(format!("{line}\n").into()).await;
            }
        });
        let heard = broadcast::channel(8).0;
        let link = Link::open(GuestPipe { input, output }, heard).await;
        (link.unwrap(), asked)
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::TryRecvError;

    use super::*;

    /// The relay's side of a pipe, and the daemon's.
    struct Relay {
        output: mpsc::Sender<Bytes>,
        input: mpsc::Receiver<ToGuest>,
    }

    impl Relay {
        fn new() -> (Self, GuestPipe) {
            let (input, inputs) = mpsc::channel(16);
            let (outputs, output) = mpsc::channel(16);
            let relay = Self {
                output: outputs,
                input: inputs,
            };
            (relay, GuestPipe { input, output })
        }

        async fn say(&self, text: &str) {
            let bytes = Bytes::copy_from_slice(text.as_bytes());
            self.output.send(bytes).await.unwrap();
        }

        async fn hear(&mut self) -> Value {
            match self.input.recv().await {
                Some(ToGuest::Data(line)) => serde_json::from_slice(&line).unwrap(),
                other => panic!("expected a line, not {other:?}"),
            }
        }

        async fn linked(heard: &Heard) -> (Self, Link) {
            let (relay, pipe) = Self::new();
            let (opened, ()) = tokio::join!(
                Link::open(pipe, heard.clone()),
                relay.say("{\"type\":\"ready\",\"version\":\"0.180.0\"}\n")
            );
            (relay, opened.unwrap())
        }
    }

    fn heard() -> Heard {
        broadcast::channel(8).0
    }

    /// The picture, or nothing where there is none; an error where nobody said.
    async fn picture(link: &Link, index: u32) -> Result<Option<String>, ()> {
        let picture = PictureOf {
            thread: "a thread".to_owned(),
            reference: "a message".to_owned(),
            index,
        };
        link.picture(picture).await.map_err(|_| ())
    }

    /// The answer, or the server's words of refusal, or that nothing came.
    async fn ask(link: &Link, method: &str, params: Value) -> Result<Value, Option<String>> {
        link.ask(method, params).await.map_err(|error| match error {
            Unanswered::Refused(error) => error["message"].as_str().map(str::to_owned),
            Unanswered::Gone => None,
        })
    }

    #[tokio::test]
    async fn each_answer_finds_its_question() {
        let (mut relay, link) = Relay::linked(&heard()).await;
        let server = async {
            let first = relay.hear().await;
            let second = relay.hear().await;
            assert_eq!(
                (&first["method"], &first["params"]),
                (&json!("one"), &json!({}))
            );
            assert_eq!(second["params"], json!({ "at": 2 }));
            let refused = json!({ "id": second["id"], "error": { "code": 1, "message": "no" } });
            let answers = format!(
                "{refused}\n{}\n",
                json!({ "id": first["id"], "result": [1] })
            );
            // In pieces, as they may come.
            let (head, tail) = answers.split_at(9);
            relay.say(head).await;
            relay.say(tail).await;
        };
        let (first, second, ()) = tokio::join!(
            ask(&link, "one", Value::Null),
            ask(&link, "two", json!({ "at": 2 })),
            server
        );
        assert_eq!(first, Ok(json!([1])));
        assert_eq!(second, Err(Some("no".to_owned())));
        assert!(!link.is_over());
    }

    #[tokio::test]
    async fn pictures_come_beside_the_answers_a_few_at_a_time() {
        let (mut relay, link) = Relay::linked(&heard()).await;
        let server = async {
            let (mut pictures, mut requests) = (Vec::new(), Vec::new());
            for _ in 0..=pictures::AT_ONCE {
                let line = relay.hear().await;
                let is_picture = line["type"] == "read_image";
                let kind = if is_picture {
                    &mut pictures
                } else {
                    &mut requests
                };
                kind.push(line);
            }
            let indexes: Vec<_> = pictures.iter().map(|line| line["index"].as_u64()).collect();
            assert_eq!(indexes, [Some(0), Some(1), Some(2), Some(3)]);
            assert_eq!(requests.len(), 1);
            assert!(
                relay.input.try_recv().is_err(),
                "it has no room for a fifth"
            );

            let of = |at: usize| pictures[at]["requestId"].as_str().unwrap();
            let failed = json!({ "type": "history_failed", "requestId": of(0) });
            let piece = json!({ "type": "history_image_chunk", "requestId": of(1), "data": "AA" });
            let end = json!({ "type": "history_image_end", "requestId": of(1), "chunks": 1 });
            let answer = json!({ "id": requests[0]["id"], "result": 1 });
            relay
                .say(&format!("{piece}\n{answer}\n{failed}\n{end}\n"))
                .await;
            assert_eq!(relay.hear().await["index"], 4);
            relay.say("{\"type\":\"closed\"}\n").await;
        };
        let (first, second, third, fourth, fifth, answer, ()) = tokio::join!(
            picture(&link, 0),
            picture(&link, 1),
            picture(&link, 2),
            picture(&link, 3),
            picture(&link, 4),
            ask(&link, "one", Value::Null),
            server
        );
        assert_eq!((first, second), (Ok(None), Ok(Some("AA".to_owned()))));
        assert_eq!(answer, Ok(json!(1)));
        // The relay ended before it had said anything of these.
        assert_eq!((third, fourth, fifth), (Err(()), Err(()), Err(())));
    }

    #[tokio::test]
    async fn what_the_server_tells_is_heard_and_what_it_asks_is_refused() {
        let heard = heard();
        let mut news = heard.subscribe();
        let (mut relay, _link) = Relay::linked(&heard).await;
        relay
            .say("hello\n{\"type\":\"dropped\",\"bytes\":9}\n{\"method\":\"account/updated\",\"params\":{}}\n")
            .await;
        assert_eq!(news.recv().await.unwrap()["method"], "account/updated");
        relay
            .say("{\"id\":\"a\",\"method\":\"item/tool/call\"}\n")
            .await;
        let refusal = relay.hear().await;
        assert_eq!(
            (&refusal["id"], &refusal["error"]["code"]),
            (&json!("a"), &json!(UNKNOWN_METHOD))
        );
        assert_eq!(news.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[tokio::test]
    async fn what_comes_along_with_its_first_word_counts() {
        let heard = heard();
        let mut news = heard.subscribe();
        let (relay, pipe) = Relay::new();
        relay
            .say("{\"type\":\"ready\"}\n{\"method\":\"early\"}\n")
            .await;
        let _link = Link::open(pipe, heard).await.ok().unwrap();
        assert_eq!(news.recv().await.unwrap()["method"], "early");
    }

    #[tokio::test]
    async fn a_relay_that_cannot_connect_says_why() {
        let (relay, pipe) = Relay::new();
        let words = "{\"type\":\"failed\",\"reason\":\"no_server\",\"message\":\"SECRET\"}\n";
        let (opened, ()) = tokio::join!(Link::open(pipe, heard()), relay.say(words));
        let error = opened.err().unwrap();
        assert_eq!(error.code, ErrorCode::CodexServerFailed);
        assert_eq!(error.param("detail"), Some("no_server"));
        assert!(!format!("{error:?}").contains("SECRET"));

        let (relay, pipe) = Relay::new();
        drop(relay);
        let error = Link::open(pipe, heard()).await.err().unwrap();
        assert_eq!(error.param("detail"), Some("the relay ended"));
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_for_ever() {
        let (_relay, pipe) = Relay::new();
        let error = Link::open(pipe, heard()).await.err().unwrap();
        assert_eq!(error.param("detail"), Some("it took too long"));
        let (_relay, link) = Relay::linked(&heard()).await;
        assert_eq!(ask(&link, "one", Value::Null).await, Err(None));
        assert!(!link.is_over(), "the next question may be answered");
    }

    #[tokio::test]
    async fn its_end_is_the_end_of_every_wait() {
        for last in ["{\"type\":\"closed\"}\n", ""] {
            let (mut relay, link) = Relay::linked(&heard()).await;
            let ends = async {
                relay.hear().await;
                if last.is_empty() {
                    drop(relay);
                } else {
                    relay.say(last).await;
                    link.over().await;
                }
            };
            let (answer, ()) = tokio::join!(ask(&link, "one", Value::Null), ends);
            assert_eq!(answer, Err(None));
            link.over().await;
            assert!(link.is_over());
            assert_eq!(ask(&link, "two", Value::Null).await, Err(None));
        }
    }

    #[tokio::test]
    async fn letting_go_of_it_ends_the_relay() {
        let (mut relay, link) = Relay::linked(&heard()).await;
        drop(link);
        assert!(relay.input.recv().await.is_none());
        relay.output.closed().await;
    }
}
