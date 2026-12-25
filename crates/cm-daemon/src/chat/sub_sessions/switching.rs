//! Another model, another effort or both for sub-sessions that are open. Claude asks for it
//! (`mcp__cm__set_session_model`), in a turn the person's own message began (`consent.rs`), or
//! the person does in the conversation's model menu, for what the conversation itself runs with
//! (`chat.switchSubSessions`, for the app alone). Only the ones the conversation opened itself are
//! reached, and of those the ones with its own agent: another has other models. Each is asked at once and goes by its own engine
//! (`cm_chat::conversation::WantedSwitch`): an idle one switches now, any other before its next
//! turn, and one that is stuck holds up none of the rest.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::conversation::{
    CommandRefused, SwitchPart, SwitchReport, SwitchStanding, WantedSwitch,
};
use cm_chat_proto::ModelChoice;
use cm_model::Provider;
use cm_proto::{ApiError, SubSessionModels, SubSessionSwitches};
use futures::future::join_all;
use serde_json::{Map, Value};
use tokio::sync::oneshot;

use super::model::parse_switch;
use super::replies::{allow, deny, status_of};
use super::switch_words::{
    NONE_OF_ITS_OWN, NONE_OPEN, NOT_ASKED, NOT_OPEN, NOTHING_NAMED, find_effort, find_model,
    no_such_model, of_another, outcome_of, said,
};
use super::{SubSessions, family};
use crate::chat::runners::{RunnerStatus, RunsWith};
use crate::chat::service::{ChatService, Live, gone, refused};

/// How long a sub-session may take to be reached: longer only while its runner is made anew,
/// which hears of the switch once it is there.
const REACH_WAIT: Duration = Duration::from_secs(5);
/// Longer than every step a switch may take in the engine, which gives each its time.
const ANSWER_WAIT: Duration = Duration::from_secs(100);
/// How long one may take to say what it runs with.
const LOOK_WAIT: Duration = Duration::from_secs(2);
/// Runners of one sub-session that may end over a switch before it is given up.
const MAX_ASKS: usize = 3;

/// One sub-session to switch, as Claude and the person know it.
struct Target {
    id: String,
    title: String,
    /// None for one that is not open, or is with another agent.
    child: Option<Arc<Live>>,
    /// Whose agent it is with, where that is not the conversation's own.
    another: Option<Provider>,
}

/// A sub-session, and what came of the switch there; none for one that is not open.
struct Switched {
    target: Target,
    report: Option<SwitchReport>,
}

/// How a switch goes on once it was asked for.
enum Asked {
    Answering(oneshot::Receiver<SwitchReport>),
    /// It is on its way to a runner that is not there yet.
    Waits,
    NotOpen,
}

/// What a switch came to where nothing but its waiting can be told.
fn waits(wanted: &WantedSwitch) -> SwitchReport {
    let part = |value: &Option<String>| {
        value.clone().map(|value| SwitchPart {
            value,
            standing: SwitchStanding::Waiting,
        })
    };
    SwitchReport {
        model: part(&wanted.model),
        effort: part(&wanted.effort),
    }
}

async fn ask(child: &Arc<Live>, wanted: &WantedSwitch) -> Asked {
    let (runner, wanted) = (Arc::clone(&child.runner), wanted.clone());
    let mut asking = Box::pin(async move { runner.switch(wanted).await });
    match tokio::time::timeout(REACH_WAIT, &mut asking).await {
        Ok(Ok(answer)) => Asked::Answering(answer),
        Ok(Err(_)) => Asked::NotOpen,
        Err(_) => {
            tokio::spawn(asking);
            Asked::Waits
        }
    }
}

/// What came of the switch `child` was asked for; none when it is not open any more. The runner
/// that follows one which ended over it is asked anew: what is in force is not switched twice.
async fn came_of(
    child: &Arc<Live>,
    mut asked: Asked,
    wanted: &WantedSwitch,
) -> Option<SwitchReport> {
    let is_ended = || child.runner.status().borrow().ended.is_some();
    for _ in 0..MAX_ASKS {
        let answer = match asked {
            Asked::Answering(answer) => answer,
            Asked::Waits => return Some(waits(wanted)),
            Asked::NotOpen => return None,
        };
        let Ok(answer) = tokio::time::timeout(ANSWER_WAIT, answer).await else {
            return Some(waits(wanted));
        };
        match answer {
            Ok(report) if report.is_open() && is_ended() => return None,
            Ok(report) => return Some(report),
            Err(_) if is_ended() => return None,
            Err(_) => asked = ask(child, wanted).await,
        }
    }
    tracing::warn!(host = %child.host.id, "a sub-session's runners ended over a switch of its model");
    None
}

