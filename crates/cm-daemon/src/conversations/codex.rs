//! What the person does to a conversation with the account's Codex. Codex has it, not the app: it
//! goes by the title there too, and is deleted there (`crate::codex`). What the app keeps beside
//! it is the same as of any other: a title, a pin and the links to its sub-sessions.

use std::collections::HashSet;
use std::sync::Arc;

use cm_conversations::{MAX_TITLE, one_line};
use cm_model::InstanceId;
use cm_proto::{ApiError, ConversationDeleted};
use cm_remote::api::list_rules::base_name;
use cm_store::{Store, StoreError};
use jiff::Timestamp;

use super::delete::{in_use, runs};
use super::{index, labels};
use crate::codex::Removed;
use crate::daemon::Daemon;
use crate::remote::list::words::Language as ListLanguage;

/// Keeps the title, whether Linux runs or not. Codex hears of it as soon as it can.
pub(super) async fn rename(
    daemon: &Daemon,
    id: InstanceId,
    session: String,
    title: Option<String>,
) -> Result<(), ApiError> {
    // As Codex's own list will have it.
    let title = title.map(|title| one_line(&title, MAX_TITLE));
    let language = ListLanguage::of(Some(daemon.language().as_str()));
    let chats = Arc::clone(&daemon.chat);
    let renamed = daemon
        .store
        .call(move |store| {
            let session = chats.id_now(id, session);
            let title = match title {
                Some(title) => Some(title),
                None => unnamed(store, id, &session, language.words().pasted)?,
            };
            store.set_conversation_title(id, &session, title.as_deref(), Timestamp::now())?;
            Ok(session)
        })
        .await?;
    daemon.codex.renamed(id, &renamed);
    Ok(())
}

/// What stands for a title that the person takes back. Codex gives up no name that it has, so
/// the conversation is named by its first words then, or by its folder where it began with
/// pictures alone; `None` where it never had a name.
fn unnamed(
    store: &Store,
    id: InstanceId,
    session: &str,
    pasted: &str,
) -> Result<Option<String>, StoreError> {
    let Some(thread) = store.codex_thread(id, session)? else {
        return Ok(None);
    };
    let labels = store.conversation_labels(id)?;
    // Codex may have been told of it, though that is not known yet.
    let is_named_here = labels
        .iter()
        .any(|label| label.session == session && label.title.is_some());
    if thread.title.is_none() && !is_named_here {
        return Ok(None);
    }
    let first = match thread.preview {
        None => base_name(&thread.cwd),
        Some(first) if first.is_empty() => pasted.to_owned(),
        Some(first) => first,
    };
    let title = one_line(&first, MAX_TITLE);
    Ok((!title.is_empty()).then_some(title))
}

/// Deletes one, for which Linux runs. A turn that goes on in it, or a tab that has it open here,
/// is ended first where the person agreed to it.
pub(super) async fn delete(
    daemon: &Daemon,
    id: InstanceId,
    session: String,
    stop: bool,
) -> Result<ConversationDeleted, ApiError> {
    let session = &daemon.chat.id_now(id, session);
    let ours = daemon.chat.live_session(id, session);
    let is_open = ours.as_ref().is_some_and(|live| runs(live));
    if !stop && (is_open || daemon.codex.is_at_work(id, session).await?) {
        return Err(in_use("linux"));
    }
    let has_ended_ours = ours.is_some();
    if let Some(live) = ours {
        // Else it would be taken for a break, and opened again.
        daemon.chat.end_and_remove(&live).await;
        index::changed(daemon, id);
    }
    let was_there = match daemon.codex.delete_thread(id, session).await? {
        Removed::Gone { was_there } => was_there,
        Removed::KeptForForks => {
            tracing::info!(instance = %id, "took a conversation with Codex off the list that its forks still need");
            return Ok(ConversationDeleted {
                removed: 0,
                is_kept_for_forks: true,
            });
        }
    };
    if !was_there && !has_ended_ours {
        return Err(ApiError::not_found("conversation", session));
    }
    tracing::info!(instance = %id, "deleted a conversation with Codex");
    Ok(ConversationDeleted {
        removed: u32::from(was_there),
        is_kept_for_forks: false,
    })
}

/// Codex has `session` no more, for good: what the app kept beside it goes, and every window
/// hears. Whether there was anything.
pub(crate) async fn forget(
    daemon: &Daemon,
    id: InstanceId,
    session: &str,
) -> Result<bool, ApiError> {
    let gone = session.to_owned();
    let (was_listed, was_linked, was_labelled) = daemon
        .store
        .call(move |store| {
            Ok((
                store.forget_codex_thread(id, &gone)?,
                store.forget_conversation_links(id, &gone)?,
                store.forget_conversation(id, &gone)?,
            ))
        })
        .await?;
    super::between::forget(daemon, id, HashSet::from([session.to_owned()])).await;
    if was_labelled {
        labels::changed(daemon, id).await?;
    }
    if was_listed || was_linked {
        index::changed(daemon, id);
    }
    Ok(was_listed || was_linked || was_labelled)
}
