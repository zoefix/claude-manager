//! The relay of a conversation with a simulated account's Codex. The daemon opens it as a session
//! of the account's Linux; no program starts, and the simulated service answers it (`official`).
//! `apps/desktop/guest/codex/relay.py` as the daemon sees it.

use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use cm_model::InstanceId;
use cm_proto::{ApiError, ExitStatus, Program};
use serde_json::{Value, json};

use super::official::Official;
use super::{FakeAccount, VERSION};
use crate::chat::codex::program::LOADER;
use crate::runtime::fake::{FakeRuntime, SessionEnds, lock};
use crate::runtime::{SessionInput, SessionOutput};

/// Whether `program` is such a relay.
pub(in crate::runtime::fake) fn is_relay(program: &Program) -> bool {
    let argv = match program {
        Program::Shell { argv } => argv.as_deref(),
        Program::Claude { .. } => None,
    };
    argv.and_then(<[String]>::last)
        .is_some_and(|last| last == LOADER)
}

impl FakeAccount {
    pub(in crate::runtime::fake) fn relay_conversation(&self, ends: SessionEnds) {
        let relay = Relay {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            given: BytesMut::new(),
        };
        tokio::spawn(relay.run(ends));
    }
}

struct Relay {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    /// What it was given of the next line.
    given: BytesMut,
}

/// What its session comes to do next.
enum Next {
    /// For it, or for the service.
    Lines(Vec<Bytes>),
    Tell(Value),
    /// The service ended.
    Closed,
    /// The daemon has no more use for it.
    Over,
}

impl Relay {
    async fn run(mut self, mut ends: SessionEnds) {
        let terminate = ends.terminate.clone();
        terminate.run_until_cancelled(self.carry(&mut ends)).await;
        let SessionEnds { output, ended, .. } = ends;
        drop(ended);
        let _ = output.send(SessionOutput::Exit(ExitStatus::Code(0))).await;
    }

    async fn carry(&mut self, ends: &mut SessionEnds) {
        // Its program and `init` come first, whatever else comes with them.
        let mut waiting = Vec::new();
        while waiting.len() < 2 {
            let Some(lines) = self.lines(ends).await else {
                return;
            };
            waiting.extend(lines);
        }
        let Some(mut joined) = self.with(Official::join) else {
            let failed = json!({
                "type": "failed", "reason": "no_server", "message": "ConnectionRefusedError",
            });
            let _ = write(ends, &failed).await;
            return;
        };
        let _leaves = Leaves {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            relay: joined.relay,
        };
        let ready = json!({ "type": "ready", "version": VERSION, "home": "/home/user/.codex" });
        let mut next = Next::Tell(ready);
        waiting.drain(..2);
        loop {
            match next {
                Next::Lines(lines) => waiting.extend(lines),
                Next::Tell(line) => {
                    if write(ends, &line).await.is_err() {
                        return;
                    }
                }
                Next::Closed => {
                    let _ = write(ends, &json!({ "type": "closed" })).await;
                    return;
                }
                Next::Over => return,
            }
            for line in waiting.drain(..) {
                if let Some(own) = self.take(joined.relay, &line)
                    && write(ends, &own).await.is_err()
                {
                    return;
                }
            }
            next = tokio::select! {
                biased;
                Some(line) = joined.lines.recv() => Next::Tell(line),
                () = joined.service.cancelled() => Next::Closed,
                lines = self.lines(ends) => lines.map_or(Next::Over, Next::Lines),
            };
        }
    }

    /// A line of the daemon's: an official message goes to the service, and of the relay's own
    /// only an image to keep is answered.
    fn take(&self, relay: u64, line: &[u8]) -> Option<Value> {
        let line: Value = serde_json::from_slice(line).ok()?;
        match line["type"].as_str() {
            None => {
                self.with(|official| official.hear(relay, &line));
                None
            }
            Some("store_image") => {
                let id = line["id"].as_str().unwrap_or_default();
                let path = format!("/home/user/.cache/cm/codex-images/{id}.png");
                Some(json!({ "type": "image_stored", "id": id, "path": path }))
            }
            Some(_) => None,
        }
    }

    /// The whole lines it is given next; `None` once nothing more comes.
    async fn lines(&mut self, ends: &mut SessionEnds) -> Option<Vec<Bytes>> {
        loop {
            match ends.input.recv().await? {
                SessionInput::Data(bytes) => {
                    self.given.extend_from_slice(&bytes);
                    let mut lines = Vec::new();
                    while let Some(end) = self.given.iter().position(|byte| *byte == b'\n') {
                        lines.push(self.given.split_to(end + 1).freeze());
                    }
                    if !lines.is_empty() {
                        return Some(lines);
                    }
                }
                SessionInput::Eof => return None,
                SessionInput::PasteImage { completed, .. } => {
                    let _ = completed.send(Err(ApiError::invalid_request("it has no terminal")));
                }
                SessionInput::Resize(_) | SessionInput::Signal(_) => {}
            }
        }
    }

    fn with<T>(&self, use_it: impl FnOnce(&mut Official) -> T) -> T {
        let mut codex = lock(&self.runtime.codex);
        use_it(&mut codex.entry(self.id).or_default().official)
    }
}

async fn write(ends: &SessionEnds, line: &Value) -> Result<(), ()> {
    let line = SessionOutput::Stdout(format!("{line}\n").into());
    ends.output.send(line).await.map_err(|_| ())
}

struct Leaves {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    relay: u64,
}

impl Drop for Leaves {
    fn drop(&mut self) {
        let mut codex = lock(&self.runtime.codex);
        let held = codex.entry(self.id).or_default();
        held.official.leave(self.relay);
    }
}
