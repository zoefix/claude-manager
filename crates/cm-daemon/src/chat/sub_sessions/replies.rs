//! What Claude asks of its sub-sessions with no card: the list of them, and a message for one.
//! Both are answered at once. (`switching.rs` has the third.)

use std::sync::Arc;
use std::time::Duration;

use cm_chat::wire::Decision;
use cm_chat_proto::{ChatEndReason, ConversationState, ModelChoice, SubSessionRefusal};
use cm_proto::chat::desktop::{AppRequestKind, ChatAppRequest};
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::agents::{Agents, own_limit_words, problem_words};
use super::answers::answer_bridge;
use super::exchanges::Fate;
use super::model::{Parent, SessionStatus, parent_message, parse_message};
use super::outbox::Parcel;
use super::switch_words::{NONE_OPEN, name_of, said};
use super::switching::run_with;
use super::{SubSessions, delivery, exchanges, family};
use crate::chat::runners::{RunnerStatus, RunsWith};
use crate::chat::service::{ChatService, Live};
use crate::chat::worktree_paths::guest_folder;

/// Messages one sub-session may be sent by its parent in a while, so two Claudes can't loop on.
const MAX_MESSAGES: usize = 10;
const MESSAGE_WINDOW: Duration = Duration::from_secs(10 * 60);
const MAX_LISTED: usize = 32;
/// The person was asked whether the two go on, and said no.
const STOPPED: &str = "The person chose to stop here, after the two of you went back and forth \
     many times: the message was not sent. Do not send it again: end your turn and say how \
     things stand. Once the person writes in either conversation, you can reach it again.";
/// What a goal's 駕駛員 and a task's member are told of these tools: their own do the same for them.
pub(super) const CREWS: &str = "This conversation belongs to a crew, which starts no sub-sessions \
     and has none to list or message. A pilot hands work out with the crew tools; a member does \
     its own task and reaches its pilot and teammates with the task tools.";

/// How a sub-session is doing, as `list_sessions` says it.
pub(super) fn status_of(status: &RunnerStatus) -> SessionStatus {
    match status.ended {
        Some(ChatEndReason::Failed) => return SessionStatus::Failed,
        Some(_) => return SessionStatus::Ended,
        None => {}
    }
    if super::start::waits_to_begin(status) {
        return SessionStatus::Waiting;
    }
    if !status.is_linked {
        return SessionStatus::Starting;
    }
    match status.agent_state() {
        ConversationState::Replying => SessionStatus::Working,
        ConversationState::NeedsApproval
        | ConversationState::NeedsAnswer
        | ConversationState::NeedsPlanReview => SessionStatus::Waiting,
        _ if status.agent_waits() => SessionStatus::Waiting,
        _ if status.status.is_unseen => SessionStatus::Unseen,
        _ => SessionStatus::Idle,
    }
}

pub(super) async fn allow(live: &Live, bridge: &str, answers: Map<String, Value>) {
    answer_bridge(live, bridge, Decision::Allow, answers, None, None).await;
}

pub(super) async fn deny(live: &Live, bridge: &str, message: &str) {
    answer_bridge(
        live,
        bridge,
        Decision::Deny,
        Map::new(),
        Some(message.to_owned()),
        None,
    )
    .await;
}

/// Whatever a crew's conversation asks of these rules, it hears at once that they are not for it.
pub(super) async fn refuse_crews(live: &Live, request: &ChatAppRequest) {
    let words = match request.kind {
        AppRequestKind::SessionModel => NONE_OPEN,
        _ => CREWS,
    };
    deny(live, &request.id, words).await;
}

/// What a conversation runs with, as Claude is told it.
fn put_runs_with(row: &mut Map<String, Value>, runs: &RunsWith) {
    let menu = &runs.controls.models;
    if let Some(model) = &runs.own.model {
        row.insert("model".to_owned(), name_of(model, menu).into());
    }
    if let Some(effort) = &runs.own.effort {
        row.insert("effort".to_owned(), effort.clone().into());
    }
    if let Some(switch) = &runs.switch {
        row.insert("switch".to_owned(), said(switch, None, menu).into());
    }
}

