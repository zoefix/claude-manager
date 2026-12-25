//! Where a proxy exits, as Claude's site and the address and location services tell it.

use cm_instance::GeolocationService;
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::{Environment, Locale, ProxyLocationOverride, Timezone};
use serde_json::json;
use url::Url;

use crate::common::real::{CLAUDE_HOST, TRACE_HOST, exit_ip_service};

const LOCATION_HOST: &str = "geo.cm-test.invalid";

pub struct Place {
    pub ip: &'static str,
    code: &'static str,
    country: &'static str,
    city: &'static str,
    pub timezone: &'static str,
    locale: &'static str,
}

pub const TOKYO: Place = Place {
    ip: "203.0.113.7",
    code: "JP",
    country: "Japan",
    city: "Tokyo",
    timezone: "Asia/Tokyo",
    locale: "ja_JP.UTF-8",
};

/// Another address of the same way out.
pub const TOKYO_TOO: Place = Place {
    ip: "203.0.113.8",
    ..TOKYO
};

pub const BERLIN: Place = Place {
    ip: "203.0.113.49",
    code: "DE",
    country: "Germany",
    city: "Berlin",
    timezone: "Europe/Berlin",
    locale: "de_DE.UTF-8",
};

pub const CHICAGO: Place = Place {
    ip: "198.51.100.138",
    code: "US",
    country: "United States",
    city: "Chicago",
    timezone: "America/Chicago",
    locale: "en_US.UTF-8",
};

impl Place {
    /// What an account that follows a proxy which exits here has.
    pub fn environment(&self) -> Environment {
        environment(self.timezone, self.locale)
    }

    /// What a person says who knows that the address here is really in `place`.
    pub fn corrected_to(&self, place: &Place) -> ProxyLocationOverride {
        ProxyLocationOverride {
            exit_ip: self.ip.into(),
            country: place.country.into(),
            country_code: Some(place.code.into()),
            region: None,
            city: place.city.into(),
            timezone: Some(place.timezone.into()),
        }
    }

    fn traced(&self) -> String {
        format!("ip={}\nloc={}\n", self.ip, self.code)
    }

    fn located(&self) -> SocksReply {
        let answer = json!({
            "success": true,
            "ip": self.ip,
            "latitude": 12.5,
            "longitude": 34.5,
            "city": self.city,
            "region": self.city,
            "country": self.country,
            "country_code": self.code,
            "timezone": {"id": self.timezone},
        });
        SocksReply::Http(answer.to_string())
    }
}

pub fn environment(timezone: &str, locale: &str) -> Environment {
    Environment {
        timezone: Timezone::parse(timezone).unwrap(),
        locale: Locale::parse(locale).unwrap(),
    }
}

pub fn location_service() -> GeolocationService {
    GeolocationService::with_endpoints(
        Url::parse("http://search.cm-test.invalid/").unwrap(),
        Url::parse(&format!("http://{LOCATION_HOST}/")).unwrap(),
    )
    .unwrap()
    .with_exit_ip_service(exit_ip_service())
}

/// From now on `socks` exits at `place`. The location comes first and the usual address service
/// last, as a check may be on its way.
pub fn exits_at(socks: &MockSocks, place: &Place) {
    claude_sees(socks, place);
    others_see(socks, place);
}

/// Claude sees `socks` exit at `place` from now on, the only place that can be located then.
pub fn claude_sees(socks: &MockSocks, place: &Place) {
    socks.reply(LOCATION_HOST, 80, place.located());
    says(socks, CLAUDE_HOST, &place.traced());
}

/// Other sites see `socks` exit at `place` from now on.
pub fn others_see(socks: &MockSocks, place: &Place) {
    says(socks, TRACE_HOST, &place.traced());
}

/// Claude's site alone names `place` from now on; what can be located stays as it is.
pub fn claudes_site_names(socks: &MockSocks, place: &Place) {
    says(socks, CLAUDE_HOST, &place.traced());
}

/// From now on `socks` exits at `place`, and Claude's site does not answer.
pub fn only_others_see(socks: &MockSocks, place: &Place) {
    socks.reply(CLAUDE_HOST, 80, SocksReply::Refuse(0x05));
    socks.reply(LOCATION_HOST, 80, place.located());
    others_see(socks, place);
}

/// Only the country of `place` is known; the location service does not answer.
pub fn exits_in_the_country_of(socks: &MockSocks, place: &Place) {
    socks.reply(LOCATION_HOST, 80, SocksReply::Refuse(0x05));
    every_site_says(socks, &place.traced());
}

/// The address is known, and nothing about it.
pub fn exits_at_an_unknown_place(socks: &MockSocks) {
    socks.reply(LOCATION_HOST, 80, SocksReply::Refuse(0x05));
    every_site_says(socks, "ip=192.0.2.80\n");
}

/// The proxy connects, but no service tells even the address.
pub fn exits_without_an_address(socks: &MockSocks) {
    every_site_says(socks, "");
}

fn every_site_says(socks: &MockSocks, lines: &str) {
    says(socks, CLAUDE_HOST, lines);
    says(socks, TRACE_HOST, lines);
}

fn says(socks: &MockSocks, host: &str, lines: &str) {
    let answer = format!("fl=1\n{lines}");
    socks.reply(host, 80, SocksReply::Http(answer));
}

/// How often this proxy was asked where it exits. Every check connects to the address service
/// twice: to see that the proxy works, and for the answer.
pub fn checks(socks: &MockSocks) -> usize {
    connects(socks, TRACE_HOST).div_ceil(2)
}

/// How often Claude's site was asked through this proxy.
pub fn asks(socks: &MockSocks) -> usize {
    connects(socks, CLAUDE_HOST)
}

/// How often the location service was asked through this proxy.
pub fn lookups(socks: &MockSocks) -> usize {
    connects(socks, LOCATION_HOST)
}

fn connects(socks: &MockSocks, host: &str) -> usize {
    let connects = socks.connects();
    connects
        .iter()
        .filter(|connect| connect.host == host)
        .count()
}
