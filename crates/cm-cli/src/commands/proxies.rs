use cm_model::{Proxy, ProxyCredentials, ProxyId, ProxyProtocol, authority};
use cm_proto::method;
use cm_proto::{ApiError, ErrorCode, InstanceView, NewProxy, ProxyTarget};

use super::accounts::find_proxy;
use super::proxy_link::read_link;
use crate::app::{App, Failure};
use crate::cli::ProxyCommand;
use crate::i18n::Texts;
use crate::output::{GOOD, Table, print_json};
use crate::terminal::read_secret;

pub(crate) async fn run(app: &mut App, command: ProxyCommand) -> Result<i32, Failure> {
    match command {
        ProxyCommand::List { json } => list(app, json).await,
        ProxyCommand::Add {
            name,
            address,
            user,
            link,
            front,
        } => match link {
            Some(link) => add_from_link(app, name, link, front).await,
            // clap asks for the address when there is no link.
            None => {
                let address = address.as_deref().unwrap_or_default();
                add(app, name, address, user, front).await
            }
        },
        ProxyCommand::Test { name } => test(app, &name).await,
        ProxyCommand::Remove { name } => {
            let proxy = find_proxy(app, &name).await?;
            app.call::<method::ProxyDelete>(ProxyTarget { id: proxy.id })
                .await?;
            println!(
                "{}",
                app.texts()
                    .format("proxy.removed", &[("name", &proxy.name)])
            );
            Ok(0)
        }
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let proxies = app.call::<method::ProxyList>(()).await?;
    if json {
        print_json(&proxies)?;
        return Ok(0);
    }
    let instances = app.call::<method::InstanceList>(()).await?;
    let texts = app.texts();
    if proxies.is_empty() {
        println!("{}", texts.get("proxy.none"));
        return Ok(0);
    }
    anstream::print!("{}", proxies_table(texts, &proxies, &instances).render());
    Ok(0)
}

fn proxies_table(texts: Texts, proxies: &[Proxy], instances: &[InstanceView]) -> Table {
    let has_fronts = proxies.iter().any(|proxy| proxy.front_id.is_some());
    let mut headers = vec!["proxy.name", "proxy.protocol", "proxy.address"];
    if has_fronts {
        headers.push("proxy.front");
    }
    headers.extend(["proxy.password", "proxy.accounts"]);
    let headers = headers
        .iter()
        .map(|key| texts.get(key).to_owned())
        .collect();
    let mut table = Table::new(headers);
    for proxy in proxies {
        let users: Vec<String> = instances
            .iter()
            .filter(|view| view.instance.proxy_id == Some(proxy.id))
            .map(|view| view.instance.command())
            .collect();
        let password = match (is_plain_socks(proxy), proxy.has_credentials) {
            (true, true) => texts.get("word.yes"),
            (true, false) => texts.get("word.no"),
            (false, _) => "—",
        };
        let mut row = vec![
            proxy.name.to_string(),
            protocol_summary(texts, proxy),
            authority(&proxy.host, proxy.port),
        ];
        if has_fronts {
            row.push(front_name(proxy, proxies));
        }
        row.push(password.to_owned());
        row.push(if users.is_empty() {
            "—".to_owned()
        } else {
            users.join(", ")
        });
        table.push(row);
    }
    table
}

/// The proxy it goes through first. One missing from the list shows as its id: a dash would
/// say that it connects directly.
fn front_name(proxy: &Proxy, proxies: &[Proxy]) -> String {
    let Some(id) = proxy.front_id else {
        return "—".to_owned();
    };
    proxies
        .iter()
        .find(|front| front.id == id)
        .map_or_else(|| id.to_string(), |front| front.name.to_string())
}

/// How a protocol is written for people.
fn protocol_name(protocol: ProxyProtocol) -> &'static str {
    match protocol {
        ProxyProtocol::Socks5 => "SOCKS5",
        ProxyProtocol::Http => "HTTP",
        ProxyProtocol::Shadowsocks => "Shadowsocks",
        ProxyProtocol::Vmess => "VMess",
        ProxyProtocol::Vless => "VLESS",
        ProxyProtocol::Trojan => "Trojan",
        ProxyProtocol::Hysteria2 => "Hysteria2",
        ProxyProtocol::Wireguard => "WireGuard",
    }
}

