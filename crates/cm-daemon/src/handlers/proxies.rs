mod definition;
mod fronts;

use std::collections::BTreeSet;
use std::num::NonZeroU16;
use std::sync::Arc;

use cm_model::{
    Host, InstanceId, Provider, Proxy, ProxyCredentials, ProxyId, ProxyName, ValidationError,
};
use cm_proto::{
    ApiError, ClientKind, CredentialsChange, DraftProxy, ErrorCode, Event, FrontChange, NewProxy,
    ProxyCheck, ProxyLink, ProxyLinkPreview, ProxyTarget, RecheckProxy, Removed, UpdateProxy,
};
use cm_proxy_link::LinkSecret;
use jiff::Timestamp;

use self::definition::{Definition, StoredSecrets, forget_core};
use crate::daemon::Daemon;
use crate::errors::api;
use crate::hidden_proxy::Node;
use crate::proxy_check::{self, Checked, Question};
use crate::proxy_core::Endpoint;
use crate::proxy_route;
use crate::proxy_upstream::{CoreUpstream, Upstream, saved_core};
use crate::region::{go_by_claude, is_for_claude};

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<Proxy>, ApiError> {
    daemon.store.call(|store| store.list_proxies()).await
}

pub(crate) async fn create(daemon: &Daemon, params: NewProxy) -> Result<Proxy, ApiError> {
    let name = ProxyName::parse(&params.name).map_err(api)?;
    let is_address_given =
        !params.host.trim().is_empty() || params.port != 0 || params.credentials.is_some();
    let definition = Definition::from_params(
        params.link.as_deref(),
        is_address_given,
        &params.host,
        params.port,
        params.credentials,
    )?;
    // Its route is checked and saved while no other proxy changes. Nothing goes through a new one
    // yet, so it need not wait for an export to end.
    let _settings = if params.front.is_some() {
        Some(daemon.proxy_updates.read().await)
    } else {
        None
    };
    let now = Timestamp::now();
    let mut proxy = Proxy {
        id: ProxyId::generate(),
        name,
        host: definition.host.clone(),
        port: definition.port,
        has_credentials: false,
        protocol: definition.protocol,
        detail: None,
        front_id: params.front,
        created_at: now,
        updated_at: now,
    };
    definition.describe(&mut proxy);
    if proxy.front_id.is_some() {
        fronts::check(daemon, &proxy, Some(&definition)).await?;
    }
    let saved = proxy.clone();
    daemon
        .store
        .call(move |store| store.create_proxy(&saved))
        .await?;
    if let Err(error) = definition::save_secret(daemon, proxy.id, &definition.secret).await {
        // Keep the store and the Keychain in agreement.
        let id = proxy.id;
        let _ = daemon.store.call(move |store| store.delete_proxy(id)).await;
        return Err(error);
    }
    tracing::info!(proxy = %proxy.id, protocol = proxy.protocol.as_str(), "created a proxy");
    daemon.events.publish(Event::ProxyChanged(proxy.clone()));
    Ok(proxy)
}

