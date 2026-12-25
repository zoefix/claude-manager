//! The `chatHost.*` methods.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, ChatHost, ChatHostImage, ChatHostImageAdded, ChatHostImageTarget, ChatHostQuery,
    ChatHostTarget, ChatRecord, ErrorCode, NewChatHost, PutChatHostImage, UpdateChatHost,
};
use jiff::Timestamp;

use super::batches::{self, Place};
use super::host::Host;
use super::images::{self, StoredImage};
use super::limits::{self, MAX_CWD_LEN};
use super::registry::unknown;
use super::store;
use super::team_owned;
use crate::daemon::Daemon;
use crate::handlers::folders;
use crate::resolve;

/// A client's record. One marked as a team's would count against no limit and show in no list:
/// the daemon alone makes those.
fn check_clients(record: &ChatRecord) -> Result<(), ApiError> {
    limits::check_record(record)
        .map_err(|refused| ApiError::invalid_request(refused.to_string()))?;
    if team_owned::is_teams(record) {
        return Err(ApiError::invalid_request(
            "a team's chat is made by Claude Manager",
        ));
    }
    Ok(())
}

/// Whether an account still exists, for hosts kept across its deletion or a restore.
pub(crate) fn accounts(daemon: &Daemon) -> impl Fn(cm_model::InstanceId) -> bool + '_ {
    |instance| daemon.instances.get(instance).is_some()
}

pub(crate) async fn host(daemon: &Daemon, id: &str) -> Result<Arc<Host>, ApiError> {
    if id.len() > 64 {
        return Err(ApiError::invalid_request("the chat host id is too long"));
    }
    daemon.chat_hosts.get(id, accounts(daemon)).await
}

pub(crate) async fn list(
    daemon: &Daemon,
    params: ChatHostQuery,
) -> Result<Vec<ChatHost>, ApiError> {
    let after = params.after.as_deref().map(Place::parse).transpose()?;
    let instance = match &params.instance {
        Some(reference) => Some(resolve::instance(daemon, reference).await?.id),
        None => None,
    };
    let kept = daemon.chat_hosts.listed(instance, accounts(daemon)).await;
    let mut hosts = batches::answer(&kept, after.as_ref(), batches::MAX_ANSWER_BYTES);
    for host in hosts.iter_mut().filter(|host| host.is_blank) {
        host.is_blank = !is_labelled(daemon, host).await;
    }
    Ok(hosts)
}

/// Whether the person named or pinned the host's conversation, or that cannot be told.
async fn is_labelled(daemon: &Daemon, host: &ChatHost) -> bool {
    let Some(ChatRef { instance, session }) = host.chat.clone() else {
        return false;
    };
    let account = cm_model::InstanceId::from(instance.as_uuid());
    let labels = daemon
        .store
        .call(move |store| store.conversation_labels(account))
        .await;
    labels.map_or(true, |labels| {
        labels.iter().any(|label| label.session == session)
    })
}

pub(crate) async fn create(
    daemon: &Daemon,
    params: NewChatHost,
    client_version: &str,
) -> Result<ChatHost, ApiError> {
    let app_version = limits::app_version(client_version)
        .ok_or_else(|| ApiError::invalid_request("the client's version can't be kept"))?;
    check_clients(&params.record)?;
    if params.cwd.len() > MAX_CWD_LEN {
        return Err(ApiError::invalid_request("the folder path is too long"));
    }
    let instance = resolve::instance(daemon, &params.instance).await?;
    let provider = params.provider.unwrap_or(instance.default_provider());
    if !instance.has(provider) {
        return Err(cm_proto::provider::missing(provider));
    }
    let cwd = folders::require_shared(daemon, &instance, &params.cwd).await?;
    daemon
        .chat_hosts
        .create(instance.id, provider, cwd, params.record, app_version)
        .await
}

pub(crate) async fn update(daemon: &Daemon, params: UpdateChatHost) -> Result<ChatHost, ApiError> {
    check_clients(&params.record)?;
    if crate::chat::plugin_chats::is_plugins(&params.record)
        && daemon.chat.is_taken_over_in(&params.host)
    {
        return Err(ApiError::invalid_request(
            "the person sent something in this conversation: it is theirs, and goes back to no plugin",
        )
        .with_param("reason", "taken_over"));
    }
    let host = host(daemon, &params.host).await?;
    let _saving = host.saving.lock().await;
    let saved = {
        let state = host.lock();
        if state.is_removed {
            return Err(unknown(&host.id));
        }
        if state.revision != params.revision {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the chat host changed since that revision",
            )
            .with_param("revision", state.revision));
        }
        let mut saved = host.saved(&state);
        saved.record = params.record;
        saved.revision = state.revision.wrapping_add(1);
        saved.touched_at = Timestamp::now();
        saved
    };
    write(&daemon.chat_hosts.root, &saved).await?;
    let mut state = host.lock();
    state.take_record(saved);
    host.publish(&state);
    Ok(host.view_of(&state))
}

