//! `conversations.labels`, `conversations.rename` and `conversations.pin`: the titles the person
//! gives an account's conversations and which of them stay at the top of its list. Kept in the
//! store by the conversation's id; Claude Code's own files are never written for them, and Codex
//! is told of the titles (`codex`).

use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{
    ApiError, ConversationLabel, ConversationLabels, Event, InstanceTarget, MAX_CONVERSATION_TITLE,
    PinConversation, RenameConversation,
};
use cm_store::ConversationLabelRecord;
use jiff::Timestamp;

use super::is_session;
use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn labels(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ConversationLabels, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    read(daemon, instance.id).await
}

pub(crate) async fn rename(
    daemon: &Daemon,
    params: RenameConversation,
) -> Result<ConversationLabels, ApiError> {
    let session = checked_session(params.session)?;
    let title = checked_title(params.title)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let is_named = title.is_some();
    match daemon.chat.provider_of(id, &session).await {
        Provider::Claude => {
            let chats = Arc::clone(&daemon.chat);
            daemon
                .store
                .call(move |store| {
                    let session = chats.id_now(id, session);
                    store.set_conversation_title(id, &session, title.as_deref(), Timestamp::now())
                })
                .await?;
        }
        Provider::Codex => super::codex::rename(daemon, id, session, title).await?,
    }
    tracing::info!(instance = %id, is_named, "renamed a conversation");
    changed(daemon, id).await
}

pub(crate) async fn pin(
    daemon: &Daemon,
    params: PinConversation,
) -> Result<ConversationLabels, ApiError> {
    let session = checked_session(params.session)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let is_pinned = params.pinned;
    let chats = Arc::clone(&daemon.chat);
    daemon
        .store
        .call(move |store| {
            let session = chats.id_now(id, session);
            store.set_conversation_pinned(id, &session, is_pinned, Timestamp::now())
        })
        .await?;
    tracing::info!(instance = %id, is_pinned, "pinned or unpinned a conversation");
    changed(daemon, id).await
}

/// The conversation that went by `former` goes by `session` from now on: its title and its pin
/// go along. Whoever gives it one at that very moment by its former id writes before this, or
/// finds the new one (`ChatService::id_now`): the store takes one at a time.
pub(crate) async fn carry(
    daemon: &Daemon,
    id: InstanceId,
    former: &str,
    session: &str,
) -> Result<(), ApiError> {
    let (left, now) = (former.to_owned(), session.to_owned());
    let is_labelled = daemon
        .store
        .call(move |store| store.carry_conversation_label(id, &left, &now, Timestamp::now()))
        .await?;
    if !is_labelled {
        return Ok(());
    }
    match daemon.chat.provider_of(id, session).await {
        Provider::Claude => {}
        Provider::Codex => daemon.codex.renamed(id, session),
    }
    changed(daemon, id).await.map(drop)
}

/// The account's labels as they are now, told to every window.
pub(crate) async fn changed(
    daemon: &Daemon,
    id: InstanceId,
) -> Result<ConversationLabels, ApiError> {
    let labels = read(daemon, id).await?;
    daemon
        .events
        .publish(Event::ConversationLabelsChanged(labels.clone()));
    Ok(labels)
}

async fn read(daemon: &Daemon, id: InstanceId) -> Result<ConversationLabels, ApiError> {
    let records = daemon
        .store
        .call(move |store| store.conversation_labels(id))
        .await?;
    Ok(ConversationLabels {
        instance: id,
        labels: records.into_iter().map(view).collect(),
    })
}

fn view(record: ConversationLabelRecord) -> ConversationLabel {
    ConversationLabel {
        session: record.session,
        title: record.title,
        pinned: record.pinned_at.is_some(),
    }
}

/// The session id as Claude Code writes it (lowercase), so that a differently spelled one finds
/// the same conversation open, on a case-insensitive disk too.
pub(super) fn checked_session(session: String) -> Result<String, ApiError> {
    if is_session(&session) {
        Ok(session.to_ascii_lowercase())
    } else {
        Err(ApiError::invalid_request("not a conversation id").with_param("session", "invalid"))
    }
}

/// The title as kept: without blanks around it, none when nothing is left. One that is too long
/// or holds control characters (a line break included) is refused.
pub(super) fn checked_title(title: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(title) = title else {
        return Ok(None);
    };
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_CONVERSATION_TITLE {
        return Err(
            ApiError::invalid_request("the title is too long").with_param("title", "tooLong")
        );
    }
    if trimmed.chars().any(char::is_control) {
        return Err(
            ApiError::invalid_request("the title has control characters")
                .with_param("title", "invalid"),
        );
    }
    Ok(Some(trimmed.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_blanks_mean_the_automatic_one() {
        assert_eq!(
            checked_title(Some("  Fix the login  ".into())).unwrap(),
            Some("Fix the login".into())
        );
        assert_eq!(checked_title(Some(" \t ".into())).unwrap(), None);
        assert_eq!(checked_title(Some(String::new())).unwrap(), None);
        assert_eq!(checked_title(None).unwrap(), None);
        assert_eq!(
            checked_title(Some("修正登入錯誤".into())).unwrap(),
            Some("修正登入錯誤".into())
        );
    }

    #[test]
    fn long_titles_and_control_characters_are_refused() {
        let longest = "字".repeat(MAX_CONVERSATION_TITLE);
        assert_eq!(checked_title(Some(longest.clone())).unwrap(), Some(longest));
        let refused = checked_title(Some("字".repeat(MAX_CONVERSATION_TITLE + 1))).unwrap_err();
        assert_eq!(refused.param("title"), Some("tooLong"));
        for bad in ["two\nlines", "bell\u{7}", "tab\tinside"] {
            let refused = checked_title(Some(bad.into())).unwrap_err();
            assert_eq!(refused.param("title"), Some("invalid"), "{bad:?}");
        }
    }

    #[test]
    fn only_session_ids_name_a_conversation() {
        let id = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
        assert_eq!(checked_session(id.into()).unwrap(), id);
        assert_eq!(
            checked_session(id.to_ascii_uppercase()).unwrap(),
            id,
            "spelled as Claude Code writes it"
        );
        for bad in [
            "",
            "../x",
            "0b7c6f2e",
            "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f/..",
        ] {
            assert_eq!(
                checked_session(bad.into()).unwrap_err().param("session"),
                Some("invalid"),
                "{bad}"
            );
        }
    }
}
