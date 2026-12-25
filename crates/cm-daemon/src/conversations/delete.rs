//! `conversations.delete`: a conversation goes for good, with everything that belongs to it
//! alone — its checkpoints, environment, tasks and todos in the account's Linux, its record and
//! folder on this computer (`removal`), the title, pin and sub-session links the app kept, what
//! waited to go into it (`chat::sub_sessions`), and its place in the last list Linux gave
//! (`index::forget`). It must not be open anywhere: this computer's own Claude Code and other
//! accounts are never ended from here, and the account's own Linux only when the person agreed to
//! it. A place that cannot say whether it has the conversation open counts as having it open.
//!
//! Linux goes first and records go last on each side, so a failure leaves the conversation in
//! the list and deleting it again finishes.
//!
//! One with Codex is deleted by Codex (`codex`).

use std::collections::{HashMap, HashSet};

use cm_instance::{ConversationMount, ConversationStatus};
use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, ConversationDeleted, DeleteConversation, ErrorCode, InstanceState};

use super::labels::{changed, checked_session};
use super::removal::{self, HostPlaces};
use super::{ASK_LIMIT, open_here};
use crate::daemon::Daemon;
use crate::errors::{Chain, internal};
use crate::resolve;

/// Where a conversation is open, as far as deleting it or handing it to Claude Desktop goes.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct OpenPlaces {
    pub(super) here: bool,
    /// Other accounts' names.
    pub(super) accounts: Vec<String>,
    /// Why some place could not say whether it has it open.
    pub(super) unsure: Option<ApiError>,
    /// In the account's own Linux.
    pub(super) linux: bool,
}

/// Why the conversation can't be ended here yet; `None` once nothing but the account's own Linux
/// holds it and the person agreed to end it there.
pub(super) fn refusal(open: &OpenPlaces, stop: bool) -> Option<ApiError> {
    if open.here {
        return Some(in_use("thisComputer"));
    }
    if let Some(name) = open.accounts.first() {
        return Some(in_use("account").with_param("name", name));
    }
    if let Some(unsure) = &open.unsure {
        return Some(unsure.clone());
    }
    (open.linux && !stop).then(|| in_use("linux"))
}

pub(super) fn in_use(place: &str) -> ApiError {
    ApiError::new(ErrorCode::ConversationInUse, "the conversation is open")
        .with_param("place", place)
}

