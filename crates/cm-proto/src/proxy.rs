//! Checking proxy servers and following how well they work for each account.

use cm_model::{InstanceId, Provider, ProxyCredentials, ProxyId, ProxyProtocol};
use serde::{Deserialize, Serialize};

/// Proxy settings to check before they are saved.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DraftProxy {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub credentials: Option<ProxyCredentials>,
    /// A share link or Xray outbound JSON; replaces `host`, `port` and `credentials`.
    #[serde(default)]
    pub link: Option<String>,
    /// Checks what is stored for this proxy instead, `front` aside; the fields above are then
    /// left empty.
    #[serde(default)]
    pub saved: Option<ProxyId>,
    /// The saved proxy to go through first.
    #[serde(default)]
    pub front: Option<ProxyId>,
    /// As in [`RecheckProxy`]; absent, those of the accounts that go through `saved`, or of all
    /// accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub providers: Option<Vec<Provider>>,
}

impl std::fmt::Debug for DraftProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DraftProxy")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("credentials", &self.credentials)
            .field("link", &self.link.as_ref().map(|_| "<redacted>"))
            .field("saved", &self.saved)
            .field("front", &self.front)
            .field("providers", &self.providers)
            .finish()
    }
}

/// Params of `proxy.recheck`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RecheckProxy {
    pub id: ProxyId,
    /// The agents to look for the exit of, such as those picked for an account that is about to be
    /// made: each has its own say in whom to ask, and nobody else is asked. Absent, those of the
    /// accounts that go through the proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub providers: Option<Vec<Provider>>,
}

/// Params of `proxy.parseLink`.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyLink {
    pub link: String,
}

impl std::fmt::Debug for ProxyLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyLink")
            .field("link", &"<redacted>")
            .finish()
    }
}

/// What a share link describes, without any of its secrets. Result of `proxy.parseLink`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyLinkPreview {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub detail: Option<String>,
    /// The link's own name (`#fragment`, VMess `ps`), to suggest as the proxy's name.
    pub name: Option<String>,
    /// SOCKS5 user name and password are in the link. Those of a server pasted with a front
    /// node count as part of the node.
    pub has_credentials: bool,
    /// The node sends its secrets without TLS (plain VLESS or Trojan, allowed only on this
    /// computer or the local network); always false for SOCKS5.
    #[serde(default)]
    pub insecure: bool,
    /// This computer reaches the node over UDP, so it can't go through another proxy.
    #[serde(default)]
    pub over_udp: bool,
}

/// What a proxy check found: the address Claude sees, asked through the proxy, or the one other
/// sites see while Claude's own site does not say, and for those who do without Claude.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyCheck {
    pub exit_ip: String,
    /// ISO 3166-1 alpha-2 code of the exit address, when the service reports one.
    pub country: Option<String>,
    /// How long the whole request through the proxy took.
    pub latency_ms: u32,
    #[serde(default)]
    pub location: Option<ProxyLocation>,
    /// The proxy sends sites different ways: other sites see it in another country than Claude.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_split: bool,
    /// The address other sites see, when Claude sees another one of the same way out. A person's
    /// correction of either address counts for this exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub others_ip: Option<String>,
}

/// Approximate metadata for the independently confirmed public exit address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyLocation {
    pub country: String,
    pub country_code: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub timezone: Option<String>,
    pub source: String,
}

/// How an account's connections through its proxy are going.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ProxyHealth {
    /// Nothing tried since the proxy was set.
    Unknown,
    Healthy,
    /// Recent failures; new connections are still tried.
    Degraded,
    /// New connections fail at once until the proxy answers again.
    Down,
    /// The proxy rejected the user name or password.
    AuthFailed,
}