/// The conversation's model menu: what a switch may name, and the efforts each model takes.
fn menu_rows(runs: &RunsWith) -> Vec<Value> {
    let menu = &runs.controls.models;
    let row = |choice: &ModelChoice| {
        let mut row = Map::new();
        row.insert("id".to_owned(), choice.id.clone().into());
        row.insert("name".to_owned(), name_of(&choice.id, menu).into());
        if let Some(efforts) = &choice.efforts {
            row.insert("efforts".to_owned(), efforts.clone().into());
        }
        Value::Object(row)
    };
    menu.iter().map(row).collect()
}

/// The conversation's sub-sessions, what each runs with and what they may be switched to, how the
/// account's agents stand where it has several, and the group's notes folder when it is in a
/// group.
pub(super) async fn list(rules: &SubSessions, live: &Arc<Live>, bridge: &str) {
    let Some(service) = rules.service() else {
        return;
    };
    let mut children = family::children(&service, live);
    children.truncate(MAX_LISTED);
    let open = |(child, status): &(Arc<Live>, RunnerStatus)| {
        status.ended.is_none().then(|| Arc::clone(child))
    };
    let mut asked: Vec<Option<Arc<Live>>> = children.iter().map(open).collect();
    asked.push(Some(Arc::clone(live)));
    let mut runs = run_with(&asked).await;
    let own = runs.pop().unwrap_or_default();
    let rows: Vec<Value> = children
        .iter()
        .zip(&runs)
        .map(|((child, status), runs)| {
            let mut waiting = delivery::waiting_for(rules, &child.host.id);
            let mut words = status_of(status).words();
            let halted = exchanges::standing_of(rules, live, status);
            if let Some((halted, held)) = halted.filter(|_| status.ended.is_none()) {
                words = halted;
                waiting += held;
            }
            let mut row = Map::new();
            row.insert("id".to_owned(), family::sub_session_id(status).into());
            row.insert("title".to_owned(), family::title_of(child, status).into());
            let said = if waiting > 0 {
                format!("{words}, {waiting} queued")
            } else {
                words.to_owned()
            };
            row.insert("status".to_owned(), said.into());
            if child.host.provider != live.host.provider {
                row.insert("agent".to_owned(), child.host.provider.name().into());
            }
            row.insert(
                "folder".to_owned(),
                guest_folder(&child.host.cwd).unwrap_or_default().into(),
            );
            if let Some(worktree) = &status.worktree {
                row.insert("worktree".to_owned(), worktree.clone().into());
            }
            put_runs_with(&mut row, runs);
            Value::Object(row)
        })
        .collect();
    let is_in_group = !children.is_empty() || live.runner.status().borrow().parent.is_some();
    let mut answers = Map::new();
    answers.insert("sessions".to_owned(), Value::Array(rows));
    let mut now = Map::new();
    if let Some(model) = &own.own.model {
        now.insert("id".to_owned(), model.clone().into());
    }
    put_runs_with(&mut now, &own);
    answers.insert("own".to_owned(), Value::Object(now));
    answers.insert("models".to_owned(), Value::Array(menu_rows(&own)));
    let (archive, account) = (&*service.surroundings.archive, live.host.instance);
    let agents = Agents::of(archive, account, live.host.provider).await;
    if let Some(standing) = agents.with_limits(archive, account).standing() {
        answers.insert("agents".to_owned(), standing.into());
    }
    if is_in_group
        && let Some(group) = family::group_of(&service, live).await
        && let Some(notes) = super::start::notes_of(live, &group).await
    {
        answers.insert("notes".to_owned(), Value::String(notes));
    }
    allow(live, bridge, answers).await;
}

