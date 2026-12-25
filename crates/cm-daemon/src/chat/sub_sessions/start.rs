//! A start Claude asks for: checked as it comes and again on Start, then opened in a host of
//! the daemon's own. It starts in the parent's permission mode, never in one its folder
//! remembers (a start Claude asked for gets no more leeway than the conversation that asked),
//! and thinks with the parent's model and effort; its brief goes in as its first message. One
//! with another agent has that agent's own defaults instead of a model and an effort it does not
//! know, and is told to have started once it runs: one that cannot is not left behind, and of one
//! that first asks the person something in its terminal it is told that it waits for them. For as
//! long as that takes its card asks nobody any more.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::codex::RELAYED_KEY;
use cm_chat::conversation::OwnCard;
use cm_chat::translate::starting;
use cm_chat::wire::{BridgeCommand, BridgeMessage};
use cm_chat_proto::{ChatNeed, ItemBody, PermissionModeId, SubSessionRefusal, Timestamp};
use cm_model::Provider;
use cm_proto::ChatRecord;
use cm_proto::chat::desktop::DesktopWorktreeBase;
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::answers::{Came, answer_card};
use super::checks::{ASK_WAIT, census_of, check, may_ask};
use super::model::{Parent, StartRequest, TurnOutcome, caps, parse_start, task_message};
use super::refusal::{Refused, words};
use super::{SubSessions, Unlinked, exchanges, family};
use crate::chat::OwnedStart;
use crate::chat::runner::config::{LaunchChoice, LaunchStart, WorktreeBase, WorktreeLaunch};
use crate::chat::runners::{RunnerConfig, RunnerStatus};
use crate::chat::service::{ChatService, Live};
use crate::chat::worktree_paths::guest_folder;

/// What a host's record holds while it is the daemon's own for a sub-session; a window of the
/// app that takes it up as a tab writes its own over it.
const MADE_FOR: &str = "madeFor";
const SUB_SESSION: &str = "subSession";
/// How long one may take to run before it is told to have started all the same.
const UP_WAIT: Duration = Duration::from_secs(15);

fn record() -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: SUB_SESSION }))
}

/// Whether a host is still one the daemon made for a sub-session.
pub(crate) fn is_made_for_sub_session(record: &ChatRecord) -> bool {
    record.0.get(MADE_FOR).and_then(Value::as_str) == Some(SUB_SESSION)
}

/// Claude asked to start a sub-session; its card waits in the conversation already, and may be
/// answered from now on (`SubSessions::request` put it among the asked). It starts at once when
/// Claude says the person asked for it, in a conversation of the person's own, and the message
/// they sent for this turn has not started one yet; it is refused when it cannot start; any
/// other waits for an answer. An answer that came meanwhile goes first.
pub(super) async fn take(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    input: Option<Value>,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let key = (live.host.id.clone(), super::card_of(live, bridge));
    let Some(request) = parse_start(input.as_ref()) else {
        rules.lock().decided.insert(key);
        refuse(&service, live, bridge, SubSessionRefusal::Invalid).await;
        return;
    };
    let checked = check(&service, live, &request).await;
    let starts = caps(census_of(&service, live).await.limit).starts;
    let is_top = live.runner.status().borrow().parent.is_none();
    let decided = {
        let mut state = rules.lock();
        if !state.asked.contains_key(&key) {
            // Answered meanwhile, or withdrawn: the answer goes in its turn.
            return;
        }
        let now = Instant::now();
        let decided = match checked {
            Err(refused) => Some(Err(refused)),
            Ok(_) => {
                let asked = state.starts.entry(live.host.instance).or_default();
                if may_ask(asked, starts, now) {
                    (request.is_asked && is_top && state.consent.take(&key.0)).then_some(Ok(()))
                } else {
                    Some(Err(SubSessionRefusal::Rate.into()))
                }
            }
        };
        if decided.is_some() {
            state.asked.remove(&key);
            state.decided.insert(key);
        }
        decided
    };
    match decided {
        Some(Err(refused)) => refuse(&service, live, bridge, refused).await,
        Some(Ok(())) => start(rules, live, bridge, request).await,
        None => {}
    }
}

