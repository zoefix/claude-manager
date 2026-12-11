//! The way to the voice services: reqwest with the bundled roots, no redirect to another host,
//! and straight out, the system's proxy settings, or a registered proxy (SOCKS5 to the proxy,
//! or to the local inbound of its engine). Logs name hosts only, never full URLs.

use std::net::Ipv6Addr;
use std::time::Duration;

use cm_model::{ProxyId, VoicePart, VoiceProxy};
use cm_proto::{ApiError, ErrorCode};
use url::Url;

use super::error::VoiceError;
use crate::daemon::Daemon;
use crate::proxy_core::CoreLease;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a proxy's settings may take to come out of the keychain.
const PROXY_READ_LIMIT: Duration = Duration::from_secs(8);
const MAX_REDIRECTS: usize = 3;
/// Hosts plain `http`/`ws` may reach, as `VoicePreferences` checks them.
const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// How requests leave this computer. Holding it keeps a proxy's engine running.
pub(crate) struct Route {
    way: Way,
    _lease: Option<CoreLease>,
}

enum Way {
    Direct,
    System,
    Socks(Url),
}

impl Route {
    pub(crate) fn direct() -> Self {
        Self {
            way: Way::Direct,
            _lease: None,
        }
    }
}

/// The route `proxy` names. A registered proxy that is missing, managed by the company, or
/// whose engine can't start is refused: requests never fall back to going straight out.
pub(crate) async fn route(daemon: &Daemon, proxy: VoiceProxy) -> Result<Route, VoiceError> {
    match proxy {
        VoiceProxy::Direct => Ok(Route::direct()),
        VoiceProxy::System => Ok(Route {
            way: Way::System,
            _lease: None,
        }),
        VoiceProxy::Proxy(id) => registered(daemon, id).await,
    }
}

async fn registered(daemon: &Daemon, id: ProxyId) -> Result<Route, VoiceError> {
    let missing = || VoiceError::Proxy(ApiError::not_found("proxy", id));
    let loading = crate::proxy_upstream::load(&daemon.store, &daemon.secrets, id);
    let (proxy, upstream) = match tokio::time::timeout(PROXY_READ_LIMIT, loading).await {
        Ok(Ok(loaded)) => loaded,
        Ok(Err(error)) if error.code == ErrorCode::NotFound => return Err(missing()),
        Ok(Err(error)) => return Err(VoiceError::Proxy(error)),
        Err(_) => {
            return Err(VoiceError::Proxy(ApiError::new(
                ErrorCode::KeychainFailed,
                "the proxy's credentials could not be read in time",
            )));
        }
    };
    // Only proxies the person can see; a company's hidden proxy is not theirs to reuse.
    if crate::hidden_proxy::is_row(&proxy) {
        return Err(missing());
    }
    let endpoint = daemon
        .proxy_cores
        .proxy_endpoint(id, upstream)
        .await
        .map_err(|error| VoiceError::Proxy(error.with_param("proxy", proxy.name.as_str())))?;
    let url = socks_url(&endpoint.config).map_err(|()| {
        VoiceError::Proxy(ApiError::internal("the proxy's address could not be used"))
    })?;
    Ok(Route {
        way: Way::Socks(url),
        _lease: endpoint.lease,
    })
}

/// `socks5h://` (names resolved by the proxy), with the credentials inside: reqwest takes
/// SOCKS credentials only there. Never logged.
fn socks_url(config: &cm_instance::ProxyConfig) -> Result<Url, ()> {
    let mut url = Url::parse("socks5h://proxy.invalid").map_err(drop)?;
    let host = match config.host.parse::<Ipv6Addr>() {
        Ok(ip) => format!("[{ip}]"),
        Err(_) => config.host.clone(),
    };
    url.set_host(Some(&host)).map_err(drop)?;
    url.set_port(Some(config.port))?;
    if let Some(auth) = &config.auth {
        url.set_username(&auth.username)?;
        url.set_password(Some(&auth.password))?;
    }
    Ok(url)
}

/// What the WebSocket upgrade needs; HTTP/2 can't upgrade.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Http1,
    Any,
}

pub(crate) fn client(route: &Route, protocol: Protocol) -> Result<reqwest::Client, VoiceError> {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .map(|der| reqwest::Certificate::from_der(der))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| VoiceError::service(VoicePart::Asr, "tls", "the root certificates"))?;
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("ClaudeManager/{}", cm_proto::VERSION))
        .redirect(redirects())
        .referer(false)
        .connect_timeout(CONNECT_TIMEOUT)
        .tls_certs_only(roots);
    if protocol == Protocol::Http1 {
        builder = builder.http1_only();
    }
    builder = match &route.way {
        Way::Direct => builder.no_proxy(),
        Way::System => builder,
        Way::Socks(url) => {
            let proxy = reqwest::Proxy::all(url.as_str()).map_err(|_| {
                VoiceError::Proxy(ApiError::internal("the proxy's address could not be used"))
            })?;
            builder.no_proxy().proxy(proxy)
        }
    };
    builder.build().map_err(|error| {
        tracing::warn!(error = category(&error), "voice client unavailable");
        VoiceError::service(VoicePart::Llm, "client", category(&error))
    })
}