pub(crate) async fn update(daemon: &Daemon, params: UpdateProxy) -> Result<Proxy, ApiError> {
    let _settings = daemon.proxy_updates.write().await;
    let id = params.id;
    let current = visible(daemon, id).await?;
    let mut updated = current.clone();
    if let Some(name) = &params.patch.name {
        updated.name = ProxyName::parse(name).map_err(api)?;
    }
    let is_address_changed = params.patch.host.is_some()
        || params.patch.port.is_some()
        || !matches!(params.credentials, CredentialsChange::Keep);
    let replacement = match &params.patch.link {
        Some(link) => Some(Definition::from_params(
            Some(link),
            is_address_changed,
            "",
            0,
            None,
        )?),
        None => {
            if is_address_changed && runs_in_core(daemon, &current).await? {
                return Err(ApiError::invalid_request(
                    "this proxy's server and secrets change only with a new link",
                ));
            }
            None
        }
    };
    if let Some(host) = &params.patch.host {
        updated.host = Host::parse(host).map_err(api)?;
    }
    if let Some(number) = params.patch.port {
        updated.port = port(number)?;
    }
    if let CredentialsChange::Set(credentials) = &params.credentials {
        credentials.validate().map_err(api)?;
    }
    updated.front_id = match params.front {
        FrontChange::Keep => current.front_id,
        FrontChange::Clear => None,
        FrontChange::Set(front) => Some(front),
    };
    if replacement.is_some() || matches!(params.front, FrontChange::Set(_)) {
        fronts::check(daemon, &updated, replacement.as_ref()).await?;
    }
    // What goes through this proxy changes with it.
    let (affected, locked) = daemon
        .store
        .call(move |store| {
            let affected = proxy_route::behind(id, &store.list_proxies()?);
            let users = store
                .list_instances()?
                .into_iter()
                .filter(|instance| instance.proxy_id.is_some_and(|id| affected.contains(&id)))
                .map(|instance| instance.id)
                .collect::<BTreeSet<_>>();
            Ok((affected, users))
        })
        .await?;
    let mut guards = Vec::with_capacity(locked.len());
    for instance in &locked {
        guards.push(daemon.instance_update_lock(*instance).lock_owned().await);
    }
    let is_secret_changed =
        replacement.is_some() || !matches!(params.credentials, CredentialsChange::Keep);
    let previous = if is_secret_changed {
        Some(StoredSecrets::read(daemon, id).await?)
    } else {
        None
    };
    let has_core = previous.as_ref().is_some_and(StoredSecrets::has_core);
    let is_front_ahead =
        is_secret_changed && fronts::save_ahead(daemon, &current, &updated).await?;
    let changed = match &replacement {
        Some(definition) => {
            definition.describe(&mut updated);
            replace_secret(daemon, &current, has_core, definition).await
        }
        None => change_credentials(daemon, id, params.credentials, &mut updated).await,
    };
    updated.updated_at = Timestamp::now();
    let is_way_changed = is_secret_changed
        || updated.front_id != current.front_id
        || (&updated.host, updated.port) != (&current.host, current.port);
    let saved = updated.clone();
    let stored = match changed {
        Ok(()) => {
            daemon
                .store
                .call(move |store| {
                    store.update_proxy(&saved)?;
                    if is_way_changed {
                        // It may exit elsewhere now.
                        store.forget_confirmed(&BTreeSet::from([id]))
                    } else {
                        Ok(Vec::new())
                    }
                })
                .await
        }
        Err(error) => Err(error),
    };
    let unsettled = match stored {
        Ok(unsettled) => unsettled,
        Err(error) => {
            // With anything of the new settings left, the front stays before it.
            let is_put_back = match previous {
                Some(previous) => previous.put_back(daemon, id).await,
                None => true,
            };
            if is_front_ahead && is_put_back {
                fronts::take_back(daemon, &current).await;
            }
            return Err(error);
        }
    };
    if is_way_changed {
        daemon.regions.way_changed(&affected);
    }
    if current.has_credentials && replacement.is_some_and(|definition| definition.is_core()) {
        // The node carries its own secrets.
        forget_socks_credentials(daemon, id).await;
    }
    daemon.events.publish(Event::ProxyChanged(updated.clone()));
    for proxy in &affected {
        apply_to_accounts(daemon, *proxy, &locked).await;
    }
    for proxy in affected {
        // SSH connections made through the old settings close too. A new name is no reason to
        // for those that only pass through this proxy.
        if proxy == id || is_way_changed {
            daemon.ssh_servers.proxy_changed(proxy).await;
        }
        if is_way_changed {
            daemon.regions.look(proxy, None);
        }
    }
    crate::region::announce(daemon, &unsettled).await;
    drop(guards);
    Ok(updated)
}

/// Whether the proxy runs in Xray, where only a new link changes its server and secrets.
async fn runs_in_core(daemon: &Daemon, proxy: &Proxy) -> Result<bool, ApiError> {
    if !proxy.protocol.is_native() {
        return Ok(true);
    }
    let (secrets, proxy) = (Arc::clone(&daemon.secrets), proxy.clone());
    let core = tokio::task::spawn_blocking(move || saved_core(secrets.as_ref(), &proxy))
        .await
        .map_err(api)??;
    Ok(core.is_some())
}

/// Stores the secret of `definition`, which replaces `current`'s whole definition. What a
/// SOCKS5 replacement leaves out is removed here: credentials, as `CredentialsChange::Clear`
/// would, and the node if it `has_core`, which would contradict the new row.
async fn replace_secret(
    daemon: &Daemon,
    current: &Proxy,
    has_core: bool,
    definition: &Definition,
) -> Result<(), ApiError> {
    let id = current.id;
    match &definition.secret {
        LinkSecret::Socks(None) if current.has_credentials => {
            forget_credentials_checked(daemon, id).await?;
        }
        secret => definition::save_secret(daemon, id, secret).await?,
    }
    if has_core && !definition.is_core() {
        definition::remove_core(daemon, id).await?;
    }
    Ok(())
}

