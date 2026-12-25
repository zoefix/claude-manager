#![allow(clippy::unwrap_used)]

use std::net::Ipv4Addr;

use url::Url;

use super::*;
use crate::testing::{MockSocks, SocksReply};

const NAME: &str = "claude.cm-test.invalid";
const TRACE: &str = "trace.cm-test.invalid";
const RESOLVER: &str = "8.8.8.8";
const SITE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 44);
const HOUR: Duration = Duration::from_secs(3600);
const REFUSED: SocksReply = SocksReply::Refuse(0x05);

fn service() -> ExitIpService {
    ExitIpService {
        claude_url: Url::parse(&format!("http://{NAME}/cdn-cgi/trace")).unwrap(),
        trace_url: Url::parse(&format!("http://{TRACE}/cdn-cgi/trace")).unwrap(),
        fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
        second_fallback_url: Url::parse("http://checkip.cm-test.invalid/").unwrap(),
    }
}

fn trace(ip: &str, country: &str) -> SocksReply {
    SocksReply::Http(format!("fl=1\nip={ip}\nloc={country}\n"))
}

/// An hour goes by at once.
async fn an_hour_later() {
    tokio::time::pause();
    tokio::time::advance(HOUR).await;
    tokio::time::resume();
}

struct Line {
    socks: MockSocks,
    watch: ExitWatch,
}

impl Line {
    /// Claude's site is silent, and other sites see the proxy in Hong Kong.
    async fn new() -> Self {
        let socks = MockSocks::start().await;
        socks.reply(RESOLVER, 53, SocksReply::Dns(SITE));
        let line = Self {
            socks,
            watch: ExitWatch::new(HOUR),
        };
        line.others(trace("203.0.113.7", "HK"));
        line
    }

    fn others(&self, reply: SocksReply) {
        self.socks.reply(TRACE, 80, reply);
    }

    fn claude(&self, reply: SocksReply) {
        self.socks.reply(&SITE.to_string(), 80, reply);
    }

    async fn try_look(&self, is_test: bool) -> Result<Exits, ExitIpError> {
        let proxy = self.socks.proxy();
        self.watch.look(&proxy, &service(), is_test).await
    }

    async fn look(&self) -> Exits {
        self.try_look(false).await.unwrap()
    }

    async fn try_look_without_claude(&self) -> Result<Exits, ExitIpError> {
        let proxy = self.socks.proxy();
        self.watch.look_without_claude(&proxy, &service()).await
    }

    async fn look_without_claude(&self) -> Exits {
        self.try_look_without_claude().await.unwrap()
    }

    /// How often Claude's site was asked, whether it answered or not.
    fn asks(&self) -> usize {
        let site = SITE.to_string();
        let connects = self.socks.connects();
        connects.iter().filter(|to| to.host == site).count()
    }
}

fn ip(exits: &Exits) -> String {
    exits.counts.ip.to_string()
}

#[tokio::test]
async fn claudes_exit_counts_when_the_proxy_sends_sites_different_ways() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    let exits = line.look().await;
    assert_eq!(ip(&exits), "198.51.100.9");
    assert_eq!(exits.counts.country.as_deref(), Some("US"));
    assert_eq!(exits.others.unwrap().ip.to_string(), "203.0.113.7");
    assert!(exits.is_split);
    assert!(!exits.awaits_claude);
}

#[tokio::test]
async fn other_addresses_of_one_country_are_no_split() {
    let line = Line::new().await;
    line.claude(trace("203.0.113.80", "HK"));
    let exits = line.look().await;
    assert_eq!(ip(&exits), "203.0.113.80");
    assert!(!exits.is_split);
    // Nor is a country that nobody tells.
    let line = Line::new().await;
    line.claude(SocksReply::Http("ip=198.51.100.9\n".into()));
    assert!(!line.look().await.is_split);
}

#[tokio::test]
async fn claudes_site_is_asked_once_an_hour() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    for _ in 0..4 {
        let exits = line.look().await;
        assert_eq!(ip(&exits), "198.51.100.9");
        assert!(exits.is_split);
    }
    assert_eq!(line.asks(), 1);
    line.claude(trace("198.51.100.70", "CA"));
    an_hour_later().await;
    assert_eq!(ip(&line.look().await), "198.51.100.70");
    assert_eq!(line.asks(), 2);
}

#[tokio::test]
async fn a_persons_test_always_asks() {
    let line = Line::new().await;
    for (asks, address) in [(1, "198.51.100.9"), (2, "198.51.100.10")] {
        line.claude(trace(address, "US"));
        let exits = line.try_look(true).await.unwrap();
        assert_eq!(ip(&exits), address);
        assert_eq!(line.asks(), asks);
    }
    line.look().await;
    assert_eq!(line.asks(), 2, "a test counts for the looks after it");
}

