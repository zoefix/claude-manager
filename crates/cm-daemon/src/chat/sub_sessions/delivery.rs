//! Delivering what waits in an outbox (`outbox.rs`): only once the conversation is idle, nothing
//! waits in its queue, no card waits, and nothing is written in a window's box for it (as the
//! app keeps its draft in the host's record), so it never goes over the person's words, nor into
//! a turn under way; and a moment after it came to be so, which lets the person's own queue go
//! first when a turn ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_chat::codex::RELAYED_KEY;
use cm_chat_proto::ConversationState;
use serde_json::Value;
use tokio::time::Instant;

use super::model::Report;
use super::outbox::{self, Parcel};
use super::{SubSessions, Turn, exchanges, family};
use crate::chat::runners::RunnerStatus;
use crate::chat::service::{ChatService, Live};

const SETTLE: Duration = Duration::from_millis(700);
/// The message did not go in: try again later.
const RETRY: Duration = Duration::from_secs(4);
const LOOK: Duration = Duration::from_millis(250);
/// `<data>/sub_sessions`: what waits for each conversation, by its session.
const KEPT_FOLDER: &str = "sub_sessions";

/// What waits for one conversation, and how its delivery stands.
#[derive(Default)]
pub(super) struct Outbox {
    pub(super) parcels: Vec<Parcel>,
    /// The session they are kept under.
    kept_as: String,
    able_since: Option<Instant>,
    retry_at: Option<Instant>,
    is_going: bool,
}

/// Where outboxes are kept: beside the hosts' folders, by the session they wait for.
pub(super) fn kept_in(live: &Live) -> Option<PathBuf> {
    folder_beside(live.host.folder.parent()?)
}

/// The same, by the folder that has the hosts'.
pub(super) fn folder_beside(hosts: &Path) -> Option<PathBuf> {
    Some(hosts.parent()?.join(KEPT_FOLDER))
}

/// Changes what waits for `live`'s conversation, and keeps it under its session now. False, with
/// nothing to keep, when `apply` says so.
pub(super) fn change(
    rules: &SubSessions,
    live: &Live,
    apply: impl FnOnce(&mut Vec<Parcel>) -> bool,
) -> bool {
    change_in(rules, &rules.keep_in_turn(), live, apply)
}

fn change_in(
    rules: &SubSessions,
    _turn: &Turn<'_>,
    live: &Live,
    apply: impl FnOnce(&mut Vec<Parcel>) -> bool,
) -> bool {
    read_back(rules, live);
    let session = live.chat().session;
    let (parcels, before) = {
        let mut state = rules.lock();
        let outbox = state.outboxes.entry(live.host.id.clone()).or_default();
        if !apply(&mut outbox.parcels) {
            return false;
        }
        let before = std::mem::replace(&mut outbox.kept_as, session.clone());
        (outbox.parcels.clone(), before)
    };
    if let Some(folder) = kept_in(live) {
        outbox::save(&folder, &session, &parcels);
        // It goes with the conversation to another session, or to the id its server gave it.
        if before != session {
            outbox::save(&folder, &before, &[]);
        }
    }
    true
}

/// What waits for `live` is read back, the first time it is followed.
pub(super) fn load(rules: &SubSessions, live: &Live) {
    let _turn = rules.keep_in_turn();
    read_back(rules, live);
}

fn read_back(rules: &SubSessions, live: &Live) {
    if rules.lock().outboxes.contains_key(&live.host.id) {
        return;
    }
    let session = live.chat().session;
    let parcels = kept_in(live)
        .map(|folder| outbox::load(&folder, &session))
        .unwrap_or_default();
    let has_any = !parcels.is_empty();
    let outbox = Outbox {
        parcels,
        kept_as: session,
        ..Outbox::default()
    };
    rules.lock().outboxes.insert(live.host.id.clone(), outbox);
    if has_any {
        follow(rules);
    }
}

/// How many parcels wait for the conversation of `host`.
pub(super) fn waiting_for(rules: &SubSessions, host: &str) -> usize {
    rules
        .lock()
        .outboxes
        .get(host)
        .map_or(0, |outbox| outbox.parcels.len())
}

/// Hands `parcel` to `live`'s conversation, now if it can take it, else once it can. False when
/// too much waits there already.
pub(super) fn post(rules: &SubSessions, live: &Live, parcel: Parcel) -> bool {
    put(rules, &rules.keep_in_turn(), live, parcel)
}

/// The same within a change that goes on.
pub(super) fn put(rules: &SubSessions, turn: &Turn<'_>, live: &Live, parcel: Parcel) -> bool {
    let has_room = change_in(rules, turn, live, |parcels| outbox::put(parcels, parcel));
    if has_room {
        follow(rules);
    }
    has_room
}

/// Whether a report of sub-session `id` still waits for `live`'s conversation.
pub(super) fn has_report_of(rules: &SubSessions, live: &Live, id: &str) -> bool {
    let state = rules.lock();
    let outbox = state.outboxes.get(&live.host.id);
    let is_it = |parcel: &Parcel| matches!(parcel, Parcel::Report { report } if report.id == id);
    outbox.is_some_and(|outbox| outbox.parcels.iter().any(is_it))
}