/// A SOCKS5 proxy's credentials, as the edit form changes them.
async fn change_credentials(
    daemon: &Daemon,
    id: ProxyId,
    change: CredentialsChange,
    updated: &mut Proxy,
) -> Result<(), ApiError> {
    match change {
        CredentialsChange::Keep => {}
        CredentialsChange::Clear => {
            forget_credentials_checked(daemon, id).await?;
            updated.has_credentials = false;
        }
        CredentialsChange::Set(credentials) => {
            save_credentials(daemon, id, credentials).await?;
            updated.has_credentials = true;
        }
    }
    Ok(())
}

/// A proxy the user may change; a hidden one is refused as managed.
async fn visible(daemon: &Daemon, id: ProxyId) -> Result<Proxy, ApiError> {
    let (proxy, is_hidden) = daemon
        .store
        .call(move |store| Ok((store.proxy(id)?, store.is_proxy_hidden(id)?)))
        .await?;
    if is_hidden {
        return Err(crate::errors::proxy_managed());
    }
    proxy.ok_or_else(|| ApiError::not_found("proxy", id))
}

/// Accounts using the proxy switch to its new settings at once while Linux runs. `locked`
/// are the accounts whose update lock the caller holds.
pub(crate) async fn apply_to_accounts(daemon: &Daemon, id: ProxyId, locked: &BTreeSet<InstanceId>) {
    let users = daemon
        .store
        .call(|store| store.list_instances())
        .await
        .map(|instances| {
            instances
                .into_iter()
                .filter(|instance| instance.proxy_id == Some(id))
                .collect::<Vec<_>>()
        });
    let users = match users {
        Ok(users) => users,
        Err(error) => {
            tracing::warn!(proxy = %id, code = %error.code, "could not find the proxy's accounts");
            return;
        }
    };
    for previous in users {
        let lock = daemon.instance_update_lock(previous.id);
        let _guard = if locked.contains(&previous.id) {
            None
        } else {
            Some(lock.lock_owned().await)
        };
        let instance = match daemon
            .store
            .call(move |store| store.instance(previous.id))
            .await
        {
            Ok(Some(instance)) if instance.proxy_id == Some(id) => instance,
            Ok(_) => continue,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not reload a proxy account");
                continue;
            }
        };
        if let Some(account) = daemon
            .instances
            .get(instance.id)
            .and_then(|handle| handle.account().cloned())
        {
            account.proxy_changed(&instance).await;
        }
    }
}

/// Who wants to know where a saved proxy exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AskedBy {
    /// Someone who tests it: nothing known from earlier will do.
    Person,
    /// The app, every few minutes, or a plugin.
    App,
    /// The accounts that follow where it exits.
    Accounts,
}

/// The person's test of a saved proxy, or a plugin's, which may come as often as it likes and so
/// asks Claude's site no more than the app does.
pub(crate) async fn test(
    daemon: &Daemon,
    params: ProxyTarget,
    client: ClientKind,
) -> Result<ProxyCheck, ApiError> {
    let asked_by = match client {
        ClientKind::Cli | ClientKind::Gui => AskedBy::Person,
        ClientKind::Plugin => AskedBy::App,
    };
    check_for(daemon, params.id, asked_by, None).await
}

/// What the app asks by itself: every few minutes, and for an account that is about to be made.
pub(crate) async fn recheck(daemon: &Daemon, params: RecheckProxy) -> Result<ProxyCheck, ApiError> {
    let RecheckProxy { id, providers } = params;
    check_for(daemon, id, AskedBy::App, providers.as_deref()).await
}

/// [`check`] for these agents, or for those of the accounts that go through the proxy. What it
/// finds also counts for the accounts that follow where the proxy exits, if they go by the same.
async fn check_for(
    daemon: &Daemon,
    id: ProxyId,
    asked_by: AskedBy,
    providers: Option<&[Provider]>,
) -> Result<ProxyCheck, ApiError> {
    let version = daemon.regions.version(id);
    let is_claude_there = is_for_claude(daemon, Some(id)).await?;
    let is_for_claude = providers.map_or(is_claude_there, go_by_claude);
    let found = check(daemon, id, asked_by, is_for_claude).await?;
    daemon.regions.tested(id, version, is_claude_there, &found);
    Ok(found.check)
}

