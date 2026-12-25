//! Whom a conversation is with, Claude or Codex: settled once, as it starts, and never changed.
//! One taken up or forked stays with its own, a tab's is with whom its host was made for, and
//! any other with whom its start names, else with Claude where the account has it.

use cm_model::{InstanceId, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{ApiError, ErrorCode};

use super::archive::model_id;
use super::persist::SavedConversation;
use super::resume::Kept;
use super::service::{ChatService, Found};

/// What says whom a conversation that starts is with.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Said {
    /// Its start.
    pub(super) by_start: Option<Provider>,
    /// The saved conversation it takes up or forks.
    pub(super) by_saved: Option<Provider>,
    /// Its tab's host.
    pub(super) by_host: Option<Provider>,
}

impl Said {
    /// Whom it is with; `has` are those its account has, whom to begin with first.
    pub(super) fn settle(self, has: &[Provider], is_plugins: bool) -> Result<Provider, ApiError> {
        if let (Some(named), Some(own)) = (self.by_start, self.by_saved)
            && named != own
        {
            return Err(ApiError::invalid_request(format!(
                "the conversation is with {}, and stays with it",
                own.name()
            ))
            .with_param("reason", "other_provider")
            .with_param("field", "provider"));
        }
        let wanted = self.by_saved.or(self.by_start);
        if let (Some(wanted), Some(host)) = (wanted, self.by_host)
            && wanted != host
        {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "the chat host was made for a conversation with {}",
                    host.name()
                ),
            ));
        }
        let provider = wanted
            .or(self.by_host)
            .or_else(|| has.first().copied())
            .unwrap_or_default();
        if is_plugins && !provider.is_claude() {
            return Err(super::unsupported());
        }
        if !has.contains(&provider) {
            return Err(cm_proto::provider::missing(provider));
        }
        Ok(provider)
    }
}

impl ChatService {
    /// Whom `chat` is with, `found` being what the service has of it.
    pub(super) async fn whose(&self, chat: &ChatRef, found: &Found) -> Provider {
        match found {
            Found::Live(live) => live.host.provider,
            // `/clear` ended it, which only Claude's know.
            Found::Ended { .. } => Provider::Claude,
            Found::Closed => match self.history.provider_of(chat) {
                Some(provider) => provider,
                None => {
                    let instance = model_id(chat.instance);
                    self.provider_of(instance, &chat.session).await
                }
            },
        }
    }

    /// Whom `chat` is with, live or not.
    pub(crate) async fn provider_of_chat(&self, chat: &ChatRef) -> Provider {
        let chat = self.resolve(chat);
        self.whose(&chat, &self.find(&chat)).await
    }

    /// Whom `instance`'s saved conversation `session` is with: Codex where the account's Codex
    /// made or listed it or a host here ran it with Codex, else Claude.
    pub(crate) async fn provider_of(&self, instance: InstanceId, session: &str) -> Provider {
        let session = session.to_ascii_lowercase();
        if let Some(live) = self.live_session(instance, &session) {
            return live.host.provider;
        }
        let archive = &self.surroundings.archive;
        if archive.is_codex_thread(instance, &session).await {
            return Provider::Codex;
        }
        let accounts = |account| (self.surroundings.accounts)(account);
        let hosts = &self.surroundings.hosts;
        for view in hosts.list(Some(instance), accounts).await {
            if view.provider.is_claude() {
                continue;
            }
            let runs = view.chat.is_some_and(|chat| chat.session == session);
            if runs || self.keeps(&view.id, &session).await {
                return view.provider;
            }
        }
        Provider::Claude
    }

    /// Whether what `host` kept names `session`: one it ran before, or the one it forked.
    async fn keeps(&self, host: &str, session: &str) -> bool {
        let accounts = |account| (self.surroundings.accounts)(account);
        let Ok(host) = self.surroundings.hosts.get(host, accounts).await else {
            return false;
        };
        let kept = Kept::of(host).await;
        kept.is_some_and(|kept| names(kept.saved(), session))
    }
}

fn names(saved: &SavedConversation, session: &str) -> bool {
    saved.start.session() == session || saved.chats.iter().any(|chat| chat == session)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: &[Provider] = &[Provider::Claude, Provider::Codex];
    const CLAUDE: Option<Provider> = Some(Provider::Claude);
    const CODEX: Option<Provider> = Some(Provider::Codex);

    fn settle(
        by_start: Option<Provider>,
        by_saved: Option<Provider>,
        by_host: Option<Provider>,
        has: &[Provider],
    ) -> Result<Provider, String> {
        let said = Said {
            by_start,
            by_saved,
            by_host,
        };
        said.settle(has, false).map_err(|error| {
            let reason = error.param("reason").unwrap_or_default();
            format!("{} {reason}", error.code.as_str())
                .trim_end()
                .to_owned()
        })
    }

    #[test]
    fn a_new_one_is_with_whom_it_names_else_with_claude_where_there_is_one() {
        assert_eq!(settle(None, None, None, BOTH), Ok(Provider::Claude));
        assert_eq!(settle(CODEX, None, None, BOTH), Ok(Provider::Codex));
        assert_eq!(settle(CLAUDE, None, None, BOTH), Ok(Provider::Claude));
        let alone = &[Provider::Codex];
        assert_eq!(settle(None, None, None, alone), Ok(Provider::Codex));
    }

    #[test]
    fn a_saved_one_stays_with_its_own() {
        assert_eq!(settle(None, CODEX, None, BOTH), Ok(Provider::Codex));
        assert_eq!(settle(CODEX, CODEX, CODEX, BOTH), Ok(Provider::Codex));
        let other = Err("invalid_request other_provider".to_owned());
        assert_eq!(settle(CLAUDE, CODEX, None, BOTH), other);
        assert_eq!(settle(CODEX, CLAUDE, CLAUDE, BOTH), other);
    }

    #[test]
    fn a_tabs_is_with_whom_its_host_was_made_for() {
        assert_eq!(settle(None, None, CODEX, BOTH), Ok(Provider::Codex));
        assert_eq!(settle(CODEX, None, CODEX, BOTH), Ok(Provider::Codex));
        let conflict = Err("conflict".to_owned());
        assert_eq!(settle(CODEX, None, CLAUDE, BOTH), conflict);
        assert_eq!(settle(None, CODEX, CLAUDE, BOTH), conflict);
        assert_eq!(settle(None, CLAUDE, CODEX, BOTH), conflict);
    }

    #[test]
    fn the_account_has_to_have_whom_it_is_with() {
        let missing = Err("provider_missing".to_owned());
        assert_eq!(settle(CODEX, None, None, &[Provider::Claude]), missing);
        assert_eq!(settle(None, CODEX, None, &[Provider::Claude]), missing);
        assert_eq!(settle(CLAUDE, None, None, &[Provider::Codex]), missing);
    }

    #[test]
    fn a_plugins_is_with_claude_alone() {
        let new = Said::default();
        assert_eq!(new.settle(BOTH, true), Ok(Provider::Claude));
        let named = Said {
            by_start: CODEX,
            ..new
        };
        for refused in [
            named.settle(BOTH, true).unwrap_err(),
            named.settle(&[Provider::Claude], true).unwrap_err(),
            new.settle(&[Provider::Codex], true).unwrap_err(),
        ] {
            assert_eq!(refused.param("reason"), Some("unsupported"));
        }
    }
}
