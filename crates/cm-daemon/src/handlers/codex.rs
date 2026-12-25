//! `instance.addProvider`, `instance.removeProvider` and `codex.*`: which of Claude and Codex an
//! account has, and its Codex's sign-in. The first two the person may ask for at the command line
//! as well, everything else only in the app's own windows.

use cm_model::{Instance, Provider};
use cm_proto::{
    AddProvider, ApiError, BrowserStatus, ClientKind, CodexModels, CodexStatus, Event,
    InstanceTarget, InstanceView, RemoveProvider, SignInToCodex, provider,
};

use crate::codex::{self, CodexAccounts};
use crate::daemon::Daemon;
use crate::providers::{claude, ensure_other};
use crate::resolve;
use crate::views::instance_view;

pub(crate) async fn add_provider(
    daemon: &Daemon,
    client: ClientKind,
    params: AddProvider,
) -> Result<InstanceView, ApiError> {
    person_only(client)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let instance = match params.provider {
        Provider::Claude => claude::add(daemon, instance.id).await?,
        Provider::Codex => codex::add(daemon, instance.id).await?,
    };
    Ok(tell(daemon, instance).await)
}

pub(crate) async fn remove_provider(
    daemon: &Daemon,
    client: ClientKind,
    params: RemoveProvider,
) -> Result<InstanceView, ApiError> {
    person_only(client)?;
    if params.deletes_records {
        // Only the app says what is gone for good before it asks for that.
        app_only(client)?;
    }
    let instance = resolve::instance(daemon, &params.instance).await?;
    if !instance.has(params.provider) {
        return Err(provider::missing(params.provider));
    }
    ensure_other(&instance, params.provider)?;
    let instance = match params.provider {
        Provider::Claude => claude::remove(daemon, &instance, params.deletes_records).await?,
        Provider::Codex => codex::remove(daemon, &instance, params.deletes_records).await?,
    };
    Ok(tell(daemon, instance).await)
}

/// The account as it is now, which every window hears of.
async fn tell(daemon: &Daemon, instance: Instance) -> InstanceView {
    let view = instance_view(daemon, instance).await;
    let changed = Event::InstanceChanged(Box::new(view.clone()));
    daemon.events.publish(changed);
    view
}

pub(crate) async fn sign_in(
    daemon: &Daemon,
    client: ClientKind,
    params: SignInToCodex,
) -> Result<CodexStatus, ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    daemon.codex.sign_in(&instance, params.way).await
}

pub(crate) async fn open_sign_in_page(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<BrowserStatus, ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    daemon.codex.open_sign_in_page(instance.id)
}

pub(crate) async fn cancel_sign_in(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<(), ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    daemon.codex.cancel_sign_in(instance.id).await
}

pub(crate) async fn sign_out(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<CodexStatus, ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    daemon.codex.sign_out(instance.id).await
}

pub(crate) async fn refresh(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<CodexStatus, ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    daemon.codex.refresh(instance.id).await
}

pub(crate) async fn models(
    daemon: &Daemon,
    client: ClientKind,
    params: InstanceTarget,
) -> Result<CodexModels, ApiError> {
    let instance = with_codex(daemon, client, &params.instance).await?;
    Ok(daemon.codex.models(instance.id))
}

/// The account a `codex.*` request is about, which has Codex.
pub(super) async fn with_codex(
    daemon: &Daemon,
    client: ClientKind,
    reference: &str,
) -> Result<Instance, ApiError> {
    app_only(client)?;
    let instance = resolve::instance(daemon, reference).await?;
    if !instance.has(Provider::Codex) {
        return Err(provider::missing(Provider::Codex));
    }
    Ok(instance)
}

/// The app's windows and the command line; no plugin is the person.
fn person_only(client: ClientKind) -> Result<(), ApiError> {
    match client {
        ClientKind::Cli | ClientKind::Gui => Ok(()),
        ClientKind::Plugin => Err(ApiError::invalid_request("only the person may do this")),
    }
}

fn app_only(client: ClientKind) -> Result<(), ApiError> {
    if client == ClientKind::Gui {
        return Ok(());
    }
    Err(ApiError::invalid_request(
        "only the app's windows may do this",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_the_person_and_no_window_and_a_plugin_is_neither() {
        for (client, is_person, is_window) in [
            (ClientKind::Gui, true, true),
            (ClientKind::Cli, true, false),
            (ClientKind::Plugin, false, false),
        ] {
            assert_eq!(person_only(client).is_ok(), is_person, "{client:?}");
            assert_eq!(app_only(client).is_ok(), is_window, "{client:?}");
        }
    }
}
