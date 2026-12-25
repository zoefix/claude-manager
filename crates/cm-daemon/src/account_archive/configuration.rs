use std::sync::Arc;

use cm_model::{InstanceId, Proxy, ProxyCredentials};
use cm_platform::SecretStore;
use cm_proto::{ApiError, ErrorCode};
use cm_proxy_link::CoreSpec;
use cm_store::Store;
use jiff::Timestamp;

use super::error::{ArchiveError, Result, export_failure};
use super::format::{self, ArchivedCore, ArchivedProxy, Manifest};
use crate::proxy_upstream::{self, Upstream, not_stored, saved_core, saved_credentials};
use crate::store_handle::StoreHandle;

/// All of a copy but the account's files. The caller keeps the account and every proxy from
/// changing meanwhile.
pub(super) async fn export(
    store: &StoreHandle,
    secrets: Arc<dyn SecretStore>,
    id: InstanceId,
) -> std::result::Result<Manifest, ApiError> {
    let route = route(store, &secrets, id).await?;
    store
        .call(move |store| Ok(collect_with(store, secrets.as_ref(), id, route)))
        .await?
        .map_err(export_failure)
}

/// The account's proxy and all it goes through first, as the one node connections use; `None`
/// when it goes through no other.
async fn route(
    store: &StoreHandle,
    secrets: &Arc<dyn SecretStore>,
    id: InstanceId,
) -> std::result::Result<Option<CoreSpec>, ApiError> {
    let proxy = store
        .call(move |store| {
            let proxy = store.instance(id)?.and_then(|account| account.proxy_id);
            // A hidden one is not found, and goes through no other.
            proxy.map_or(Ok(None), |proxy| store.proxy(proxy))
        })
        .await?;
    let Some(proxy) = proxy.filter(|proxy| proxy.front_id.is_some()) else {
        return Ok(None);
    };
    let (_, upstream) = proxy_upstream::load(store, secrets, proxy.id).await?;
    let Upstream::Core(core) = upstream else {
        return Err(ApiError::internal(
            "a proxy that goes through another one has no node",
        ));
    };
    // The computer that imports the copy could not store it.
    if !core.spec.fits_storage() {
        return Err(ApiError::new(
            ErrorCode::ProxyFrontInvalid,
            "the proxy and those it goes through are too large for an account copy",
        )
        .with_param("reason", "export_size")
        .with_param("proxy", proxy.name.as_str()));
    }
    Ok(Some(core.spec))
}