/// Data of the `proxy.health` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyHealthChanged {
    pub instance: InstanceId,
    pub proxy: Option<ProxyId>,
    pub health: ProxyHealth,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn health_and_checks_have_the_documented_shapes() {
        assert_eq!(
            serde_json::to_value(ProxyHealth::AuthFailed).unwrap(),
            json!("authFailed")
        );
        let check = ProxyCheck {
            exit_ip: "203.0.113.7".into(),
            country: Some("JP".into()),
            latency_ms: 812,
            location: None,
            is_split: false,
            others_ip: None,
        };
        let shown =
            json!({"exitIp": "203.0.113.7", "country": "JP", "latencyMs": 812, "location": null});
        assert_eq!(serde_json::to_value(&check).unwrap(), shown);
        let beside = ProxyCheck {
            others_ip: Some("203.0.113.8".into()),
            ..check.clone()
        };
        let mut shown_beside = shown;
        shown_beside["othersIp"] = "203.0.113.8".into();
        assert_eq!(serde_json::to_value(&beside).unwrap(), shown_beside);
        let split = ProxyCheck {
            is_split: true,
            ..check
        };
        assert_eq!(serde_json::to_value(&split).unwrap()["isSplit"], true);
        let draft: DraftProxy =
            serde_json::from_value(json!({"host": "127.0.0.1", "port": 1080})).unwrap();
        assert!(draft.credentials.is_none());
    }

    #[test]
    fn whom_a_check_is_for_goes_unsaid_unless_somebody_picks() {
        let id = ProxyId::generate();
        let usual = RecheckProxy {
            id,
            providers: None,
        };
        assert_eq!(serde_json::to_value(&usual).unwrap(), json!({"id": id}));
        let picked = json!({"id": id, "providers": ["codex"]});
        let picked: RecheckProxy = serde_json::from_value(picked).unwrap();
        assert_eq!(picked.providers, Some(vec![Provider::Codex]));

        let typed = json!({"host": "127.0.0.1", "port": 1080});
        let draft: DraftProxy = serde_json::from_value(typed.clone()).unwrap();
        assert_eq!(draft.providers, None);
        assert!(!serde_json::to_string(&draft).unwrap().contains("providers"));
        let mut picked = typed;
        picked["providers"] = json!(["claude", "codex"]);
        let draft: DraftProxy = serde_json::from_value(picked).unwrap();
        assert_eq!(draft.providers.as_deref(), Some(&Provider::ALL[..]));
    }

    #[test]
    fn older_proxy_checks_decode_without_location_metadata() {
        let check: ProxyCheck = serde_json::from_value(
            json!({"exitIp": "203.0.113.7", "country": "US", "latencyMs": 84}),
        )
        .unwrap();
        assert!(check.location.is_none());
        assert!(!check.is_split);
        assert!(check.others_ip.is_none());
        let check = ProxyCheck {
            location: Some(ProxyLocation {
                country: "United States".into(),
                country_code: Some("US".into()),
                city: Some("Chicago".into()),
                region: Some("Illinois".into()),
                timezone: Some("America/Chicago".into()),
                source: "ipwho.is".into(),
            }),
            others_ip: Some("203.0.113.8".into()),
            ..check
        };
        let value = serde_json::to_value(&check).unwrap();
        assert_eq!(value["location"]["countryCode"], "US");
        assert_eq!(value["location"]["timezone"], "America/Chicago");
        assert_eq!(serde_json::from_value::<ProxyCheck>(value).unwrap(), check);
    }
}

#[cfg(test)]
mod redaction_tests {
    use super::*;

    #[test]
    fn debug_output_never_shows_a_link() {
        let secret = "vless://0192f7a0-0001-7000-8000-00000000abcd@node.example:443";
        let draft = DraftProxy {
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(secret.into()),
            saved: None,
            front: None,
            providers: None,
        };
        let link = ProxyLink {
            link: secret.into(),
        };
        let new = crate::NewProxy {
            name: "n".into(),
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(secret.into()),
            front: None,
        };
        let patch = crate::ProxyPatch {
            link: Some(secret.into()),
            ..crate::ProxyPatch::default()
        };
        for text in [
            format!("{draft:?}"),
            format!("{link:?}"),
            format!("{new:?}"),
            format!("{patch:?}"),
        ] {
            assert!(!text.contains("0192f7a0"), "{text}");
            assert!(text.contains("<redacted>"), "{text}");
        }
    }
}