/// Start: checked again, then opened; Claude hears where, or why not.
pub(super) async fn start(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    request: StartRequest,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let folder = match check(&service, live, &request).await {
        Ok(folder) => folder,
        Err(refused) => {
            refuse(&service, live, bridge, refused).await;
            return;
        }
    };
    let own = live.host.provider;
    let is_waited_for = is_waited_for(own, request.agent.unwrap_or(own));
    if is_waited_for {
        tell_starting(live, bridge).await;
    }
    let parent = live.runner.status().borrow().clone();
    let group = family::group_of(&service, live).await;
    let notes = match &group {
        Some(group) => notes_of(live, group).await,
        None => None,
    };
    let opened = open(&service, live, &request, &folder, &parent, notes.as_deref()).await;
    let child = match opened {
        Ok(child) => child,
        Err(refused) => {
            refuse(&service, live, bridge, refused).await;
            return;
        }
    };
    let mut waits = false;
    if is_waited_for {
        // Codex may have asked before the conversation had the row of it.
        tell_starting(live, bridge).await;
        waits = match up(&child).await {
            Ok(waits) => waits,
            Err(refused) => {
                service.end_and_remove(&child).await;
                refuse(&service, live, bridge, refused).await;
                return;
            }
        };
    }
    if is_waited_for {
        {
            let mut state = rules.lock();
            let followed = state.follow(&child);
            followed.is_coming_up = false;
            // Should it come to wait yet, a report says so.
            followed.tells_wait = !waits && exchanges::is_between(live, &child);
        }
        let now = child.runner.status().borrow().clone();
        rules.changed(&child, &now);
    }
    if let (Some(group), Some(_)) = (&group, &notes) {
        rules
            .lock()
            .followed
            .entry(child.host.id.clone())
            .or_default()
            .member_of = Some(group.clone());
        // Its plugin may be up already.
        let now = child.runner.status().borrow().clone();
        rules.changed(&child, &now);
    }
    let session = link(rules, &service, &child, &parent, &request.title).await;
    exchanges::begin(rules, live, &child);
    let mut answers = Map::new();
    answers.insert("id".to_owned(), Value::String(session.clone()));
    answers.insert("title".to_owned(), Value::String(request.title.clone()));
    let shown = request
        .folder
        .clone()
        .or_else(|| guest_folder(&folder))
        .unwrap_or_default();
    answers.insert("folder".to_owned(), Value::String(shown));
    answers.insert("worktree".to_owned(), Value::Bool(request.is_worktree));
    if child.host.provider != live.host.provider {
        let agent = child.host.provider.name();
        answers.insert("agent".to_owned(), Value::String(agent.to_owned()));
    }
    if waits {
        answers.insert("waits".to_owned(), Value::Bool(true));
    }
    if let Some(notes) = notes {
        answers.insert("notes".to_owned(), Value::String(notes));
    }
    answer_card(live, bridge, Came::Started { session, answers }).await;
}

/// Whether the one `now` tells of cannot begin before the person answered in its terminal: Claude
/// Code asks there whether to trust a folder it was never in, or stays at something else.
pub(super) fn waits_to_begin(now: &RunnerStatus) -> bool {
    let is_asked = matches!(now.status.need, Some(ChatNeed::Terminal { .. }));
    is_asked && !now.is_linked && now.ended.is_none()
}

/// What its parent is told of that wait: what nobody can read has no title.
pub(super) fn wait_of(now: &RunnerStatus) -> TurnOutcome {
    match &now.status.need {
        Some(ChatNeed::Terminal {
            prompt: Some(prompt),
            ..
        }) if prompt.title.is_empty() => TurnOutcome::Stuck,
        _ => TurnOutcome::Waiting,
    }
}