/// A sub-session's report for the conversation it was started from, while the service runs it.
pub(super) fn post_to_parent(
    rules: &SubSessions,
    child: &Live,
    status: &RunnerStatus,
    mut report: Report,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let Some(parent) = family::parent_of(&service, child, status) else {
        tracing::info!(host = %child.host.id, "a sub-session's report found no parent to go to");
        return;
    };
    let is_kept = if exchanges::is_between(&parent, child) {
        report.agent = Some(child.host.provider);
        exchanges::report(rules, &parent, child, status, report)
    } else {
        post(rules, &parent, Parcel::Report { report })
    };
    if !is_kept {
        tracing::warn!(host = %parent.host.id, "too much waits for a conversation: a sub-session's report was dropped");
    }
}

/// Whether the conversation can take a message from the daemon now.
pub(super) async fn can_take(rules: &SubSessions, live: &Live) -> bool {
    let is_ready = {
        let status = live.runner.status();
        let status = status.borrow();
        status.is_linked
            && status.ended.is_none()
            && status.agent_state() == ConversationState::Idle
            && !status.agent_waits()
            && !status.is_compacting
    };
    let record = live.host.lock().record.0.clone();
    if !is_ready || rules.has_waiting_card(&live.host.id) || is_writing(&record) {
        return false;
    }
    live.runner
        .waiting()
        .await
        .is_ok_and(|waiting| waiting.is_empty())
}

/// Whether a window of the app has something in its box for the conversation (words, images or
/// files), or is going back in it, as the app keeps them in the host's record (`chat.draft`,
/// `chat.hasAttachments`, `chat.rewind`).
pub(super) fn is_writing(record: &Value) -> bool {
    let draft = record.pointer("/chat/draft").and_then(Value::as_str);
    let has_attachments = record.pointer("/chat/hasAttachments") == Some(&Value::Bool(true));
    let rewind = record.pointer("/chat/rewind");
    draft.is_some_and(|draft| !draft.trim().is_empty())
        || has_attachments
        || rewind.is_some_and(|rewind| !rewind.is_null())
}

/// Looks over every outbox until the service is gone, once something waits in one.
fn follow(rules: &SubSessions) {
    if rules.is_delivering.swap(true, Ordering::SeqCst) {
        return;
    }
    let service = rules.service.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(LOOK);
        loop {
            tick.tick().await;
            let Some(service) = service.upgrade() else {
                return;
            };
            look_over(&service).await;
        }
    });
}

async fn look_over(service: &Arc<ChatService>) {
    let rules = &service.sub_sessions;
    let hosts: Vec<String> = rules
        .lock()
        .outboxes
        .iter()
        .filter(|(_, outbox)| !outbox.parcels.is_empty() && !outbox.is_going)
        .map(|(host, _)| host.clone())
        .collect();
    for host in hosts {
        let Some(live) = service
            .lives()
            .into_iter()
            .find(|live| live.host.id == host)
        else {
            continue;
        };
        let is_able = can_take(rules, &live).await;
        let now = Instant::now();
        let is_due = {
            let mut state = rules.lock();
            let Some(outbox) = state.outboxes.get_mut(&host) else {
                continue;
            };
            if !is_able {
                outbox.able_since = None;
                continue;
            }
            let since = *outbox.able_since.get_or_insert(now);
            let is_due = now.saturating_duration_since(since) >= SETTLE
                && outbox.retry_at.is_none_or(|at| now >= at);
            if is_due {
                outbox.is_going = true;
            }
            is_due
        };
        if is_due {
            deliver(service, &live).await;
        }
    }
}

async fn deliver(service: &Arc<ChatService>, live: &Live) {
    let rules = &service.sub_sessions;
    let host = live.host.id.clone();
    let sending = {
        let state = rules.lock();
        let outbox = state.outboxes.get(&host);
        outbox.and_then(|outbox| {
            let (text, count) = outbox::next_delivery(&outbox.parcels)?;
            Some((text, outbox.parcels[..count].to_vec()))
        })
    };
    let Some((text, sent)) = sending else {
        if let Some(outbox) = rules.lock().outboxes.get_mut(&host) {
            outbox.is_going = false;
        }
        return;
    };
    rules.expect_relayed(live, &text);
    let key = format!("{RELAYED_KEY}{}", uuid::Uuid::new_v4().simple());
    let is_sent = service.send_as_daemon(live, key, text).await.is_ok();
    if is_sent {
        // A newer report may have taken an older one's place while this one went in.
        change(rules, live, |parcels| {
            parcels.retain(|parcel| !sent.contains(parcel));
            true
        });
    }
    let mut state = rules.lock();
    if !is_sent {
        state.consent.drop_relayed(&host);
    }
    if let Some(outbox) = state.outboxes.get_mut(&host) {
        outbox.is_going = false;
        outbox.able_since = None;
        outbox.retry_at = (!is_sent).then(|| Instant::now() + RETRY);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::is_writing;

    #[test]
    fn words_images_files_or_going_back_in_the_box_hold_a_delivery_back() {
        let record = |chat: serde_json::Value| json!({"v": 1, "tab": {}, "chat": chat});
        assert!(!is_writing(&json!({"madeFor": "subSession"})));
        assert!(!is_writing(&record(
            json!({"v": 2, "draft": "  ", "rewind": null})
        )));
        assert!(is_writing(&record(json!({"v": 2, "draft": "and also"}))));
        assert!(is_writing(&record(
            json!({"v": 2, "draft": "", "hasAttachments": true})
        )));
        assert!(!is_writing(&record(
            json!({"v": 2, "draft": "", "hasAttachments": false})
        )));
        assert!(is_writing(&record(
            json!({"v": 2, "draft": "", "rewind": {"item": "u-1"}})
        )));
    }
}
