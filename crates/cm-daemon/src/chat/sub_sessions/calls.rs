//! The calls of the tools the daemon itself gives a conversation with Codex
//! (`crate::mcp::builtin_sessions`): each goes by the rules a request of Claude's plugin goes by,
//! and is answered where it came from instead of over a bridge. One nobody waits for any more
//! takes its request back, and its card with it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_chat::wire::Decision;
use cm_proto::chat::desktop::{AppRequestKind, ChatAppRequest};
use serde_json::{Map, Value};
use tokio::sync::oneshot;

use super::SubSessions;
use super::agents::Agents;
use crate::chat::service::Live;

/// What the rules say to a call.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Answered {
    pub(crate) decision: Decision,
    /// What there is to tell the model, by the names the plugin reads it by.
    pub(crate) answers: Map<String, Value>,
    /// Why not, in words for the model.
    pub(crate) message: Option<String>,
    /// What came of a start, for its card (`SubSessionOutcome::label`).
    pub(crate) label: Option<String>,
}

type Waiting = HashMap<String, oneshot::Sender<Answered>>;

/// The calls of one conversation that wait for their answer, by the ids of their requests.
#[derive(Default)]
pub(crate) struct Calls(Mutex<Waiting>);

impl Calls {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        // Every change leaves the map whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None while a call of that id waits already.
    fn wait_for(&self, id: &str) -> Option<oneshot::Receiver<Answered>> {
        let mut waiting = self.lock();
        if waiting.contains_key(id) {
            return None;
        }
        let (answer, answered) = oneshot::channel();
        waiting.insert(id.to_owned(), answer);
        Some(answered)
    }

    pub(super) fn take(&self, id: &str) -> Option<oneshot::Sender<Answered>> {
        self.lock().remove(id)
    }
}

/// Takes a request back whose call is given up before it was answered.
struct GivenUp<'a> {
    rules: &'a SubSessions,
    live: &'a Arc<Live>,
    id: String,
    kind: AppRequestKind,
}

impl Drop for GivenUp<'_> {
    fn drop(&mut self) {
        if self.live.calls.take(&self.id).is_some() {
            let withdrawn = ChatAppRequest {
                id: std::mem::take(&mut self.id),
                kind: self.kind,
                input: None,
                is_withdrawn: true,
            };
            self.rules.request(self.live, withdrawn);
        }
    }
}

impl SubSessions {
    /// Puts a call of `live`'s to the rules and waits for what they say, as long as a card waits
    /// for the person. `id` is the item of its card, whatever it asks for; `input` is what the
    /// plugin would give. None when the same call came before, or the conversation went.
    pub(crate) async fn call(
        &self,
        live: &Arc<Live>,
        id: &str,
        kind: AppRequestKind,
        input: Option<Value>,
    ) -> Option<Answered> {
        let answered = live.calls.wait_for(id)?;
        let _given_up = GivenUp {
            rules: self,
            live,
            id: id.to_owned(),
            kind,
        };
        let request = ChatAppRequest {
            id: id.to_owned(),
            kind,
            input,
            is_withdrawn: false,
        };
        if !self.request(live, request) {
            return None;
        }
        tokio::select! {
            answered = answered => answered.ok(),
            () = live.runner.finished() => None,
        }
    }

    /// The agents of `live`'s account, for what its own tools say of them.
    pub(crate) async fn agents(&self, live: &Live) -> Option<Agents> {
        let service = self.service()?;
        let archive = &*service.surroundings.archive;
        Some(Agents::of(archive, live.host.instance, live.host.provider).await)
    }
}