/// Whether one with `child` is told to a conversation with `parent` only once it runs. With Claude
/// for both it is at once: its id is known, and a start that fails has a terminal to go on in.
fn is_waited_for(parent: Provider, child: Provider) -> bool {
    !(parent.is_claude() && child.is_claude())
}

/// The start of request `bridge` is carried out: its card in `live` says so, for nobody to answer
/// it meanwhile. What came of it is told by the request's own answer.
async fn tell_starting(live: &Live, bridge: &str) {
    let id = super::card_of(live, bridge);
    let Ok(Some(item)) = live.runner.item(id.clone()).await else {
        return;
    };
    let ItemBody::Card(card) = &item.body else {
        return;
    };
    if let Some(card) = starting(card, Timestamp::now())
        && live.runner.own_card(OwnCard { id, card }).await.is_err()
    {
        tracing::info!(host = %live.host.id, "a start card came to a conversation that is over");
    }
}

/// Waits until `child` runs, under an id of its own, waits for the person before it can, which is
/// what is returned, or ended without that. One that takes its time may still come up: how it ends
/// is told like any other's.
async fn up(child: &Live) -> Result<bool, Refused> {
    let provider = child.host.provider;
    let mut status = child.runner.status();
    let settled = status.wait_for(|now| {
        let is_up = now.is_linked && !child.is_stand_in(&now.chat);
        now.ended.is_some() || is_up || waits_to_begin(now)
    });
    match tokio::time::timeout(UP_WAIT, settled).await {
        Ok(Ok(now)) if now.ended.is_some() => Err(Refused::of_end(provider, now.refused)),
        Ok(Ok(now)) => Ok(waits_to_begin(&now)),
        Err(_) => Ok(false),
        // Its runner is gone.
        Ok(Err(_)) => Err(Refused::of_end(provider, None)),
    }
}

/// Keeps `child` as a sub-session of the conversation `parent` stands for, under the id it goes
/// by, which is returned: once it has one of its own where that is a stand-in's yet.
async fn link(
    rules: &SubSessions,
    service: &ChatService,
    child: &Arc<Live>,
    parent: &RunnerStatus,
    title: &str,
) -> String {
    let now = child.runner.status().borrow().clone();
    let (chat, parent) = (now.chat.clone(), &parent.chat.session);
    if child.is_stand_in(&chat) {
        let unlinked = Unlinked {
            parent: parent.clone(),
            title: title.to_owned(),
        };
        let mut state = rules.lock();
        let followed = state.followed.entry(child.host.id.clone()).or_default();
        followed.unlinked = Some(unlinked);
        drop(state);
        // It may have its own by now.
        let now = child.runner.status().borrow().clone();
        rules.changed(child, &now);
    } else {
        let archive = &service.surroundings.archive;
        archive
            .link(child.host.instance, &chat.session, parent, title)
            .await;
    }
    chat.session
}

/// Refuses request `bridge`, telling Claude why with the account's numbers.
pub(super) async fn refuse(
    service: &ChatService,
    live: &Live,
    bridge: &str,
    refused: impl Into<Refused>,
) {
    let refused = refused.into();
    let census = census_of(service, live).await;
    let said = words(refused, caps(census.limit), census.counts());
    answer_card(
        live,
        bridge,
        Came::Refused {
            refused,
            words: said,
        },
    )
    .await;
}

/// The group's notes folder in the account's Linux, which the parent's plugin makes the first
/// time; none when it could not, or not in time.
pub(super) async fn notes_of(live: &Live, group: &str) -> Option<String> {
    let group = group.to_owned();
    let mut answers = live
        .runner
        .ask(Box::new(move |request_id| BridgeCommand::NotesFolder {
            request_id,
            group,
        }))
        .await
        .ok()?;
    let answer = tokio::time::timeout(ASK_WAIT, answers.recv())
        .await
        .ok()??;
    match answer {
        BridgeMessage::NotesFolder { path, .. } => Some(path),
        _ => None,
    }
}