/// Redirects only within the same host and port, never from `https` to `http`, three at most.
fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let Some(first) = attempt.previous().first() else {
            return attempt.stop();
        };
        let next = attempt.url();
        let is_same_place = first.host_str() == next.host_str()
            && first.port_or_known_default() == next.port_or_known_default()
            && (first.scheme() == next.scheme() || next.scheme() == "https");
        if is_same_place && attempt.previous().len() <= MAX_REDIRECTS {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// A service address checked again before use: `secure` anywhere, `insecure` only to this
/// computer, nothing in the authority but the host and port.
pub(crate) fn service_url(
    text: &str,
    secure: &str,
    insecure: &str,
    part: VoicePart,
) -> Result<Url, VoiceError> {
    let refused = || VoiceError::NotConfigured {
        part,
        field: "address",
    };
    let url = Url::parse(text).map_err(|_| refused())?;
    let host = url.host_str().ok_or_else(refused)?.to_ascii_lowercase();
    let is_allowed = url.scheme() == secure
        || (url.scheme() == insecure && LOCAL_HOSTS.contains(&host.as_str()));
    if !is_allowed
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refused());
    }
    Ok(url)
}

/// The host of `url` for logs and errors.
pub(crate) fn host_of(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_owned()
}

/// A failed request as a voice error: time limits, connections and everything else. The
/// error's text is never kept: it shows the full URL.
pub(crate) fn request_error(part: VoicePart, host: &str, error: &reqwest::Error) -> VoiceError {
    if error.is_timeout() {
        VoiceError::Timeout { part }
    } else if error.is_connect() || error.is_request() || error.is_body() {
        VoiceError::unreachable(part, host, category(error))
    } else {
        VoiceError::service(part, "request", category(error))
    }
}

/// Whether trying again might help: the connection never got going.
pub(crate) fn is_connect_error(error: &reqwest::Error) -> bool {
    error.is_connect()
}

/// What went wrong, without the URL a `reqwest::Error` shows.
pub(crate) fn category(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else if error.is_redirect() {
        "redirect"
    } else if error.is_body() || error.is_decode() {
        "body"
    } else if error.is_builder() {
        "builder"
    } else {
        "request"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_addresses_are_checked_again() {
        let check = |text: &str| service_url(text, "https", "http", VoicePart::Llm);
        assert!(check("https://api.openai.com/v1").is_ok());
        assert!(check("http://127.0.0.1:11434/v1").is_ok());
        assert!(check("http://localhost/v1").is_ok());
        for refused in [
            "http://api.openai.com/v1",
            "https://user:pw@api.openai.com",
            "https://api.openai.com/v1?key=x",
            "https://api.openai.com/v1#x",
            "not a url",
        ] {
            assert!(check(refused).is_err(), "{refused}");
        }
        let asr = service_url(
            "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async",
            "wss",
            "ws",
            VoicePart::Asr,
        )
        .unwrap();
        assert_eq!(host_of(&asr), "openspeech.bytedance.com");
    }

    #[test]
    fn socks_addresses_carry_their_credentials() {
        let config = cm_instance::ProxyConfig {
            host: "::1".into(),
            port: 1080,
            auth: Some(cm_instance::ProxyAuth {
                username: "u".into(),
                password: zeroize::Zeroizing::new("p@ss".into()),
            }),
        };
        let url = socks_url(&config).unwrap();
        assert_eq!(url.scheme(), "socks5h");
        assert_eq!(url.host_str(), Some("[::1]"));
        assert_eq!(url.port(), Some(1080));
        assert_eq!(url.username(), "u");
        assert_eq!(url.password(), Some("p%40ss"));
    }

    #[test]
    fn every_route_builds_a_client() {
        assert!(client(&Route::direct(), Protocol::Http1).is_ok());
        let system = Route {
            way: Way::System,
            _lease: None,
        };
        assert!(client(&system, Protocol::Any).is_ok());
        let socks = Route {
            way: Way::Socks(Url::parse("socks5h://127.0.0.1:1080").unwrap()),
            _lease: None,
        };
        assert!(client(&socks, Protocol::Any).is_ok());
    }
}
