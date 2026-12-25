//! Which of Claude and Codex an account has: `cm edit --add` gives it one, and `cm edit --remove`
//! takes one out again, which asks first as `cm delete` does.

use cm_model::{Instance, Provider};
use cm_proto::{
    AddProvider, ApiError, CodexSetup, ErrorCode, InstanceState, InstanceView, RemoveProvider,
    SetupState, method, provider,
};

use super::account_archive::can_ask;
use crate::app::{App, Failure};
use crate::i18n::Texts;
use crate::output::{DIM, print_hint};
use crate::terminal::prompt_line;

/// What `cm edit` does about one of them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Add(Provider),
    /// What the person keeps with it stays in the account: only the app deletes that as well.
    Remove {
        provider: Provider,
        /// The command that goes with it, as `--confirm` says; without it the person is asked.
        confirm: Option<String>,
    },
}

/// Carries `change` out and says what comes next.
pub(super) async fn change(
    app: &mut App,
    account: &InstanceView,
    change: Change,
) -> Result<(), Failure> {
    match change {
        Change::Add(provider) => add(app, account, provider).await,
        Change::Remove { provider, confirm } => remove(app, account, provider, confirm).await,
    }
}

async fn add(app: &mut App, account: &InstanceView, provider: Provider) -> Result<(), Failure> {
    let request = AddProvider {
        instance: account.instance.id.to_string(),
        provider,
    };
    // Also where the account has it: what could not be installed is tried again.
    let now = app.call::<method::InstanceAddProvider>(request).await?;
    let manager = app.manager_command().await;
    let texts = app.texts();
    let had_it = account.instance.has(provider);
    let done = if had_it {
        "edit.added_already"
    } else {
        "edit.added"
    };
    println!("{}", about(texts, done, &now.instance, provider));
    if let Some(key) = installation(&now, provider, had_it) {
        say(texts.get(key));
    }
    let number = now.instance.slot.get();
    say(&texts.format(
        "edit.sign_in",
        &[
            ("manager", &manager),
            ("provider", &provider),
            ("number", &number),
        ],
    ));
    Ok(())
}

async fn remove(
    app: &mut App,
    account: &InstanceView,
    provider: Provider,
    confirm: Option<String>,
) -> Result<(), Failure> {
    // The daemon says why, and not whom it is about.
    let named = |error: ApiError| Failure::Api(error.with_param("provider", provider.name()));
    let instance = &account.instance;
    // Nobody is asked to confirm what cannot be done.
    provider::require(instance, provider)?;
    let mut others = Provider::ALL.into_iter().filter(|other| *other != provider);
    if !others.any(|other| instance.has(other)) {
        let only = ApiError::invalid_request("an account has Claude, Codex, or both");
        return Err(named(only.with_param("reason", "only_provider")));
    }
    let texts = app.texts();
    confirmed(texts, account, provider, confirm)?;
    print_hint(&about(texts, "edit.removing", instance, provider));
    let request = RemoveProvider {
        instance: instance.id.to_string(),
        provider,
        deletes_records: false,
    };
    let removed = app.call::<method::InstanceRemoveProvider>(request).await;
    let now = removed.map_err(|failure| match failure {
        Failure::Api(error) => named(error),
        other => other,
    })?;
    let manager = app.manager_command().await;
    let number = now.instance.slot.get();
    println!("{}", about(texts, "edit.removed", &now.instance, provider));
    say(&texts.format(
        "edit.removed_kept",
        &[
            ("manager", &manager),
            ("provider", &provider),
            ("number", &number),
        ],
    ));
    Ok(())
}