pub(crate) async fn delete(
    daemon: &Daemon,
    params: DeleteConversation,
) -> Result<ConversationDeleted, ApiError> {
    let session = checked_session(params.session)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let handle = daemon.instances.get(id);
    let is_running = handle.as_ref().is_some_and(|handle| {
        handle.with_status(|status| matches!(status.state, InstanceState::Running))
    });
    let account = handle.as_ref().and_then(|handle| handle.account()).cloned();
    let (true, Some(account)) = (is_running, account) else {
        return Err(
            ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
                .with_param("account", instance.command()),
        );
    };
    match daemon.chat.provider_of(id, &session).await {
        // Those that Claude left there are looked at again once the account has it back.
        Provider::Claude => cm_proto::provider::require(&instance, Provider::Claude)?,
        Provider::Codex => return super::codex::delete(daemon, id, session, params.stop).await,
    }
    let session = daemon.chat.id_now(id, session);

    let mut open = open_elsewhere(daemon, id, &session).await;
    // The daemon's own runner, or Claude Desktop, may have it before Claude Code says so in Linux.
    let ours = daemon.chat.live_session(id, &session);
    let is_taken_up = daemon.chat.desktops_taking_up(&session).contains(&id);
    open.linux = holds(&account, &session).await?
        || ours.as_ref().is_some_and(|live| runs(live))
        || is_taken_up;
    if let Some(refused) = refusal(&open, params.stop) {
        return Err(refused);
    }
    let has_ended_ours = ours.is_some();
    if let Some(live) = ours {
        // Its runner lets go first: ended under it, it would be taken for a break and rebuilt
        // with `--resume` on a record about to go, and listed again meanwhile.
        daemon.chat.end_and_remove(&live).await;
        tracing::info!(instance = %id, "ended the daemon's own conversation before deleting it");
    }
    if open.linux {
        let stopped = account.stop_conversation(&session).await?;
        tracing::info!(instance = %id, stopped = stopped.stopped, left = stopped.left, "ended a conversation before deleting it");
        if stopped.left > 0 || holds(&account, &session).await? {
            return Err(in_use("linux"));
        }
    }

    let layout = match account.conversation_status().await {
        Some(ConversationStatus {
            mount: ConversationMount::Mounted(layout),
            ..
        }) => Some(layout),
        _ => None,
    };
    let in_linux = account.remove_conversation_files(&session).await?;
    // Without the view nothing in Linux is this computer's to remove.
    let in_linux_failed = in_linux.failed + if layout.is_none() { in_linux.kept } else { 0 };
    if in_linux_failed > 0 {
        tracing::warn!(
            instance = %id,
            failed = in_linux_failed,
            kept = in_linux.kept,
            view = layout.is_some(),
            step = in_linux.failed_step.as_deref().unwrap_or("none"),
            kind = in_linux.failed_error.as_deref().unwrap_or("none"),
            "some of a conversation's files in Linux were not removed"
        );
        return Err(ApiError::internal(
            "some of the conversation's files in Linux could not be removed; nothing on this \
             computer was removed, and deleting it again tries again",
        ));
    }
    let folder = daemon.paths.instance_dir(id);
    let places = HostPlaces {
        layout,
        archive: folder.join("host-project-sessions").join("archive"),
        merged: folder.join("conversations-merged"),
    };
    let on_host = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || removal::remove(&places, &session))
            .await
            .map_err(|error| internal("removing a conversation stopped", &error))?
    };
    let on_host = match on_host {
        Ok(removed) => removed,
        Err(error) => {
            tracing::warn!(instance = %id, in_linux = in_linux.removed, error = %Chain(&error), "a conversation was removed in Linux but not on this computer");
            return Err(ApiError::internal(
                "the conversation's files in Linux were removed, but not all of those on this \
                 computer; deleting it again finishes",
            ));
        }
    };
    let forgotten = {
        let session = session.clone();
        daemon
            .store
            .call(move |store| store.forget_conversation(id, &session))
            .await?
    };
    super::between::forget(daemon, id, HashSet::from([session.clone()])).await;
    if forgotten {
        changed(daemon, id).await?;
    }
    let unlisted = super::index::forget(daemon, id, &session).await?;
    let removed = on_host + in_linux.removed;
    if removed > 0 || unlisted || has_ended_ours {
        super::index::changed(daemon, id);
    }
    // One the daemon ran that never wrote a record is gone with its runner.
    if removed == 0 && !forgotten && !unlisted && !has_ended_ours {
        return Err(ApiError::not_found("conversation", &session));
    }
    tracing::info!(instance = %id, on_host, in_linux = in_linux.removed, "deleted a conversation");
    Ok(ConversationDeleted {
        removed,
        is_kept_for_forks: false,
    })
}

/// Whether the daemon's runner still runs `live`'s conversation, rather than keeping it ended
/// for whoever looks at it.
pub(super) fn runs(live: &crate::chat::Live) -> bool {
    !matches!(
        live.runner.status().borrow().status.state,
        cm_proto::chat::ConversationState::Finished | cm_proto::chat::ConversationState::Failed
    )
}

/// Whether Claude Code in the account's Linux has the conversation open; an error when Linux
/// could not say.
async fn holds(account: &crate::runtime::Account, session: &str) -> Result<bool, ApiError> {
    let open = tokio::time::timeout(ASK_LIMIT, account.checked_open_conversations())
        .await
        .map_err(|_| unsure("linux", None))??;
    Ok(open.iter().any(|open| open.session == session))
}