#[tokio::test]
async fn looks_at_the_same_time_share_one_answer() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    let (first, second, third) = tokio::join!(line.look(), line.look(), line.look());
    for exits in [first, second, third] {
        assert_eq!(ip(&exits), "198.51.100.9");
    }
    assert_eq!(line.asks(), 1);

    let silent = Line::new().await;
    let (first, second) = tokio::join!(silent.look(), silent.look());
    assert!(first.awaits_claude && second.awaits_claude);
    assert_eq!(silent.asks(), 1);
}

#[tokio::test]
async fn another_usual_exit_asks_at_once() {
    let line = Line::new().await;
    line.claude(trace("203.0.113.7", "HK"));
    line.look().await;
    line.others(trace("203.0.113.90", "JP"));
    line.claude(trace("203.0.113.90", "JP"));
    let exits = line.look().await;
    assert_eq!(ip(&exits), "203.0.113.90");
    assert!(!exits.is_split);
    assert_eq!(line.asks(), 2);
}

#[tokio::test]
async fn what_claude_was_told_holds_only_where_it_said_something() {
    // One way out for all sites: once other sites see another exit, Claude does too.
    let line = Line::new().await;
    line.claude(trace("203.0.113.7", "HK"));
    line.look().await;
    line.claude(REFUSED);
    line.others(trace("203.0.113.90", "JP"));
    assert_eq!(ip(&line.look().await), "203.0.113.90");

    // Ways of their own: what other sites see says nothing about Claude's.
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    line.look().await;
    line.claude(REFUSED);
    line.others(trace("203.0.113.90", "JP"));
    let exits = line.look().await;
    assert_eq!(ip(&exits), "198.51.100.9");
    assert!(exits.is_split && !exits.awaits_claude);
}

#[tokio::test]
async fn a_silent_site_is_asked_three_times_and_keeps_nobody_waiting() {
    let line = Line::new().await;
    for awaits_claude in [true, true, false, false, false] {
        let exits = line.look().await;
        assert_eq!(ip(&exits), "203.0.113.7");
        assert_eq!(exits.awaits_claude, awaits_claude);
        assert!(!exits.is_split);
    }
    assert_eq!(line.asks(), 3);
    an_hour_later().await;
    for _ in 0..2 {
        assert!(!line.look().await.awaits_claude, "nothing changed since");
    }
    assert_eq!(line.asks(), 4);
}

#[tokio::test]
async fn an_answer_that_names_no_exit_is_not_asked_for_again() {
    let away = "HTTP/1.1 302 Found\r\nLocation: http://trace.cm-test.invalid/cdn-cgi/trace\r\n\
        Content-Length: 0\r\nConnection: close\r\n\r\n";
    for reply in [
        SocksReply::Raw(away.into()),
        SocksReply::Raw("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".into()),
        SocksReply::Http("<html>Just a moment...</html>".into()),
    ] {
        let line = Line::new().await;
        line.claude(reply.clone());
        for _ in 0..3 {
            let exits = line.look().await;
            assert_eq!(ip(&exits), "203.0.113.7", "{reply:?}");
            assert!(!exits.awaits_claude, "{reply:?}");
        }
        assert_eq!(line.asks(), 1, "{reply:?}");
    }
}

#[tokio::test]
async fn an_exit_that_never_rests_asks_six_times_at_most() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    for last in 1..=12 {
        line.others(trace(&format!("203.0.113.{last}"), "HK"));
        assert_eq!(ip(&line.look().await), "198.51.100.9");
    }
    assert_eq!(line.asks(), 6);
    line.try_look(true).await.unwrap();
    assert_eq!(line.asks(), 7, "a person's test is never held back");
    an_hour_later().await;
    line.look().await;
    assert_eq!(line.asks(), 8);
}

#[tokio::test]
async fn a_proxy_that_failed_is_asked_again() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    line.look().await;
    line.watch.doubt();
    line.look().await;
    assert_eq!(line.asks(), 2);

    // It lets nothing through for a while, longer than there are tries.
    line.claude(REFUSED);
    line.others(REFUSED);
    for _ in 0..10 {
        line.try_look(false).await.unwrap_err();
    }
    line.others(trace("203.0.113.7", "HK"));
    line.claude(trace("198.51.100.70", "CA"));
    assert_eq!(ip(&line.look().await), "198.51.100.70");
}

