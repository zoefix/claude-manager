//! The hosts the service makes for conversations a phone starts. No tab of the app shows them:
//! the app's list does, its preview watches them, and the app may take one up as a tab, whose
//! record it then writes. Until it does, the service removes such a host once it let its
//! conversation go (ended, and nobody watched for [`super::service::ENDED_KEPT`]), so that hosts
//! no window will ever end do not fill the daemon's room for chats. One a restart ended stays
//! for the app's [繼續] until the hosts' own retention removes it.

use std::sync::Arc;

use cm_model::Provider;
use cm_proto::chat::StartChat;
use cm_proto::{ApiError, ChatRecord};

use super::service::ChatService;
use crate::chat_host::Host;

/// What a host's record holds while it is the service's own; the app's records are `{v, tab}`.
const MADE_FOR: &str = "madeFor";
const PHONE: &str = "phone";
/// What the app's record of a tab says when the tab took up a host made for a phone.
const ORIGIN: &str = "origin";

pub(super) fn record() -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: PHONE }))
}

/// Whether `host` is still one the service made for a phone.
pub(crate) fn is_own(host: &Host) -> bool {
    is_made_for_phone(&host.lock().record)
}

fn is_made_for_phone(record: &ChatRecord) -> bool {
    record.0.get(MADE_FOR).and_then(|made| made.as_str()) == Some(PHONE)
}

/// Whether a phone started the conversation of the host with `record`: the service's own host,
/// or one a tab took up from it (the app's record then says `"origin": "phone"`).
pub(crate) fn is_from_phone(record: &ChatRecord) -> bool {
    is_made_for_phone(record)
        || record.0.get(ORIGIN).and_then(|origin| origin.as_str()) == Some(PHONE)
}

/// Whether a tab of the app shows the host with `record`: none the service made itself, for a
/// phone, a plugin, a sub-session or a team.
pub(super) fn is_tabs(record: &ChatRecord) -> bool {
    !record.0.get(MADE_FOR).is_some_and(|made| made.is_string())
}

impl ChatService {
    /// A new host for a phone's or a plugin's `start` (`record` says which), in a folder shared
    /// with its account.
    pub(super) async fn own_host(
        &self,
        start: &StartChat,
        provider: Provider,
        record: ChatRecord,
    ) -> Result<Arc<Host>, ApiError> {
        let instance = cm_model::InstanceId::from(start.instance.as_uuid());
        let cwd = self
            .surroundings
            .archive
            .start_folder(instance, &start.folder)
            .await?;
        let made = self
            .surroundings
            .hosts
            .create(
                instance,
                provider,
                cwd,
                record,
                cm_proto::VERSION.to_owned(),
            )
            .await?;
        self.surroundings
            .hosts
            .get(&made.id, |account| (self.surroundings.accounts)(account))
            .await
    }

    /// The runner of `host` was let go: a host of the service's own goes with it.
    pub(super) async fn let_go(&self, host: &Arc<Host>) {
        if crate::chat_host::team_owned::is_teams(&host.lock().record) {
            self.surroundings.hosts.remove(host).await;
            return;
        }
        if is_own(host) {
            tracing::info!(host = %host.id, "removed the host of a conversation a phone started");
            self.surroundings.hosts.remove(host).await;
        } else if super::plugin_chats::is_plugins(&host.lock().record) {
            tracing::info!(host = %host.id, "removed the host of a conversation a plugin started");
            self.surroundings.hosts.remove(host).await;
        } else if super::sub_sessions::is_made_for_sub_session(&host.lock().record) {
            tracing::info!(host = %host.id, "removed the host of a sub-session no window took up");
            self.surroundings.hosts.remove(host).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_records_are_never_taken_for_the_services_own() {
        assert_eq!(
            record().0.get(MADE_FOR).and_then(|made| made.as_str()),
            Some(PHONE)
        );
        let app = serde_json::json!({"v": 1, "tab": {"id": "t1"}, "madeFor": null});
        assert_ne!(
            app.get(MADE_FOR).and_then(|made| made.as_str()),
            Some(PHONE)
        );
        assert!(is_tabs(&ChatRecord(app)) && !is_tabs(&record()));
        assert!(!is_tabs(&crate::chat_host::team_owned::record("g1", "o1")));
    }

    #[test]
    fn a_tab_that_took_up_a_phones_conversation_still_says_where_it_came_from() {
        assert!(is_from_phone(&record()));
        let taken = ChatRecord(serde_json::json!({"v": 1, "tab": {"id": "t1"}, "origin": "phone"}));
        assert!(is_from_phone(&taken));
        let own = ChatRecord(serde_json::json!({"v": 1, "tab": {"id": "t1"}}));
        assert!(!is_from_phone(&own));
    }
}
