//! How the plugin is answered for a sub-session's requests: a start card with what came of it
//! in the answer's label, and the reports a sub-session's turns make for its parent.

use std::sync::Arc;

use cm_chat::translate::SubSessionOutcome;
use cm_chat::wire::{BridgeCommand, Decision};
use serde_json::{Map, Value};

use super::calls::Answered;
use super::model::{Report, TurnOutcome};
use super::refusal::Refused;
use super::switch_words::said;
use super::{SubSessions, delivery, family};
use crate::chat::service::Live;

/// What came of a start card, as its request is answered.
pub(super) enum Came {
    /// `answers` say where, for Claude.
    Started {
        session: String,
        answers: Map<String, Value>,
    },
    Skipped,
    Refused {
        refused: Refused,
        words: String,
    },
}

/// Answers start request `bridge` in `live`, labelled with what came of it.
pub(super) async fn answer_card(live: &Live, bridge: &str, came: Came) {
    let (decision, outcome, mut answers, message) = match came {
        Came::Started { session, answers } => (
            Decision::Allow,
            SubSessionOutcome {
                is_started: true,
                session: Some(session),
                refusal: None,
                limit: None,
                resets_at: None,
            },
            answers,
            None,
        ),
        Came::Skipped => (
            Decision::Deny,
            SubSessionOutcome {
                is_started: false,
                session: None,
                refusal: None,
                limit: None,
                resets_at: None,
            },
            Map::new(),
            None,
        ),
        Came::Refused { refused, words } => (
            Decision::Deny,
            SubSessionOutcome {
                is_started: false,
                session: None,
                refusal: Some(refused.refusal),
                limit: refused.limit,
                resets_at: refused.resets_at,
            },
            Map::new(),
            Some(words),
        ),
    };
    let said = match (&outcome.session, &outcome.refusal) {
        (Some(_), _) => "started",
        (None, Some(_)) => "refused",
        (None, None) => "skipped",
    };
    answers.insert("outcome".to_owned(), Value::String(said.to_owned()));
    answer_bridge(live, bridge, decision, answers, message, outcome.label()).await;
}

/// Answers request `bridge`: the call of the daemon's own that waits for it, or else over the
/// bridge.
pub(super) async fn answer_bridge(
    live: &Live,
    bridge: &str,
    decision: Decision,
    answers: Map<String, Value>,
    message: Option<String>,
    label: Option<String>,
) {
    if let Some(call) = live.calls.take(bridge) {
        // Given up meanwhile, it needs no answer.
        let _ = call.send(Answered {
            decision,
            answers,
            message,
            label,
        });
        return;
    }
    let id = bridge.to_owned();
    let command = move |_| BridgeCommand::Answer {
        id,
        decision,
        answers: (!answers.is_empty()).then_some(answers),
        message,
        suggestion: None,
        label,
    };
    if live.runner.ask(Box::new(command)).await.is_err() {
        tracing::info!(host = %live.host.id, "a sub-session answer found no plugin to take it");
    }
}

/// How a switch of the sub-session's model or effort failed that its parent was told waits.
async fn failed_switch(live: &Live) -> Option<String> {
    let failed = live.runner.take_failed_switch().await.ok()??;
    let runs = live.runner.runs_with().await.unwrap_or_default();
    Some(said(&failed, None, &runs.controls.models))
}

/// A sub-session's turn ended, or the sub-session itself did: its parent hears of it, once it can
/// take a message.
pub(super) async fn report_turn(
    rules: &SubSessions,
    live: &Arc<Live>,
    outcome: TurnOutcome,
    reply: Option<(String, String, bool)>,
) {
    let now = live.runner.status().borrow().clone();
    if now.parent.is_none() {
        return;
    }
    let reply = match reply {
        Some((item, text, true)) => family::whole_text(live, &now, &item).await.unwrap_or(text),
        Some((_, text, false)) => text,
        None => String::new(),
    };
    let report = Report {
        id: family::sub_session_id(&now),
        title: family::title_of(live, &now),
        outcome,
        reply,
        switch: failed_switch(live).await,
        agent: None,
    };
    delivery::post_to_parent(rules, live, &now, report);
}
