//! How far a call of a server the daemon answers itself is: `notifications/progress` for a
//! `tools/call` whose client asked to hear (`params._meta.progressToken`), and whether its answer
//! got out. A client may give up on a call that says nothing for a while (Claude Code does
//! after 30 minutes), so a call that asked to hear says it is alive at least once a minute.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// Longest a call that asked to hear goes without a word.
pub(super) const BEAT: Duration = Duration::from_secs(60);
/// How long a call says by itself that it is alive: one that runs longer is more likely stuck
/// than slow, and the client's own limit may end the wait then. Its own words still go.
pub(super) const BEATS_FOR: Duration = Duration::from_secs(2 * 60 * 60);
/// What a word of the call's own says, at most; the client shows it as it is.
const MAX_MESSAGE: usize = 200;
/// The longest token taken; a client's are its request ids.
const MAX_TOKEN: usize = 256;

/// What a call's task hands its connection to write.
pub(super) enum Out {
    Answer { call: Called, text: String },
    Progress { call: Called, text: String },
}

/// Which call: its request id, and how many calls the connection had before, so that nothing of
/// one reaches a later call with the same id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Called {
    pub(super) key: String,
    pub(super) serial: u64,
}

/// Where a call says how far it is, and learns whether its answer got out. Its clones may
/// outlive the call: once it is over, nothing they say is written.
#[derive(Clone)]
pub(crate) struct Progress {
    heard: Option<Arc<Heard>>,
    /// True once the answer is written; closed unwritten, it was lost.
    answered: watch::Receiver<bool>,
}

/// A call whose client asked to hear of it.
struct Heard {
    token: Value,
    call: Called,
    out: mpsc::Sender<Out>,
    said: Mutex<Said>,
}

struct Said {
    /// Notifications so far: each one's `progress` is one more, as the protocol asks.
    count: u64,
    last: Instant,
    message: Option<String>,
}

/// The token a `tools/call` asks to hear by, when it is one the protocol allows.
pub(super) fn token(params: &Value) -> Option<Value> {
    let token = params.get("_meta")?.get("progressToken")?;
    let is_token = match token {
        Value::String(text) => text.len() <= MAX_TOKEN,
        Value::Number(_) => true,
        _ => false,
    };
    is_token.then(|| token.clone())
}

impl Progress {
    pub(super) fn new(
        token: Option<Value>,
        call: Called,
        out: mpsc::Sender<Out>,
        answered: watch::Receiver<bool>,
    ) -> Self {
        let heard = token.map(|token| {
            Arc::new(Heard {
                token,
                call,
                out,
                said: Mutex::new(Said {
                    count: 0,
                    last: Instant::now(),
                    message: None,
                }),
            })
        });
        Self { heard, answered }
    }

    /// A call nobody hears of, whose answer goes straight to who called.
    pub(crate) fn none() -> Self {
        let (_, answered) = watch::channel(true);
        Self {
            heard: None,
            answered,
        }
    }

    /// Tells the client how far the call is, when it asked to hear.
    pub(crate) fn tell(&self, message: &str) {
        if let Some(heard) = &self.heard {
            let message: String = message.chars().take(MAX_MESSAGE).collect();
            heard.send(&mut heard.said(), Some(message));
        }
    }

    /// Whether the call's answer got out, once it is written or cannot be any more: false when
    /// the call was cancelled, its connection ended or writing failed.
    pub(crate) async fn answered(&self) -> bool {
        let mut answered = self.answered.clone();
        answered.wait_for(|is_written| *is_written).await.is_ok()
    }

    /// Says the call is alive whenever it said nothing for [`BEAT`], for [`BEATS_FOR`]; never
    /// ends.
    pub(super) async fn beat(&self) -> std::convert::Infallible {
        if let Some(heard) = &self.heard {
            let until = Instant::now() + BEATS_FOR;
            loop {
                let due = heard.said().last + BEAT;
                if due > until {
                    break;
                }
                tokio::time::sleep_until(due).await;
                let mut said = heard.said();
                if said.last + BEAT <= Instant::now() {
                    let message = said.message.clone();
                    heard.send(&mut said, message);
                }
            }
        }
        std::future::pending().await
    }
}

impl Heard {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Held while it is queued, so that what is queued counts up.
    fn send(&self, said: &mut Said, message: Option<String>) {
        said.count += 1;
        said.last = Instant::now();
        let mut params = json!({"progressToken": self.token, "progress": said.count});
        if let Some(message) = &message {
            params["message"] = json!(message);
        }
        said.message = message;
        let text = json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": params});
        // A full queue loses a word, never an answer.
        let _ = self.out.try_send(Out::Progress {
            call: self.call.clone(),
            text: text.to_string(),
        });
    }
}

/// A [`Progress`] whose words and answer a test reads and settles.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) struct Listener {
        outs: mpsc::Receiver<Out>,
        answered: watch::Sender<bool>,
    }

    pub(crate) fn progress() -> (Progress, Listener) {
        let (out, outs) = mpsc::channel(64);
        let (answered, written) = watch::channel(false);
        let call = Called {
            key: "1".into(),
            serial: 0,
        };
        let progress = Progress::new(Some(json!("token")), call, out, written);
        (progress, Listener { outs, answered })
    }

    impl Listener {
        /// The messages told since last asked, in order.
        pub(crate) fn told(&mut self) -> Vec<String> {
            let mut told = Vec::new();
            while let Ok(out) = self.outs.try_recv() {
                if let Out::Progress { text, .. } = out {
                    let sent: Value = serde_json::from_str(&text).unwrap_or_default();
                    told.push(
                        sent["params"]["message"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    );
                }
            }
            told
        }

        /// The call's answer got out, or was lost.
        pub(crate) fn settle(self, is_written: bool) {
            if is_written {
                self.answered.send_replace(true);
            }
        }
    }
}
