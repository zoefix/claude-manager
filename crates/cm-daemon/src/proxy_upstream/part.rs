//! One proxy of a route, and several joined into the one node Xray runs.

use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ValidationError, authority};
use cm_platform::SecretStore;
use cm_proto::{ApiError, DraftProxy};
use cm_proxy_link::{CoreSpec, Hop, LinkError, LinkSecret};

use super::{CoreUpstream, ServerName, Upstream, key_of, saved_core, saved_credentials};
use crate::errors::api;
use crate::handlers::proxies::link_error;
use crate::proxy_route;

/// A proxy with all it takes to connect to it.
pub(super) struct Part {
    /// Names it in errors.
    pub(super) name: String,
    host: Host,
    port: NonZeroU16,
    secret: LinkSecret,
}

impl Part {
    /// A saved proxy of a route. Blocking.
    pub(super) fn saved(secrets: &dyn SecretStore, proxy: &Proxy) -> Result<Self, ApiError> {
        let secret = stored_secret(secrets, proxy)
            .map_err(|error| error.with_param("proxy", proxy.name.as_str()))?;
        Ok(Self {
            name: proxy.name.as_str().to_owned(),
            host: proxy.host.clone(),
            port: proxy.port,
            secret,
        })
    }

    /// Settings as typed in the editor, named by their address.
    pub(super) fn typed(params: &DraftProxy) -> Result<Self, ApiError> {
        let (host, port, secret) = match &params.link {
            Some(link) => {
                let parsed = cm_proxy_link::parse(link).map_err(link_error)?;
                (parsed.host, parsed.port, parsed.secret)
            }
            None => {
                let host = Host::parse(&params.host).map_err(api)?;
                let port =
                    NonZeroU16::new(params.port).ok_or_else(|| api(ValidationError::Port))?;
                if let Some(credentials) = &params.credentials {
                    credentials.validate().map_err(api)?;
                }
                (host, port, LinkSecret::Socks(params.credentials.clone()))
            }
        };
        Ok(Self {
            name: authority(&host, port),
            host,
            port,
            secret,
        })
    }

    /// What it connects through when it goes through no other.
    pub(super) fn alone(self) -> Upstream {
        match self.secret {
            LinkSecret::Socks(credentials) => Upstream::Socks(crate::proxy_check::draft_config(
                &self.host,
                self.port,
                credentials.as_ref(),
            )),
            LinkSecret::Core(spec) => Upstream::Core(CoreUpstream::alone(
                spec,
                authority(&self.host, self.port),
                &self.name,
            )),
        }
    }

    /// It and `fronts`, the nearest first, as one node: each is dialed through the next, and
    /// only the last by this computer.
    pub(super) fn behind(self, fronts: Vec<Self>) -> Result<CoreUpstream, ApiError> {
        let name = self.name.clone();
        let label = authority(&self.host, self.port);
        let mut parts = vec![self];
        parts.extend(fronts);
        // Checked when a front is chosen; here again, since what can't be carried might
        // otherwise leave this computer directly.
        let refused = parts
            .split_last()
            .and_then(|(_, before)| before.iter().find(|part| part.is_dialed_over_udp()));
        if let Some(part) = refused {
            return Err(proxy_route::over_udp(&part.name));
        }
        let hops: Vec<Hop<'_>> = parts.iter().map(Self::hop).collect();
        let spec = CoreSpec::join(&hops).map_err(|error| match error {
            LinkError::TooManyServers => proxy_route::too_many_servers(&name),
            error => link_error(error).with_param("proxy", name.as_str()),
        })?;
        Ok(CoreUpstream {
            key: key_of(&spec),
            servers: parts.iter().flat_map(Self::servers).collect(),
            spec,
            label,
        })
    }

    fn hop(&self) -> Hop<'_> {
        match &self.secret {
            LinkSecret::Socks(credentials) => Hop::Socks {
                host: &self.host,
                port: self.port,
                credentials: credentials.as_ref(),
            },
            LinkSecret::Core(spec) => Hop::Node(spec),
        }
    }

    fn servers(&self) -> Vec<ServerName> {
        ServerName::of(&self.name, self.core())
    }

    fn is_dialed_over_udp(&self) -> bool {
        self.core().is_some_and(CoreSpec::is_dialed_over_udp)
    }

    fn core(&self) -> Option<&CoreSpec> {
        match &self.secret {
            LinkSecret::Core(spec) => Some(spec),
            LinkSecret::Socks(_) => None,
        }
    }
}

fn stored_secret(secrets: &dyn SecretStore, proxy: &Proxy) -> Result<LinkSecret, ApiError> {
    if let Some(spec) = saved_core(secrets, proxy)? {
        return Ok(LinkSecret::Core(spec));
    }
    saved_credentials(secrets, proxy).map(LinkSecret::Socks)
}
