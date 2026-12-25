//! Proxy settings as the network code needs them, checks through a proxy (or through the
//! proxy engine's local inbound in front of it), and what their failures mean to the user.

mod errors;
mod segments;

use std::net::IpAddr;
use std::num::NonZeroU16;

use cm_instance::{
    ConnectError, ExitIpService, ExitWatch, Exits, GeolocationService, ProxyAuth, ProxyConfig,
    ProxyKind,
};
use cm_model::{Host, Provider, Proxy, ProxyCredentials};
use cm_netstack::Socks5;
use cm_proto::{ApiError, ProxyCheck, ProxyLocation};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

pub(crate) use self::errors::{connect_error, relay_connect_error, relay_timeout};
pub(crate) use self::segments::locate_failure;
#[cfg(all(test, unix))]
pub(crate) use self::segments::locate_within;
use crate::proxy_core::Endpoint;

/// Where the requests of `provider`'s agent go.
const fn requests_go_to(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "api.anthropic.com",
        Provider::Codex => "chatgpt.com",
    }
}

/// The settings the SOCKS5 client uses. The password is copied into memory that is wiped.
pub(crate) fn config(proxy: &Proxy, credentials: Option<&ProxyCredentials>) -> ProxyConfig {
    draft_config(&proxy.host, proxy.port, credentials)
}

pub(crate) fn draft_config(
    host: &Host,
    port: NonZeroU16,
    credentials: Option<&ProxyCredentials>,
) -> ProxyConfig {
    ProxyConfig {
        host: host.to_string(),
        port: port.get(),
        auth: credentials.map(|credentials| ProxyAuth {
            username: credentials.username.clone(),
            password: Zeroizing::new(credentials.password.expose_secret().to_owned()),
        }),
    }
}

/// How a check asks, and what is said of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Question<'a> {
    /// Names the proxy in errors.
    pub(crate) label: &'a str,
    /// Nothing is logged of where a hidden proxy exits or why it failed.
    pub(crate) is_hidden: bool,
    /// A person's own test: what is known from earlier will not do.
    pub(crate) is_test: bool,
    /// Claude is used through the proxy ([`crate::region::is_for_claude`]), or is about to be, so
    /// its sight of the exit counts. Its site is never asked otherwise.
    pub(crate) is_for_claude: bool,
    /// Tells which exit counts, and when Claude's site may be asked.
    pub(crate) exits: &'a ExitWatch,
}

impl<'a> Question<'a> {
    /// The person's own test of a proxy that is not hidden.
    pub(crate) fn test(label: &'a str, exits: &'a ExitWatch) -> Self {
        Self {
            label,
            is_hidden: false,
            is_test: true,
            is_for_claude: true,
            exits,
        }
    }
}

/// What a check found, with what only the daemon needs to know of it.
#[derive(Debug)]
pub(crate) struct Checked {
    pub(crate) check: ProxyCheck,
    /// Asked for Claude's sake; `check` says what other sites see otherwise.
    pub(crate) is_for_claude: bool,
    /// Claude's site has not told yet, so `check` only says what other sites see.
    pub(crate) awaits_claude: bool,
}

impl Checked {
    /// The same with `token` in the place of each address, for a proxy whose own must not show.
    pub(crate) fn hidden(self, token: impl Fn(IpAddr) -> String) -> Self {
        let hide = |ip: &str| ip.parse::<IpAddr>().map(&token).unwrap_or_default();
        Self {
            check: ProxyCheck {
                exit_ip: hide(&self.check.exit_ip),
                others_ip: self.check.others_ip.as_deref().map(hide),
                ..self.check
            },
            ..self
        }
    }
}

/// Asks for the exit address through `endpoint`: a SOCKS5 proxy server, or the proxy
/// engine's inbound, through which every failure is the node's.
pub(crate) async fn check_through(
    endpoint: &Endpoint,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<Checked, ApiError> {
    let kind = endpoint.kind();
    checked(&endpoint.config, kind, service, geolocation, question).await
}

/// Asks for the exit address through `config`, a SOCKS5 proxy server. `label` names the
/// proxy in errors.
#[cfg(test)]
pub(crate) async fn check(
    config: &ProxyConfig,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    label: &str,
) -> Result<ProxyCheck, ApiError> {
    let exits = ExitWatch::new(std::time::Duration::MAX);
    let question = Question::test(label, &exits);
    let found = checked(config, ProxyKind::Server, service, geolocation, question).await?;
    Ok(found.check)
}

/// [`check`] for a hidden proxy: a failure is logged without its causes, the error never
/// shows the proxy's address or user name, whatever produced its text, and the exit address
/// is answered as an opaque token (it is most often the proxy's own address).
pub(crate) async fn check_hidden(
    config: &ProxyConfig,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<Checked, ApiError> {
    let question = Question {
        is_hidden: true,
        ..question
    };
    let found = checked(config, ProxyKind::Server, service, geolocation, question)
        .await
        .map_err(|error| crate::hidden_proxy::scrub(error, config))?;
    Ok(found.hidden(|ip| crate::hidden_proxy::exit_token(config, ip)))
}

/// Whether the proxy server at `config` connects, when nobody says through it where it exits:
/// some let only a few sites through. Asks for the one that `provider`'s agent needs; a refusal
/// is an answer too.
pub(crate) async fn is_server_up(config: &ProxyConfig, provider: Provider) -> bool {
    let server = Socks5::new(config.clone());
    match server.connect_domain(requests_go_to(provider), 443).await {
        Ok(_) => true,
        Err(error) => matches!(error, ConnectError::Reply(_)) && !error.is_proxy_fault(),
    }
}

async fn checked(
    config: &ProxyConfig,
    kind: ProxyKind,
    service: &ExitIpService,
    geolocation: &GeolocationService,
    question: Question<'_>,
) -> Result<Checked, ApiError> {
    let Question {
        label,
        is_hidden,
        is_test,
        is_for_claude,
        exits,
    } = question;
    // Boxed, or every request's future would have room for all that it asks at once.
    let looked = Box::pin(async {
        if is_for_claude {
            exits.look(config, service, is_test).await
        } else {
            exits.look_without_claude(config, service).await
        }
    })
    .await;
    let Exits {
        counts,
        others,
        is_split,
        awaits_claude,
    } = looked.map_err(|error| errors::exit_ip_error(error, kind, label, is_hidden))?;
    let latency_ms = u32::try_from(counts.latency.as_millis()).unwrap_or(u32::MAX);
    let location = geolocation
        .location_for_ip(config, counts.ip, is_test)
        .await
        .ok()
        .map(|location| ProxyLocation {
            country: location.country,
            country_code: location.country_code,
            region: location.region,
            city: location.city,
            timezone: location.timezone,
            source: location.source,
        });
    if is_hidden {
        tracing::info!(latency_ms, "checked a proxy");
    } else {
        tracing::info!(latency_ms, country = ?counts.country, is_split, "checked a proxy");
    }
    if awaits_claude {
        tracing::info!("where Claude sees the proxy exit is not known yet");
    }
    let others_ip = others
        .filter(|others| !is_split && others.ip != counts.ip)
        .map(|others| others.ip.to_string());
    Ok(Checked {
        check: ProxyCheck {
            exit_ip: counts.ip.to_string(),
            country: counts.country,
            latency_ms,
            location,
            is_split,
            others_ip,
        },
        is_for_claude,
        awaits_claude,
    })
}

#[cfg(test)]
mod segment_tests;
#[cfg(test)]
mod tests;