/// Asks every one of `targets` for `wanted` at once: once this returns each has been, or will be
/// by the runner that is on its way.
async fn ask_all(targets: Vec<Target>, wanted: &WantedSwitch) -> Vec<(Target, Asked)> {
    let asked = join_all(targets.iter().map(|target| async move {
        match &target.child {
            Some(child) => ask(child, wanted).await,
            None => Asked::NotOpen,
        }
    }))
    .await;
    targets.into_iter().zip(asked).collect()
}

/// How each came out, once every one is over or has to wait.
async fn all_came(asked: Vec<(Target, Asked)>, wanted: &WantedSwitch) -> Vec<Switched> {
    join_all(asked.into_iter().map(|(target, asked)| async move {
        let report = match &target.child {
            Some(child) => came_of(child, asked, wanted).await,
            None => None,
        };
        Switched { target, report }
    }))
    .await
}

/// One of the sub-sessions of a conversation with `own`.
fn target_of((child, status): &(Arc<Live>, RunnerStatus), own: Provider) -> Target {
    let provider = child.host.provider;
    let is_reached = provider == own && status.ended.is_none();
    Target {
        id: family::sub_session_id(status),
        title: family::title_of(child, status),
        child: is_reached.then(|| Arc::clone(child)),
        another: (provider != own).then_some(provider),
    }
}

/// The conversation's open sub-sessions with its own agent, oldest first.
fn open_ones(service: &ChatService, live: &Live) -> Vec<Target> {
    let mut targets: Vec<Target> = family::children(service, live)
        .iter()
        .map(|child| target_of(child, live.host.provider))
        .collect();
    targets.retain(|target| target.child.is_some());
    targets
}

/// The sub-sessions Claude named, in its order, each once.
fn named(service: &ChatService, live: &Live, ids: Vec<String>) -> Vec<Target> {
    let children = family::children(service, live);
    let mut targets: Vec<Target> = Vec::new();
    for id in ids {
        let target = family::find(&children, &id).map_or_else(
            || Target {
                id,
                title: String::new(),
                child: None,
                another: None,
            },
            |child| target_of(child, live.host.provider),
        );
        if !targets.iter().any(|named| named.id == target.id) {
            targets.push(target);
        }
    }
    targets
}

/// What Claude asks for, once checked.
struct Checked {
    targets: Vec<Target>,
    wanted: WantedSwitch,
    /// The conversation's model menu, which names the models.
    menu: Vec<ModelChoice>,
}

/// What Claude asks for, or why it does not go.
async fn check(rules: &SubSessions, live: &Live, input: Option<&Value>) -> Result<Checked, String> {
    let request = parse_switch(input).ok_or(NOTHING_NAMED)?;
    if !request.is_asked || !rules.lock().consent.is_persons(&live.host.id) {
        return Err(NOT_ASKED.to_owned());
    }
    let service = rules.service().ok_or(NONE_OPEN)?;
    let targets = if request.sessions.is_empty() {
        open_ones(&service, live)
    } else {
        named(&service, live, request.sessions)
    };
    if targets.is_empty() {
        let children = family::children(&service, live);
        let mut open = children.iter().filter(|(_, status)| status.ended.is_none());
        let words = open.next().map_or(NONE_OPEN, |_| NONE_OF_ITS_OWN);
        return Err(words.to_owned());
    }
    let own = live.runner.runs_with().await.unwrap_or_default();
    let mut wanted = WantedSwitch::default();
    if let Some(asked) = &request.model {
        let found = find_model(asked, &own);
        let (model, is_listed) = found.ok_or_else(|| no_such_model(asked, &own.controls.models))?;
        wanted.model = Some(model);
        wanted.is_from_menu = is_listed;
    }
    if let Some(asked) = &request.effort {
        wanted.effort = Some(find_effort(asked, &own)?);
    }
    Ok(Checked {
        targets,
        wanted,
        menu: own.controls.models,
    })
}