/// The protocol and its transport, such as "VLESS · REALITY · TCP".
fn protocol_summary(texts: Texts, proxy: &Proxy) -> String {
    const SEPARATOR: &str = " · ";
    let mut parts = vec![protocol_name(proxy.protocol)];
    // The daemon checks the detail too; anything else could steer the terminal.
    if let Some(detail) = proxy
        .detail
        .as_deref()
        .filter(|detail| Proxy::is_valid_detail(detail))
    {
        parts.extend(detail.split(SEPARATOR).map(|part| match part {
            // The rest are names, the same in every language.
            "chained" => texts.get("proxy.chained"),
            name => name,
        }));
    }
    parts.join(SEPARATOR)
}

/// Whether the user name and password are kept apart from the proxy's settings: only for a
/// SOCKS5 server on its own. One behind a front node has a detail, and carries its secrets as
/// other links do.
fn is_plain_socks(proxy: &Proxy) -> bool {
    proxy.protocol == ProxyProtocol::Socks5 && proxy.detail.is_none()
}

fn added_message(texts: Texts, proxy: &Proxy) -> String {
    let address = authority(&proxy.host, proxy.port);
    if is_plain_socks(proxy) {
        texts.format(
            "proxy.added",
            &[("name", &proxy.name), ("address", &address)],
        )
    } else {
        texts.format(
            "proxy.added_protocol",
            &[
                ("name", &proxy.name),
                ("protocol", &protocol_summary(texts, proxy)),
                ("address", &address),
            ],
        )
    }
}

async fn add(
    app: &mut App,
    name: String,
    address: &str,
    user: Option<String>,
    front: Option<String>,
) -> Result<i32, Failure> {
    let (host, port) = split_address(app.texts(), address)?;
    // Before the password is asked for.
    let front = find_front(app, front).await?;
    let credentials = match user {
        Some(username) => {
            let question = app
                .texts()
                .format("proxy.password_prompt", &[("user", &username)]);
            let password = read_secret(question)
                .await
                .map_err(|error| Failure::Message(error.to_string()))?
                .ok_or(Failure::Exit(130))?;
            Some(ProxyCredentials { username, password })
        }
        None => None,
    };
    let proxy = app
        .call::<method::ProxyCreate>(NewProxy {
            name,
            host,
            port,
            credentials,
            link: None,
            front,
        })
        .await?;
    println!("{}", added_message(app.texts(), &proxy));
    Ok(0)
}

/// Adds a proxy from a share link or Xray outbound JSON, which the daemon reads.
async fn add_from_link(
    app: &mut App,
    name: String,
    link: String,
    front: Option<String>,
) -> Result<i32, Failure> {
    // Connecting first asks in the language the user picked, and before anything is typed.
    app.client().await?;
    let front = find_front(app, front).await?;
    let mut link = read_link(app.texts(), link).await?;
    let proxy = app
        .call::<method::ProxyCreate>(NewProxy {
            name,
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(std::mem::take(&mut *link)),
            front,
        })
        .await?;
    println!("{}", added_message(app.texts(), &proxy));
    Ok(0)
}

/// The proxy named by `--front`.
async fn find_front(app: &mut App, front: Option<String>) -> Result<Option<ProxyId>, Failure> {
    match front {
        Some(front) => Ok(Some(find_proxy(app, &front).await?.id)),
        None => Ok(None),
    }
}