/// Asks for the exit address through a saved proxy, starting its node when it needs one, and
/// Claude's site only when that is `is_for_claude`. A hidden proxy's errors and exit address
/// never show its node. When a route that somebody looks at does not work, it is searched for
/// the part that fails.
pub(crate) async fn check(
    daemon: &Daemon,
    id: ProxyId,
    asked_by: AskedBy,
    is_for_claude: bool,
) -> Result<Checked, ApiError> {
    let version = daemon.regions.version(id);
    let (proxy, upstream) = crate::proxy_upstream::load(&daemon.store, &daemon.secrets, id).await?;
    let exits = daemon.regions.exits(id, version);
    let (exit_ip, geolocation) = (&daemon.endpoints.exit_ip, &daemon.endpoints.geolocation);
    let is_hidden = crate::hidden_proxy::is_row(&proxy);
    let question = Question {
        label: proxy.name.as_str(),
        is_hidden,
        is_test: asked_by == AskedBy::Person,
        is_for_claude,
        exits: &exits,
    };
    if !is_hidden {
        let route = several_servers(&upstream).filter(|_| asked_by != AskedBy::Accounts);
        let endpoint = daemon
            .proxy_cores
            .proxy_endpoint(proxy.id, upstream)
            .await?;
        return check_route(daemon, endpoint, route, question).await;
    }
    let node = Node::of(&upstream);
    let is_core = upstream.is_core();
    let endpoint = daemon
        .proxy_cores
        .proxy_endpoint(proxy.id, upstream)
        .await
        .map_err(|error| node.scrub(error))?;
    if !is_core {
        // Dialed directly: the endpoint is the node, and the check keeps its causes out of the log.
        return proxy_check::check_hidden(&endpoint.config, exit_ip, geolocation, question).await;
    }
    // Through Xray the check only ever sees the local endpoint, so its log and causes say
    // nothing of the node; what it answers is still keyed by and scrubbed of the node.
    let found = proxy_check::check_through(&endpoint, exit_ip, geolocation, question)
        .await
        .map_err(|error| node.scrub(error))?;
    Ok(found.hidden(|ip| node.exit_token(ip)))
}

/// Asks for the exit address through settings that are not saved; errors name `host:port`, or
/// the saved proxy they are taken from.
pub(crate) async fn test_draft(
    daemon: &Daemon,
    params: DraftProxy,
) -> Result<ProxyCheck, ApiError> {
    let (upstream, label) = {
        // What is stored of the proxies it names must not change while it is read.
        let _settings = if params.saved.is_some() || params.front.is_some() {
            Some(daemon.proxy_updates.read().await)
        } else {
            None
        };
        crate::proxy_upstream::draft(&daemon.store, &daemon.secrets, &params).await?
    };
    let route = several_servers(&upstream);
    let endpoint = daemon.proxy_cores.endpoint(upstream).await?;
    let exits = daemon.regions.unsaved_exits();
    let is_for_claude = match params.providers.as_deref() {
        Some(providers) => go_by_claude(providers),
        None => is_for_claude(daemon, params.saved).await?,
    };
    let question = Question {
        is_for_claude,
        ..Question::test(&label, &exits)
    };
    let found = check_route(daemon, endpoint, route, question).await?;
    Ok(found.check)
}

/// The way through more than one server, whose parts can be checked on their own.
fn several_servers(upstream: &Upstream) -> Option<CoreUpstream> {
    match upstream {
        Upstream::Core(core) if core.servers.len() > 1 => Some(core.clone()),
        _ => None,
    }
}

/// Checks the whole way through `endpoint`. When that fails and it is a `route` through several
/// servers, the error says which part does not work.
async fn check_route(
    daemon: &Daemon,
    endpoint: Endpoint,
    route: Option<CoreUpstream>,
    question: Question<'_>,
) -> Result<Checked, ApiError> {
    let (exit_ip, geolocation) = (&daemon.endpoints.exit_ip, &daemon.endpoints.geolocation);
    let checked = proxy_check::check_through(&endpoint, exit_ip, geolocation, question).await;
    drop(endpoint);
    match (checked, route) {
        (Err(error), Some(route)) => {
            // Boxed, or every request's future would have room for all that it checks at once.
            let (cores, label) = (&daemon.proxy_cores, question.label);
            let located = proxy_check::locate_failure(cores, exit_ip, &route, label, error);
            Err(Box::pin(located).await)
        }
        (checked, _) => checked,
    }
}