/// Has the person type the command that goes with `provider`, unless `confirm` says it already.
fn confirmed(
    texts: Texts,
    account: &InstanceView,
    provider: Provider,
    confirm: Option<String>,
) -> Result<(), Failure> {
    let command = account.instance.slot.command(provider);
    let typed = match confirm {
        Some(typed) => typed,
        None if can_ask() => prompt_line(&question(texts, account, provider))
            .map_err(|error| Failure::Message(error.to_string()))?,
        None => {
            return Err(Failure::Message(texts.format(
                "edit.remove_needs_confirm",
                &[("provider", &provider.name()), ("command", &command)],
            )));
        }
    };
    if typed.trim() == command {
        return Ok(());
    }
    let error = ApiError::new(
        ErrorCode::ConfirmationMismatch,
        "the confirmation does not match the command that goes",
    );
    Err(Failure::Api(error.with_param("expected", command)))
}

/// What goes and what stays, in the app's words, and what to type.
fn question(texts: Texts, account: &InstanceView, provider: Provider) -> String {
    let instance = &account.instance;
    let named = |key: &str| about(texts, key, instance, provider);
    let mut lines = vec![
        named("providers.remove.title"),
        named(&format!("providers.remove.stays.{provider}")),
        named("edit.remove_records"),
        named("providers.remove.endsOpen"),
    ];
    if account.status.state != InstanceState::Running {
        lines.push(named("providers.remove.startsFirst"));
    }
    let command = instance.slot.command(provider);
    lines.push(texts.format("edit.remove_prompt", &[("command", &command)]));
    lines.join("\n")
}

/// How far its installation is; nothing about what a stopped account had before.
fn installation(account: &InstanceView, provider: Provider, had_it: bool) -> Option<&'static str> {
    let status = &account.status;
    let is_up = matches!(
        status.state,
        InstanceState::Starting { .. } | InstanceState::Running
    );
    let is_there = match provider {
        Provider::Claude => status.setup == Some(SetupState::Done),
        Provider::Codex => {
            let codex = status.codex.as_ref();
            codex.is_some_and(|codex| codex.setup == CodexSetup::Ready)
        }
    };
    match (is_up, had_it) {
        (true, true) if is_there => Some("edit.installed"),
        (true, _) => Some("edit.installing"),
        (false, true) => None,
        (false, false) => Some("edit.installs_at_start"),
    }
}

fn about(texts: Texts, key: &str, account: &Instance, provider: Provider) -> String {
    texts.format(
        key,
        &[("name", &account.name), ("provider", &provider.name())],
    )
}

fn say(text: &str) {
    anstream::println!("{DIM}{text}{DIM:#}");
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_model::Language;
    use serde_json::Value;

    use super::*;

    fn app_words(language: Language) -> Value {
        let source = match language {
            Language::En => {
                include_str!("../../../../apps/desktop/src/i18n/locales/en/providers.json")
            }
            Language::ZhTw => {
                include_str!("../../../../apps/desktop/src/i18n/locales/zh-TW/providers.json")
            }
            Language::ZhCn => {
                include_str!("../../../../apps/desktop/src/i18n/locales/zh-CN/providers.json")
            }
            Language::Ja => {
                include_str!("../../../../apps/desktop/src/i18n/locales/ja/providers.json")
            }
        };
        serde_json::from_str(source).unwrap()
    }

    /// Kept under the app's own keys, which is how this finds them there.
    #[test]
    fn what_the_app_says_about_a_removal_is_said_here_word_for_word() {
        let source = include_str!("../../locales/en.json");
        let ours: BTreeMap<String, String> = serde_json::from_str(source).unwrap();
        let shared = ours.keys().filter(|key| key.starts_with("providers."));
        let shared: Vec<_> = shared.collect();
        assert_eq!(shared.len(), 14);
        for &language in Language::ALL {
            let app = app_words(language);
            for key in &shared {
                let said = app.pointer(&format!("/{}", key.replace('.', "/")));
                let said = said.and_then(Value::as_str);
                let said = said.map(|said| said.replace('’', "'"));
                let here = Texts::new(language).get(key).to_owned();
                assert_eq!(Some(here), said, "{language} {key}");
            }
        }
    }
}