/// Saves when a window attached, so the host counts as touched across restarts.
pub(crate) async fn touched(daemon: &Daemon, host: &Host) {
    let _saving = host.saving.lock().await;
    let saved = {
        let state = host.lock();
        if state.is_removed {
            return;
        }
        host.saved(&state)
    };
    if let Err(error) = write(&daemon.chat_hosts.root, &saved).await {
        tracing::warn!(host = %host.id, code = %error.code, "could not note that a chat was attached");
    }
}

async fn write(root: &std::path::Path, saved: &store::Saved) -> Result<(), ApiError> {
    let (root, saved) = (root.to_path_buf(), saved.clone());
    tokio::task::spawn_blocking(move || store::save(&root, &saved))
        .await
        .map_err(|error| crate::errors::internal("could not keep a chat", &error))?
        .map_err(|error| crate::errors::internal("could not keep a chat", &error))
}

pub(crate) async fn end(daemon: &Daemon, params: ChatHostTarget) -> Result<(), ApiError> {
    let host = host(daemon, &params.host).await?;
    daemon.chat_hosts.remove(&host).await;
    Ok(())
}

pub(crate) async fn put_image(
    daemon: &Daemon,
    params: PutChatHostImage,
) -> Result<ChatHostImageAdded, ApiError> {
    let (bytes, kind) = images::decode(&params.data)?;
    drop(params.data);
    let host = host(daemon, &params.host).await?;
    let _changing = daemon.chat_hosts.changes.lock().await;
    // A removal waits for this before it deletes the folder.
    let _saving = host.saving.lock().await;
    let all_bytes = daemon.chat_hosts.image_bytes();
    {
        let state = host.lock();
        if state.is_removed {
            return Err(unknown(&host.id));
        }
        images::fits(&state.images, all_bytes, bytes.len() as u64)?;
    }
    let folder = host.folder.clone();
    let image = tokio::task::spawn_blocking(move || images::write(&folder, &bytes, kind))
        .await
        .map_err(|error| crate::errors::internal("could not keep an image", &error))?
        .map_err(|error| crate::errors::internal("could not keep an image", &error))?;
    let added = ChatHostImageAdded {
        id: image.id.clone(),
        media_type: kind.media_type().to_owned(),
    };
    host.lock().images.push(image);
    Ok(added)
}

fn find(host: &Host, image: &str) -> Result<StoredImage, ApiError> {
    host.lock()
        .images
        .iter()
        .find(|kept| kept.id == image)
        .cloned()
        .ok_or_else(|| {
            let reference = if limits::is_id(image) { image } else { "?" };
            ApiError::not_found("image", reference)
        })
}

pub(crate) async fn image(
    daemon: &Daemon,
    params: ChatHostImageTarget,
) -> Result<ChatHostImage, ApiError> {
    let host = host(daemon, &params.host).await?;
    let image = find(&host, &params.image)?;
    let folder = host.folder.clone();
    let kept = image.clone();
    let bytes = tokio::task::spawn_blocking(move || images::read(&folder, &kept))
        .await
        .map_err(|error| crate::errors::internal("could not read an image", &error))?
        .map_err(|error| crate::errors::internal("could not read an image", &error))?;
    Ok(ChatHostImage {
        id: image.id,
        media_type: image.kind.media_type().to_owned(),
        data: STANDARD.encode(bytes),
    })
}

pub(crate) async fn drop_image(
    daemon: &Daemon,
    params: ChatHostImageTarget,
) -> Result<(), ApiError> {
    let host = host(daemon, &params.host).await?;
    let _changing = daemon.chat_hosts.changes.lock().await;
    let _saving = host.saving.lock().await;
    let image = find(&host, &params.image)?;
    let folder = host.folder.clone();
    let kept = image.clone();
    tokio::task::spawn_blocking(move || images::remove(&folder, &kept))
        .await
        .map_err(|error| crate::errors::internal("could not remove an image", &error))?
        .map_err(|error| crate::errors::internal("could not remove an image", &error))?;
    host.lock().images.retain(|kept| kept.id != image.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_client_cannot_make_a_chat_count_as_a_teams() {
        assert!(check_clients(&ChatRecord(json!({"madeFor": "phone"}))).is_ok());
        let claimed = team_owned::member_record("gab123", "oab123", "tab123");
        assert!(check_clients(&claimed).is_err());
        assert!(check_clients(&ChatRecord(json!({"madeFor": "team"}))).is_err());
    }
}