/// Claude asks to switch sub-sessions: they are asked in the request's turn, so that the later of
/// two counts, and Claude hears how each came out once all have.
pub(super) async fn take(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    input: Option<&Value>,
) {
    let checked = match check(rules, live, input).await {
        Ok(checked) => checked,
        Err(words) => {
            deny(live, bridge, &words).await;
            return;
        }
    };
    let Checked {
        targets,
        wanted,
        menu,
    } = checked;
    tracing::info!(host = %live.host.id, count = targets.len(), "switching sub-sessions to another model or effort");
    let asked = ask_all(targets, &wanted).await;
    let (live, bridge) = (Arc::clone(live), bridge.to_owned());
    tokio::spawn(async move {
        let switched = all_came(asked, &wanted).await;
        allow(&live, &bridge, answers(&switched, &menu)).await;
    });
}

/// How each came out, in words, and whether some wait, of which the plugin has more to say.
fn answers(switched: &[Switched], menu: &[ModelChoice]) -> Map<String, Value> {
    let rows = switched.iter().map(|Switched { target, report }| {
        let words = match (report, &target.child) {
            (Some(report), Some(child)) => {
                let status = status_of(&child.runner.status().borrow());
                said(report, Some(status), menu)
            }
            _ => target
                .another
                .map_or_else(|| NOT_OPEN.to_owned(), of_another),
        };
        Value::Object(Map::from_iter([
            ("id".to_owned(), target.id.clone().into()),
            ("title".to_owned(), target.title.clone().into()),
            ("said".to_owned(), words.into()),
        ]))
    });
    let mut reports = switched
        .iter()
        .filter_map(|switched| switched.report.as_ref());
    let is_waiting = reports.any(SwitchReport::is_open);
    Map::from_iter([
        ("sessions".to_owned(), Value::Array(rows.collect())),
        ("isWaiting".to_owned(), is_waiting.into()),
    ])
}

/// What each of `lives` runs with; nothing of one that is not open or does not say so in a moment.
pub(super) async fn run_with(lives: &[Option<Arc<Live>>]) -> Vec<RunsWith> {
    join_all(lives.iter().map(|live| async move {
        let Some(live) = live else {
            return RunsWith::default();
        };
        let runs = tokio::time::timeout(LOOK_WAIT, live.runner.runs_with()).await;
        runs.map(Result::unwrap_or_default).unwrap_or_default()
    }))
    .await
}

/// `chat.subSessionModels`: how many of the conversation's sub-sessions are open, and how many of
/// them go on with something else than it does.
pub(crate) async fn compare(
    service: &ChatService,
    live: &Live,
) -> Result<SubSessionModels, ApiError> {
    let open = open_ones(service, live);
    let count = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    let mut models = SubSessionModels {
        open: count(open.len()),
        others: 0,
    };
    if open.is_empty() {
        return Ok(models);
    }
    let own = live.runner.runs_with().await.map_err(gone)?.own;
    if own.model.is_none() {
        return Ok(models);
    }
    let children = open.iter().filter_map(|target| target.child.as_ref());
    let differ = join_all(
        children
            .map(|child| tokio::time::timeout(LOOK_WAIT, child.runner.differs_from(own.clone()))),
    )
    .await;
    let others = differ
        .iter()
        .filter(|differs| matches!(differs, Ok(Ok(true))));
    models.others = count(others.count());
    Ok(models)
}

/// `chat.switchSubSessions`: every open sub-session of the conversation goes on with the model and
/// the effort it runs with itself; the person asks for it in its model menu.
pub(crate) async fn switch_to_own(
    service: &ChatService,
    live: &Live,
) -> Result<SubSessionSwitches, ApiError> {
    let own = live.runner.runs_with().await.map_err(gone)?.own;
    if own.model.is_none() {
        return Err(refused(CommandRefused::NotReady));
    }
    let targets = open_ones(service, live);
    tracing::info!(host = %live.host.id, count = targets.len(), "switching sub-sessions to their parent's model and effort");
    let asked = ask_all(targets, &own).await;
    let sessions = all_came(asked, &own)
        .await
        .into_iter()
        .map(|Switched { target, report }| outcome_of(target.id, target.title, report.as_ref()));
    Ok(SubSessionSwitches {
        sessions: sessions.collect(),
    })
}