fn collect_with(
    store: &Store,
    secrets: &dyn SecretStore,
    id: InstanceId,
    route: Option<CoreSpec>,
) -> Result<Manifest> {
    let mut instance = store
        .instance(id)?
        .ok_or(ArchiveError::SourceChanged("it is gone"))?;
    // A folder of this computer's; the one that imports the copy puts the disk where it wants.
    instance.disk_location = None;
    // A company-managed account's proxy stays hidden wherever the copy goes, even while it
    // still uses the user's own one (its hidden copy failed so far).
    let is_managed = store.is_company_managed(id)?;
    let proxy = instance
        .proxy_id
        .map(|id| {
            let (mut proxy, is_hidden) = store
                .any_proxy(id)?
                .ok_or(ArchiveError::SourceChanged("its proxy is gone"))?;
            if is_hidden {
                // Only inside the password-encrypted copy does the real address travel.
                let hidden = crate::hidden_proxy::read(secrets, id).map_err(ArchiveError::Proxy)?;
                proxy.protocol = hidden.protocol();
                proxy.host = hidden.host;
                proxy.port = hidden.port;
                proxy.has_credentials = hidden.credentials.is_some();
                proxy.detail = hidden
                    .core
                    .as_ref()
                    .and_then(|core| core.summary().detail.clone());
                return Ok(ArchivedProxy {
                    proxy,
                    credentials: hidden.credentials,
                    core: hidden.core.map(|core| ArchivedCore::new(core.as_json())),
                    hidden: true,
                });
            }
            if proxy.front_id.take().is_some() {
                // A copy holds one proxy, so those this one goes through become a part of it.
                let route = route.ok_or(ArchiveError::SourceChanged(
                    "its proxy goes through another one",
                ))?;
                let summary = route.summary();
                proxy.protocol = summary.protocol;
                proxy.host = summary.host.clone();
                proxy.port = summary.port;
                proxy.has_credentials = false;
                proxy.detail = summary.detail.clone();
                return Ok(ArchivedProxy {
                    proxy,
                    credentials: None,
                    core: Some(ArchivedCore::new(route.as_json())),
                    hidden: is_managed,
                });
            }
            if let Some(core) = saved_core(secrets, &proxy).map_err(ArchiveError::Proxy)? {
                return Ok(ArchivedProxy {
                    proxy,
                    credentials: None,
                    core: Some(ArchivedCore::new(core.as_json())),
                    hidden: is_managed,
                });
            }
            let credentials = sign_in(secrets, &proxy).map_err(ArchiveError::Proxy)?;
            Ok::<_, ArchiveError>(ArchivedProxy {
                proxy,
                credentials,
                core: None,
                hidden: is_managed,
            })
        })
        .transpose()?;
    let (platform, architecture) = format::platform()?;
    let mut seed = zeroize::Zeroizing::new([0_u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(std::io::Error::other)?;
    let mut key = zeroize::Zeroizing::new([0_u8; 32]);
    getrandom::fill(key.as_mut()).map_err(std::io::Error::other)?;
    let browser = Some(super::browser_metadata::ArchivedBrowser {
        seed,
        algorithm_version: super::browser_metadata::FINGERPRINT_VERSION,
        encryption_version: super::browser_metadata::ENCRYPTION_VERSION,
        key,
        profile_present: false,
        profile_format_version: super::browser_metadata::PROFILE_FORMAT_VERSION,
        chromium_major: super::browser_metadata::CHROMIUM_MAJOR,
    });
    // Older Apps would dial a proxy that runs in Xray as a plain SOCKS5 server, past its front
    // node if it has one: a schema of its own makes them refuse the copy.
    let node_schema = proxy.as_ref().and_then(ArchivedProxy::needed_schema);
    let schema = if instance.has_claude {
        node_schema.unwrap_or(if browser.is_some() { 3 } else { 2 })
    } else {
        format::CODEX_ALONE_SCHEMA
    };
    Ok(Manifest {
        schema,
        platform: platform.into(),
        architecture: architecture.into(),
        created_at: Timestamp::now(),
        app_version: cm_proto::VERSION.into(),
        instance,
        avatar_image: None,
        claude_email: None,
        desktop_keyring: super::desktop_keyring::collect(secrets, id)?,
        proxy,
        external_folders: Vec::new(),
        port_forwards: store
            .port_forwards()?
            .into_iter()
            .filter(|rule| rule.instance == id)
            .map(Into::into)
            .collect(),
        entries: Vec::new(),
        browser,
        legacy_hardware_missing: false,
    })
}

/// What a SOCKS5 server signs in with. No App imports a copy with an empty password, so one that
/// is stored here has to be entered again, like one that is not stored at all.
fn sign_in(
    secrets: &dyn SecretStore,
    proxy: &Proxy,
) -> std::result::Result<Option<ProxyCredentials>, ApiError> {
    match saved_credentials(secrets, proxy)? {
        Some(stored) if stored.validate().is_err() => {
            Err(not_stored().with_param("proxy", proxy.name.as_str()))
        }
        stored => Ok(stored),
    }
}

/// As [`export`], of an account whose proxy goes through no other.
#[cfg(test)]
pub(super) fn collect(
    store: &Store,
    secrets: &dyn SecretStore,
    id: InstanceId,
) -> Result<Manifest> {
    collect_with(store, secrets, id, None)
}

#[cfg(test)]
#[path = "configuration_tests.rs"]
mod tests;