/// Asks for the exit address through the proxy: "Connected · IP · country · latency".
async fn test(app: &mut App, name: &str) -> Result<i32, Failure> {
    let proxy = find_proxy(app, name).await?;
    let check = app
        .call::<method::ProxyTest>(ProxyTarget { id: proxy.id })
        .await?;
    let texts = app.texts();
    let line = match &check.country {
        Some(country) => texts.format(
            "proxy.connected",
            &[
                ("ip", &check.exit_ip),
                ("country", country),
                ("latency", &check.latency_ms),
            ],
        ),
        None => texts.format(
            "proxy.connected_no_country",
            &[("ip", &check.exit_ip), ("latency", &check.latency_ms)],
        ),
    };
    anstream::println!("{GOOD}{line}{GOOD:#}");
    Ok(0)
}

/// Splits `host:port` or `[ipv6]:port`. The daemon checks the host itself.
fn split_address(texts: Texts, address: &str) -> Result<(String, u16), Failure> {
    let address = address.trim();
    // Never repeat a link back: it holds the proxy's secrets.
    if address.contains("://") || address.starts_with('{') {
        return Err(Failure::Message(
            texts.get("proxy.address_is_link").to_owned(),
        ));
    }
    let parts = match address.strip_prefix('[') {
        Some(rest) => rest
            .split_once("]:")
            .map(|(host, port)| (format!("[{host}]"), port)),
        None => address
            .rsplit_once(':')
            .filter(|(host, _)| !host.contains(':'))
            .map(|(host, port)| (host.to_owned(), port)),
    };
    let Some((host, port)) = parts else {
        return Err(Failure::Message(
            texts.format("proxy.address_invalid", &[("address", &address)]),
        ));
    };
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| {
            Failure::Api(ApiError::new(
                ErrorCode::InvalidPort,
                "the port must be 1 to 65535",
            ))
        })?;
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use cm_model::{Host, Language, ProxyName};
    use jiff::Timestamp;

    use super::*;

    const PROTOCOLS: [&str; 8] = [
        "socks5",
        "http",
        "shadowsocks",
        "vmess",
        "vless",
        "trojan",
        "hysteria2",
        "wireguard",
    ];

    fn proxy(name: &str, protocol: ProxyProtocol, detail: Option<&str>) -> Proxy {
        Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse(name).unwrap(),
            host: Host::parse("node.example.com").unwrap(),
            port: NonZeroU16::new(443).unwrap(),
            has_credentials: false,
            protocol,
            detail: detail.map(str::to_owned),
            front_id: None,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn every_protocol_has_its_usual_spelling() {
        let names: Vec<&str> = PROTOCOLS
            .iter()
            .map(|text| protocol_name(ProxyProtocol::parse(text).unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                "SOCKS5",
                "HTTP",
                "Shadowsocks",
                "VMess",
                "VLESS",
                "Trojan",
                "Hysteria2",
                "WireGuard",
            ]
        );
        for text in PROTOCOLS {
            let protocol = ProxyProtocol::parse(text).unwrap();
            assert_eq!(
                protocol_name(protocol).to_ascii_lowercase(),
                protocol.as_str()
            );
        }
    }

    #[test]
    fn the_list_shows_each_protocol_and_passwords_only_for_socks5() {
        let mut home = proxy("home", ProxyProtocol::Socks5, None);
        home.has_credentials = true;
        let proxies = [
            home,
            proxy("plain", ProxyProtocol::Socks5, None),
            proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP")),
            proxy("hk", ProxyProtocol::Hysteria2, None),
            proxy("odd", ProxyProtocol::Trojan, Some("\u{1b}[2J")),
            proxy("exit", ProxyProtocol::Socks5, Some("chained")),
        ];
        let table = proxies_table(Texts::new(Language::En), &proxies, &[]).render();
        let table = anstream::adapter::strip_str(&table).to_string();
        let lines: Vec<&str> = table.lines().map(str::trim_end).collect();
        assert_eq!(
            lines,
            [
                "NAME   PROTOCOL                       ADDRESS               PASSWORD  ACCOUNTS",
                "home   SOCKS5                         node.example.com:443  yes       —",
                "plain  SOCKS5                         node.example.com:443  no        —",
                "tokyo  VLESS · REALITY · TCP          node.example.com:443  —         —",
                "hk     Hysteria2                      node.example.com:443  —         —",
                "odd    Trojan                         node.example.com:443  —         —",
                "exit   SOCKS5 · through a front node  node.example.com:443  —         —",
            ],
            "{table}"
        );
    }

    #[test]
    fn the_list_says_which_proxy_another_one_goes_through() {
        let tokyo = proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP"));
        let mut exit = proxy("exit", ProxyProtocol::Socks5, None);
        exit.has_credentials = true;
        exit.front_id = Some(tokyo.id);
        let lines = |proxies: &[Proxy]| -> Vec<String> {
            let table = proxies_table(Texts::new(Language::En), proxies, &[]).render();
            let table = anstream::adapter::strip_str(&table).to_string();
            table
                .lines()
                .map(|line| line.trim_end().to_owned())
                .collect()
        };
        assert_eq!(
            lines(&[tokyo.clone(), exit.clone()]),
            [
                "NAME   PROTOCOL               ADDRESS               THROUGH  PASSWORD  ACCOUNTS",
                "tokyo  VLESS · REALITY · TCP  node.example.com:443  —        —         —",
                "exit   SOCKS5                 node.example.com:443  tokyo    yes       —",
            ]
        );
        let id = tokyo.id.to_string();
        let alone = lines(&[exit]);
        assert!(alone[1].contains(&id), "{alone:?}");
    }

    #[test]
    fn adding_names_the_protocol_unless_it_is_plain_socks5() {
        let texts = Texts::new(Language::En);
        assert_eq!(
            added_message(texts, &proxy("home", ProxyProtocol::Socks5, None)),
            "Added proxy server home (node.example.com:443)."
        );
        assert_eq!(
            added_message(
                texts,
                &proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP"))
            ),
            "Added proxy server tokyo (VLESS · REALITY · TCP · node.example.com:443)."
        );
        assert_eq!(
            added_message(
                texts,
                &proxy("exit", ProxyProtocol::Socks5, Some("chained"))
            ),
            "Added proxy server exit (SOCKS5 · through a front node · node.example.com:443)."
        );
        let zh_tw = Texts::new(Language::ZhTw);
        assert_eq!(
            added_message(zh_tw, &proxy("hk", ProxyProtocol::Hysteria2, None)),
            "已加入代理伺服器「hk」（Hysteria2 · node.example.com:443）。"
        );
    }

    #[test]
    fn a_front_node_is_named_in_the_users_language() {
        let exit = proxy("exit", ProxyProtocol::Socks5, Some("TLS · chained"));
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let summary = format!("SOCKS5 · TLS · {}", texts.get("proxy.chained"));
            let table = proxies_table(texts, std::slice::from_ref(&exit), &[]).render();
            for shown in [table, added_message(texts, &exit)] {
                assert!(shown.contains(&summary), "{language}: {shown}");
                assert!(!shown.contains("chained"), "{language}: {shown}");
            }
        }
    }

    #[test]
    fn a_link_given_as_an_address_is_not_repeated() {
        let texts = Texts::new(Language::En);
        for address in [
            "vless://secret-uuid@example.com:443",
            "{\"type\":\"trojan\",\"password\":\"secret-uuid\"}",
        ] {
            let Err(Failure::Message(message)) = split_address(texts, address) else {
                panic!("{address} was accepted");
            };
            assert!(message.contains("--link -"), "{message}");
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn splits_host_and_port() {
        let texts = Texts::new(Language::En);
        let parsed = |address| split_address(texts, address).ok();
        assert_eq!(parsed("127.0.0.1:1080"), Some(("127.0.0.1".into(), 1080)));
        assert_eq!(
            parsed("proxy.example.com:443"),
            Some(("proxy.example.com".into(), 443))
        );
        assert_eq!(parsed("[::1]:1080"), Some(("[::1]".into(), 1080)));
        assert_eq!(parsed("::1:1080"), None);
        assert_eq!(parsed("example.com"), None);
        assert_eq!(parsed("example.com:0"), None);
        assert_eq!(parsed("example.com:70000"), None);
    }
}