/// What a sub-session with `provider` starts with: what `parent`, a conversation of `live`, runs
/// with now, whose mode it keeps. Another agent's has its own model and effort, and never goes by
/// the account's own settings, which may allow more than the parent has.
async fn launch(
    service: &ChatService,
    live: &Live,
    parent: &RunnerStatus,
    provider: Provider,
    worktree: Option<WorktreeLaunch>,
) -> LaunchChoice {
    let running = &parent.running;
    if provider != live.host.provider {
        return LaunchChoice {
            provider,
            mode: Some(running.mode.unwrap_or(PermissionModeId::Default)),
            worktree,
            ..LaunchChoice::default()
        };
    }
    let mut choice = LaunchChoice {
        provider,
        mode: running.mode,
        model: running.model.clone(),
        effort: running.effort.clone(),
        worktree,
        ..LaunchChoice::default()
    };
    // The engines are Claude Code's.
    if provider.is_claude() {
        let (instance, session) = (live.host.instance, &parent.chat.session);
        choice.engine = service.engine_of(instance, session).await;
        choice.last_engine = service.last_engine_of(instance, session).await;
    }
    choice
}

/// Opens the sub-session in a host of the daemon's own, its brief queued as its first message, or
/// says why no host could be opened. `parent`: how the conversation that asks stands.
async fn open(
    service: &Arc<ChatService>,
    live: &Live,
    request: &StartRequest,
    folder: &str,
    parent: &RunnerStatus,
    notes: Option<&str>,
) -> Result<Arc<Live>, Refused> {
    let instance = live.host.instance;
    let base = live
        .runner
        .desktop()
        .await
        .ok()
        .and_then(|desktop| desktop.base_ref);
    let worktree = request.is_worktree.then_some(WorktreeLaunch {
        name: None,
        base: match base {
            Some(DesktopWorktreeBase::Head) => WorktreeBase::Head,
            _ => WorktreeBase::Fresh,
        },
        sets_base: false,
        is_existing: false,
    });
    let session = uuid::Uuid::new_v4().hyphenated().to_string();
    let own = live.host.provider;
    let provider = request.agent.unwrap_or(own);
    let mut config = RunnerConfig::new(
        LaunchStart::New {
            session: session.clone(),
        },
        launch(service, live, parent, provider, worktree).await,
    );
    config.parent = Some(parent.chat.session.clone());
    config.is_sub_session = true;
    config.tells_trust = provider.is_claude() && provider != own;
    config.title.clone_from(&request.title);
    config.recovery = service.recovery();
    let start = OwnedStart {
        instance,
        folder: folder.to_owned(),
        record: record(),
        config,
    };
    let child = match service.start_owned(start).await {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(host = %live.host.id, code = ?error.code, "a sub-session could not start");
            return Err(Refused::of_opening(provider, &error));
        }
    };
    tracing::info!(host = %child.host.id, parent = %live.host.id, "started a sub-session");
    if is_waited_for(own, provider) {
        service.sub_sessions.lock().follow(&child).is_coming_up = true;
    }
    let from = Parent {
        title: &family::title_of(live, parent),
        agent: (provider != own).then_some(own),
    };
    let brief = task_message(request, from, notes);
    service.sub_sessions.expect_relayed(&child, &brief);
    if let Err(error) = service
        .send_as_daemon(&child, format!("{RELAYED_KEY}brief-{session}"), brief)
        .await
    {
        tracing::warn!(host = %child.host.id, code = ?error.code, "a sub-session's brief was not taken");
    }
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_daemons_own_records_are_taken_for_a_sub_sessions() {
        assert!(is_made_for_sub_session(&record()));
        let app = ChatRecord(serde_json::json!({"v": 1, "tab": {"id": "t1"}}));
        assert!(!is_made_for_sub_session(&app));
    }
}