/// Where else the conversation is open: this computer's own Claude Code and the other running
/// accounts. One that cannot say in time makes the answer unsure.
pub(super) async fn open_elsewhere(daemon: &Daemon, id: InstanceId, session: &str) -> OpenPlaces {
    let mut places = OpenPlaces::default();
    let here = {
        let session = session.to_owned();
        let home = daemon.mcp.home().to_owned();
        tokio::task::spawn_blocking(move || open_here(&home, &session)).await
    };
    match here {
        Ok(Ok(open)) => places.here = !open.is_empty(),
        Ok(Err(error)) => {
            tracing::warn!(error = %Chain(&error), "could not tell whether this computer's Claude Code has a conversation open");
            places.unsure = Some(unsure("thisComputer", None));
        }
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not tell whether this computer's Claude Code has a conversation open");
            places.unsure = Some(unsure("thisComputer", None));
        }
    }
    let names: HashMap<InstanceId, String> =
        match daemon.store.call(|store| store.list_instances()).await {
            Ok(instances) => instances
                .into_iter()
                .map(|instance| (instance.id, instance.name.to_string()))
                .collect(),
            Err(error) => {
                places.unsure.get_or_insert(error);
                return places;
            }
        };
    // Another one's Claude Desktop has it some seconds before its Linux, asked after this, says
    // so.
    let taking = daemon.chat.desktops_taking_up(session);
    let asks = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .filter(|(other, _)| *other != id)
        .filter_map(|(other, handle)| Some((other, handle.account()?.clone())))
        .map(|(other, account)| {
            let session = session.to_owned();
            async move {
                let answer =
                    tokio::time::timeout(ASK_LIMIT, account.checked_open_conversations()).await;
                let answer = match answer {
                    Ok(Ok(open)) => Ok(open.iter().any(|open| open.session == session)),
                    Ok(Err(error)) => Err(error.code.to_string()),
                    Err(_) => Err("timeout".to_owned()),
                };
                (other, answer)
            }
        });
    for (other, answer) in futures::future::join_all(asks).await {
        let name = names
            .get(&other)
            .cloned()
            .unwrap_or_else(|| other.to_string());
        let answer = if taking.contains(&other) {
            Ok(true)
        } else {
            answer
        };
        match answer {
            Ok(true) => places.accounts.push(name),
            Ok(false) => {}
            Err(why) => {
                tracing::warn!(instance = %other, why, "an account could not say whether a conversation is open");
                places.unsure.get_or_insert(unsure("account", Some(&name)));
            }
        }
    }
    places
}

/// A place could not say whether it has the conversation open; what asks waits for it.
pub(crate) fn unsure(place: &str, name: Option<&str>) -> ApiError {
    let error = ApiError::new(
        ErrorCode::GuestUnreachable,
        "could not tell whether the conversation is open there; try again in a moment",
    )
    .with_param("place", place);
    match name {
        Some(name) => error.with_param("name", name),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(error: Option<ApiError>) -> Option<(String, Option<String>)> {
        error.map(|error| {
            assert_eq!(error.code, ErrorCode::ConversationInUse);
            (
                error.param("place").unwrap().to_owned(),
                error.param("name").map(str::to_owned),
            )
        })
    }

    #[test]
    fn a_closed_conversation_can_go() {
        assert_eq!(place(refusal(&OpenPlaces::default(), false)), None);
        assert_eq!(place(refusal(&OpenPlaces::default(), true)), None);
    }

    #[test]
    fn this_computer_and_other_accounts_are_never_ended_from_here() {
        let here = OpenPlaces {
            here: true,
            linux: true,
            ..OpenPlaces::default()
        };
        assert_eq!(
            place(refusal(&here, true)),
            Some(("thisComputer".into(), None))
        );
        let elsewhere = OpenPlaces {
            accounts: vec!["Lucky".into()],
            ..OpenPlaces::default()
        };
        assert_eq!(
            place(refusal(&elsewhere, true)),
            Some(("account".into(), Some("Lucky".into())))
        );
    }

    #[test]
    fn a_place_that_cannot_say_counts_as_open() {
        let unsure_account = OpenPlaces {
            unsure: Some(unsure("account", Some("Lucky"))),
            linux: true,
            ..OpenPlaces::default()
        };
        let refused = refusal(&unsure_account, true).unwrap();
        assert_eq!(refused.code, ErrorCode::GuestUnreachable);
        assert_eq!(refused.param("place"), Some("account"));
        assert_eq!(refused.param("name"), Some("Lucky"));
        let open_and_unsure = OpenPlaces {
            here: true,
            unsure: Some(unsure("account", Some("Lucky"))),
            ..OpenPlaces::default()
        };
        assert_eq!(
            place(refusal(&open_and_unsure, true)),
            Some(("thisComputer".into(), None)),
            "a place known to have it open is named first"
        );
    }

    #[test]
    fn the_accounts_own_linux_is_ended_only_when_agreed() {
        let running = OpenPlaces {
            linux: true,
            ..OpenPlaces::default()
        };
        assert_eq!(
            place(refusal(&running, false)),
            Some(("linux".into(), None))
        );
        assert_eq!(place(refusal(&running, true)), None);
    }
}
