//! `accounts.*`: what the install scripts of an account's packages printed, the organizations of
//! its sign-ins and who uses its Codex are not a plugin's to read, plugins add accounts only up to
//! a limit and without Codex, and some of an account's settings are the person's alone.

use cm_plugin_channel::ApiError;
use cm_proto::method::{
    InstanceCreate, InstanceGet, InstanceList, InstanceStop, InstanceStopAll, InstanceUpdate,
};
use cm_proto::{
    CodexSetup, InstancePatch, InstanceQuota, InstanceStatus, InstanceTarget, InstanceView,
};
use serde_json::Value;

use super::{Call, cut, refused};

/// Plugins add an account only while there are fewer than this many.
pub(super) const MAX_ACCOUNTS: usize = 10;

pub(super) fn cut_status(status: &mut InstanceStatus) {
    for package in &mut status.receiver_plugins {
        package.detail = None;
    }
    // Which organization each sign-in belongs to is the person's (`docs/cross-account.md`).
    if let Some(engines) = &mut status.engines {
        engines.cli.organization = None;
        engines.desktop.organization = None;
    }
    if let Some(codex) = &mut status.codex {
        crate::codex::make_nameless(codex);
        if let CodexSetup::Failed { error } = &mut codex.setup {
            error.params.remove("detail");
        }
    }
}

pub(super) fn cut_view(view: &mut InstanceView) {
    cut_status(&mut view.status);
}

/// A method that answers with one account.
pub(super) async fn account(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_view)
}

/// A method that answers with how an account stands, such as `accounts.start`.
pub(super) async fn status(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_status)
}

/// Which plan somebody pays for, or whose company does, is the person's, as it is in the account's
/// status.
pub(super) async fn quota(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |quota: &mut InstanceQuota| {
        if let Some(codex) = &mut quota.codex {
            codex.plan = None;
            codex.is_workspace_limit = false;
        }
    })
}

pub(super) async fn accounts(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(
        call.daemon(params).await?,
        |views: &mut Vec<InstanceView>| {
            views.iter_mut().for_each(cut_view);
        },
    )
}

pub(super) async fn create(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let new = super::params::<InstanceCreate>(&params)?;
    if !new.sync_host_sessions {
        return Err(only_the_person("syncHostSessions"));
    }
    if new
        .claude_version
        .as_deref()
        .is_some_and(|version| version != "latest")
    {
        return Err(only_the_person("claudeVersion"));
    }
    if new.has_codex {
        return Err(only_the_person("hasCodex"));
    }
    let accounts = call.ask::<InstanceList>(&()).await?;
    if accounts.len() >= MAX_ACCOUNTS {
        return Err(refused(
            "too_many_accounts",
            None,
            format!("plugins add accounts only while there are fewer than {MAX_ACCOUNTS}"),
        ));
    }
    cut(call.daemon(params).await?, cut_view)
}

fn only_the_person(field: &str) -> ApiError {
    refused(
        "only_the_person",
        Some(field),
        format!("only the person changes `{field}`"),
    )
}

/// The first field of `patch` only the person may change, if any.
fn persons_field(patch: &InstancePatch) -> Option<&'static str> {
    [
        ("lanAccess", patch.lan_access.is_some()),
        ("syncHostSessions", patch.sync_host_sessions.is_some()),
        ("shareSessions", patch.share_sessions.is_some()),
        ("buildPlace", patch.build_place.is_some()),
        ("claudeVersion", patch.claude_version.is_some()),
        ("engine", patch.engine.is_some()),
        ("hardware", patch.hardware.is_some()),
    ]
    .into_iter()
    .find(|(_, is_given)| *is_given)
    .map(|(field, _)| field)
}

/// The launch options of `ids` that let Claude do more without asking, or that this build does
/// not know, sorted.
fn risky(ids: &[String]) -> Vec<&str> {
    let catalog = crate::claude_launch::catalog();
    let mut risky: Vec<&str> = ids
        .iter()
        .filter(|id| {
            catalog
                .iter()
                .find(|option| option.id == **id)
                .is_none_or(|option| option.is_risky)
        })
        .map(String::as_str)
        .collect();
    risky.sort_unstable();
    risky.dedup();
    risky
}

pub(super) async fn update(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let update = super::params::<InstanceUpdate>(&params)?;
    if let Some(field) = persons_field(&update.patch) {
        return Err(only_the_person(field));
    }
    if let Some(options) = &update.patch.claude_options {
        let account = InstanceTarget {
            instance: update.id.to_string(),
        };
        let current = call.ask::<InstanceGet>(&account).await?;
        if risky(options) != risky(&current.instance.claude_options) {
            return Err(only_the_person("claudeOptions"));
        }
    }
    cut(call.daemon(params).await?, cut_view)
}

pub(super) async fn stop(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<InstanceStop>(&params)?.force {
        return Err(no_force());
    }
    cut(call.daemon(params).await?, cut_status)
}

pub(super) async fn stop_all(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<InstanceStopAll>(&params)?.force {
        return Err(no_force());
    }
    call.daemon(params).await
}

fn no_force() -> ApiError {
    refused(
        "no_force",
        Some("force"),
        "plugins stop accounts the graceful way only",
    )
}