/// Why the limits of two with different agents keep a message of `live`'s from `child`. One near
/// its limits is handed nothing; and near its own, a conversation hands nothing on by itself, as
/// what is left there is the person's. A turn they began may spend it.
fn near_limits(
    rules: &SubSessions,
    service: &ChatService,
    live: &Live,
    child: &Live,
) -> Option<String> {
    let limit_of = |one: &Live| {
        let engine = one.runner.status().borrow().running.engine;
        let archive = &service.surroundings.archive;
        archive.near_limit(one.host.instance, one.host.provider, engine)
    };
    if let Some(limit) = limit_of(child) {
        let refusal = SubSessionRefusal::NearLimit;
        return problem_words(child.host.provider, refusal, limit.resets_at);
    }
    let limit = limit_of(live)?;
    let is_persons = rules.lock().consent.is_persons(&live.host.id);
    (!is_persons).then(|| own_limit_words(live.host.provider, limit))
}

/// Why `child` is sent nothing from `live` now, in words for the model: it had too many messages
/// lately, or, between two with different agents, limits are nearly used up. How often those go
/// back and forth is counted apart (`exchanges.rs`).
fn why_not(
    rules: &SubSessions,
    service: &ChatService,
    live: &Live,
    child: &Live,
) -> Option<String> {
    if exchanges::is_between(live, child) {
        return near_limits(rules, service, live, child);
    }
    let mut state = rules.lock();
    let now = Instant::now();
    let recent = state.messaged.entry(child.host.id.clone()).or_default();
    recent.retain(|at| now.saturating_duration_since(*at) < MESSAGE_WINDOW);
    if recent.len() < MAX_MESSAGES {
        recent.push(now);
        return None;
    }
    Some(
        "That sub-session has had many messages lately; ask the person before sending more."
            .to_owned(),
    )
}

/// A message for one of the conversation's sub-sessions, by the id Claude knows it by.
pub(super) async fn message(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    input: Option<&Value>,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let request = parse_message(input);
    let children = family::children(&service, live);
    let target = request
        .as_ref()
        .and_then(|request| family::find(&children, &request.session));
    let (Some(request), Some((child, status))) = (request.as_ref(), target) else {
        deny(
            live,
            bridge,
            "No open sub-session of this conversation has that id. A closed one keeps its id: \
             once the person opens it again from the list, it goes on with the same \
             conversation.",
        )
        .await;
        return;
    };
    if status.ended.is_some() {
        deny(
            live,
            bridge,
            "That sub-session has ended; the person can reopen it, and it goes on with the same \
             conversation and id.",
        )
        .await;
        return;
    }
    let is_between = exchanges::is_between(live, child);
    if let Some(why) = why_not(rules, &service, live, child) {
        deny(live, bridge, &why).await;
        return;
    }
    let own = live.runner.status().borrow().clone();
    let is_now = delivery::can_take(rules, child).await;
    let title = family::title_of(live, &own);
    let parent = Parent {
        title: &title,
        agent: is_between.then_some(live.host.provider),
    };
    let text = parent_message(parent, &request.message);
    let fate = if is_between {
        exchanges::send(rules, live, child, status, text)
    } else if delivery::post(rules, child, Parcel::Message { text }) {
        Fate::Sent
    } else {
        Fate::NoRoom
    };
    let outcome = match fate {
        Fate::Sent if is_now => "delivered",
        Fate::Sent => "queued",
        Fate::Held => "held",
        Fate::Stopped => {
            deny(live, bridge, STOPPED).await;
            return;
        }
        Fate::NoRoom => {
            deny(
                live,
                bridge,
                "Too many messages wait for that sub-session already.",
            )
            .await;
            return;
        }
    };
    let mut answers = Map::new();
    answers.insert("outcome".to_owned(), Value::from(outcome));
    answers.insert("id".to_owned(), family::sub_session_id(status).into());
    answers.insert("title".to_owned(), family::title_of(child, status).into());
    allow(live, bridge, answers).await;
}
