//! Whom a conversation is with, between the two crates that say it: the chat contract, which the
//! phone builds without the model, and the model. Converted here and nowhere else.

use crate::chat;
use crate::error::{ApiError, ErrorCode};

/// What the chat contract's `provider` is here; `None` for one this build does not know.
pub fn known(provider: chat::Provider) -> Option<cm_model::Provider> {
    match provider {
        chat::Provider::Claude => Some(cm_model::Provider::Claude),
        chat::Provider::Codex => Some(cm_model::Provider::Codex),
        chat::Provider::Unknown => None,
    }
}

/// `provider` as the chat contract writes it.
pub fn wire(provider: cm_model::Provider) -> chat::Provider {
    match provider {
        cm_model::Provider::Claude => chat::Provider::Claude,
        cm_model::Provider::Codex => chat::Provider::Codex,
    }
}

/// Refuses what needs `provider` in an account that does not have it.
pub fn missing(provider: cm_model::Provider) -> ApiError {
    ApiError::new(
        ErrorCode::ProviderMissing,
        format!("the account does not have {}", provider.name()),
    )
    .with_param("provider", provider.name())
}

/// Lets through what needs `provider` where `account` has it.
pub fn require(account: &cm_model::Instance, provider: cm_model::Provider) -> Result<(), ApiError> {
    if account.has(provider) {
        Ok(())
    } else {
        Err(missing(provider))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_provider_is_the_same_word_on_both_sides() {
        for provider in cm_model::Provider::ALL {
            assert_eq!(known(wire(provider)), Some(provider));
            assert_eq!(
                serde_json::to_value(wire(provider)).unwrap(),
                provider.as_str()
            );
        }
        assert_eq!(known(chat::Provider::Unknown), None);
        assert_eq!(
            wire(cm_model::Provider::default()),
            chat::Provider::default()
        );
    }

    #[test]
    fn a_missing_one_is_named_as_people_read_it() {
        let refused = missing(cm_model::Provider::Codex);
        assert_eq!(refused.code, ErrorCode::ProviderMissing);
        assert_eq!(refused.param("provider"), Some("Codex"));
    }
}