/// Reads a share link or Xray outbound for the add and edit forms; saves nothing.
pub(crate) fn parse_link(params: ProxyLink) -> Result<ProxyLinkPreview, ApiError> {
    let parsed = cm_proxy_link::parse(&params.link).map_err(link_error)?;
    let (insecure, over_udp) = match &parsed.secret {
        LinkSecret::Core(spec) => (spec.summary().is_insecure, spec.is_dialed_over_udp()),
        LinkSecret::Socks(_) => (false, false),
    };
    Ok(ProxyLinkPreview {
        protocol: parsed.protocol,
        host: parsed.host.to_string(),
        port: parsed.port.get(),
        detail: parsed.detail,
        name: parsed.name,
        has_credentials: matches!(parsed.secret, LinkSecret::Socks(Some(_))),
        insecure,
        over_udp,
    })
}

pub(crate) fn link_error(error: cm_proxy_link::LinkError) -> ApiError {
    use cm_proxy_link::{ChainProblem, LinkError};
    let refused = ApiError::new(ErrorCode::ProxyLinkInvalid, error.to_string());
    if let Some(setting) = error.forbidden_setting() {
        return refused
            .with_param("reason", "forbidden_setting")
            .with_param("setting", setting);
    }
    match error {
        LinkError::Environment(setting) => refused
            .with_param("reason", "environment_value")
            .with_param("setting", setting),
        LinkError::Mask(kind) => refused
            .with_param("reason", "forbidden_mask")
            .with_param("setting", kind),
        LinkError::Repeated(_) => refused.with_param("reason", "repeated_setting"),
        LinkError::Chain(problem) => refused.with_param(
            "reason",
            match problem {
                ChainProblem::MissingFront => "front_missing",
                ChainProblem::SameTag => "same_tag",
                ChainProblem::Loop => "front_loop",
                ChainProblem::Unrelated => "several_proxies",
            },
        ),
        LinkError::Credentials => refused.with_param("reason", "credentials"),
        LinkError::UnsupportedOption(setting) if setting == "allowInsecure" => {
            refused.with_param("reason", "skips_verification")
        }
        LinkError::SocksServers => refused.with_param("reason", "one_server"),
        _ => refused,
    }
}

pub(crate) async fn delete(daemon: &Daemon, params: ProxyTarget) -> Result<(), ApiError> {
    let id = params.id;
    let proxy = visible(daemon, id).await?;
    let deleted = daemon.store.call(move |store| store.delete_proxy(id)).await;
    if let Err(error) = deleted {
        return Err(match error.code {
            ErrorCode::ProxyInUse => error.with_param("proxy", proxy.name.as_str()),
            _ => error,
        });
    }
    forget_credentials(daemon, id).await;
    daemon.events.publish(Event::ProxyRemoved(Removed { id }));
    Ok(())
}

/// Removes every secret of a proxy that is gone, its SOCKS5 credentials and its node, logging
/// rather than failing: the proxy is already gone.
pub(crate) async fn forget_credentials(daemon: &Daemon, id: ProxyId) {
    forget_socks_credentials(daemon, id).await;
    forget_core(daemon, id).await;
}

/// Removes only the SOCKS5 credentials, logging rather than failing.
pub(crate) async fn forget_socks_credentials(daemon: &Daemon, id: ProxyId) {
    if let Err(error) = forget_credentials_checked(daemon, id).await {
        tracing::warn!(proxy = %id, code = %error.code, "could not remove proxy credentials");
    }
}

async fn forget_credentials_checked(daemon: &Daemon, id: ProxyId) -> Result<(), ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    keychain(move || secrets.delete_proxy_credentials(id)).await
}

async fn save_credentials(
    daemon: &Daemon,
    id: ProxyId,
    credentials: ProxyCredentials,
) -> Result<(), ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    keychain(move || secrets.set_proxy_credentials(id, &credentials)).await
}

/// Keychain calls block, sometimes on a prompt the user has to answer.
async fn keychain<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, cm_platform::SecretError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(api)?
        .map_err(api)
}

fn port(number: u16) -> Result<NonZeroU16, ApiError> {
    NonZeroU16::new(number).ok_or_else(|| api(ValidationError::Port))
}