#[tokio::test]
async fn claudes_site_alone_is_enough() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    line.others(REFUSED);
    for asks in [1, 2] {
        for _ in 0..8 {
            let exits = line.look().await;
            assert_eq!(ip(&exits), "198.51.100.9");
            assert_eq!(exits.others, None);
            assert!(!exits.is_split);
        }
        assert_eq!(line.asks(), asks);
        an_hour_later().await;
    }
    line.claude(REFUSED);
    for is_test in [false, true, false] {
        line.try_look(is_test).await.unwrap_err();
    }
}

#[tokio::test]
async fn other_sites_that_fall_silent_are_worth_one_ask() {
    let line = Line::new().await;
    line.claude(trace("203.0.113.80", "HK"));
    line.look().await;
    line.others(REFUSED);
    for _ in 0..8 {
        let exits = line.look().await;
        assert_eq!(ip(&exits), "203.0.113.80");
        assert_eq!(exits.others.unwrap().ip.to_string(), "203.0.113.7");
    }
    assert_eq!(line.asks(), 2);

    // They see another exit when they are back.
    line.others(trace("203.0.113.90", "JP"));
    line.claude(trace("203.0.113.91", "JP"));
    assert_eq!(ip(&line.look().await), "203.0.113.91");
    assert_eq!(line.asks(), 3);
}

#[tokio::test]
async fn a_country_told_once_stands_for_its_address() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    line.look().await;
    // The service asked next tells the address alone.
    line.others(SocksReply::Http("fl=1\n".into()));
    let address = SocksReply::Http("203.0.113.7".into());
    line.socks.reply("ip.cm-test.invalid", 80, address);
    let exits = line.look().await;
    assert_eq!(exits.others.unwrap().country.as_deref(), Some("HK"));
    assert!(exits.is_split);
}

#[tokio::test]
async fn for_those_without_claude_its_site_is_never_asked() {
    let line = Line::new().await;
    line.claude(trace("198.51.100.9", "US"));
    for (address, country) in [("203.0.113.7", "HK"), ("203.0.113.90", "JP")] {
        line.others(trace(address, country));
        for _ in 0..2 {
            let exits = line.look_without_claude().await;
            assert_eq!(ip(&exits), address);
            assert_eq!(exits.counts.country.as_deref(), Some(country));
            assert_eq!(exits.others, Some(exits.counts));
            assert!(!exits.is_split && !exits.awaits_claude);
        }
        an_hour_later().await;
    }
    // Not even its name is looked up.
    let connects = line.socks.connects();
    assert!(connects.iter().all(|to| to.host == TRACE), "{connects:?}");

    // Somebody has it now, and then nobody again.
    assert_eq!(ip(&line.look().await), "198.51.100.9");
    assert_eq!(ip(&line.look_without_claude().await), "203.0.113.90");
    assert_eq!(line.asks(), 1);
    assert_eq!(ip(&line.look().await), "198.51.100.9");
    assert_eq!(line.asks(), 1, "what it told still holds");
}

#[tokio::test]
async fn what_happens_without_claude_counts_once_it_is_there_again() {
    let line = Line::new().await;
    line.claude(trace("203.0.113.7", "HK"));
    line.look().await;
    // The same address, by a service that tells no country.
    line.others(SocksReply::Http("fl=1\n".into()));
    let address = SocksReply::Http("203.0.113.7".into());
    line.socks.reply("ip.cm-test.invalid", 80, address);
    let exits = line.look_without_claude().await;
    assert_eq!(exits.counts.country.as_deref(), Some("HK"));

    // Another way out, and then none at all.
    line.others(trace("203.0.113.90", "JP"));
    line.look_without_claude().await;
    line.claude(trace("203.0.113.90", "JP"));
    assert_eq!(ip(&line.look().await), "203.0.113.90");
    assert_eq!(line.asks(), 2);
    line.others(REFUSED);
    line.socks.reply("ip.cm-test.invalid", 80, REFUSED);
    line.try_look_without_claude().await.unwrap_err();
    line.others(trace("203.0.113.90", "JP"));
    line.look().await;
    assert_eq!(line.asks(), 3);
}

#[tokio::test]
async fn a_proxy_that_is_gone_is_no_exit_from_earlier() {
    for others in [trace("203.0.113.7", "HK"), REFUSED] {
        let line = Line::new().await;
        line.claude(trace("198.51.100.9", "US"));
        line.others(others);
        line.look().await;
        let Line { socks, watch } = line;
        let proxy = socks.proxy();
        drop(socks);
        // Give the listener a moment to close.
        tokio::task::yield_now().await;
        for is_test in [false, true] {
            let error = watch.look(&proxy, &service(), is_test).await.unwrap_err();
            assert!(matches!(error, ExitIpError::Proxy(_)), "{error:?}");
        }
    }
}
