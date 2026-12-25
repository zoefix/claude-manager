use std::collections::{BTreeMap, BTreeSet};

use cm_model::{Locale, ProxyLocationOverride, Timezone};
use cm_proto::{ProxyCheck, ProxyLocation};
use pretty_assertions::assert_eq;

use super::super::countries::{Country, LOCALES};
use super::super::zone_names::{LISTED_BY_OLD_NAMES, RENAMED, is_place};
use super::{Decision, Exit, decide};
use crate::proxy_check::Checked;

const EXIT_IP: &str = "198.51.100.138";
const APP_TABLES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../apps/desktop/src/features/accounts/regionDefaults.ts"
));

fn exit(country: Option<&str>, timezone: Option<&str>) -> Exit {
    Exit {
        ip: EXIT_IP.to_owned(),
        others_ip: None,
        country: country.map(str::to_owned),
        timezone: timezone.map(str::to_owned),
        awaits_claude: false,
    }
}

fn los_angeles() -> Exit {
    exit(Some("US"), Some("America/Los_Angeles"))
}

fn zone(name: &str) -> Timezone {
    Timezone::parse(name).unwrap()
}

/// What an account that has the time zone `current` gets, without a correction.
fn decided(exit: &Exit, current: &str) -> Option<Decision> {
    decide(exit, None, &zone(current))
}

fn timezone_for(country: &str, current: &str) -> String {
    let decision = decided(&exit(Some(country), None), current).unwrap();
    decision.timezone.to_string()
}

fn correction(country_code: Option<&str>, timezone: Option<&str>) -> ProxyLocationOverride {
    ProxyLocationOverride {
        exit_ip: EXIT_IP.to_owned(),
        country: "United States".to_owned(),
        country_code: country_code.map(str::to_owned),
        region: Some("Illinois".to_owned()),
        city: "Chicago".to_owned(),
        timezone: timezone.map(str::to_owned),
    }
}

#[test]
fn the_exit_names_the_time_zone_and_its_country_the_language() {
    assert_eq!(
        decided(&los_angeles(), "America/Chicago"),
        Some(Decision {
            timezone: zone("America/Los_Angeles"),
            locale: Some(Locale::parse("en_US.UTF-8").unwrap()),
            instead: Some(zone("America/New_York")),
            is_guess: false,
        })
    );
    // A country with one time zone has no other to try, and one without a language of its own
    // here leaves the account's.
    assert_eq!(
        decided(&exit(Some("IT"), Some("Europe/Rome")), "Asia/Tokyo"),
        Some(Decision {
            timezone: zone("Europe/Rome"),
            locale: None,
            instead: None,
            is_guess: false,
        })
    );
    // The time zone alone is enough.
    assert_eq!(
        decided(&exit(None, Some("Asia/Tokyo")), "UTC"),
        Some(Decision {
            timezone: zone("Asia/Tokyo"),
            locale: None,
            instead: None,
            is_guess: false,
        })
    );
}

#[test]
fn a_country_alone_keeps_a_time_zone_that_is_one_of_its_own() {
    for (country, current) in [
        ("US", "America/Chicago"),
        ("us", "America/Chicago"),
        ("US", "America/Indiana/Indianapolis"),
        ("CA", "America/Vancouver"),
        // Names Linux still has, though they are no longer listed.
        ("CA", "America/Yellowknife"),
        ("ES", "Atlantic/Canary"),
    ] {
        assert_eq!(timezone_for(country, current), current, "{country}");
    }
    // Known by an old name, which Linux does not have: no account has it on such a computer.
    for (country, old, today) in [
        ("US", "America/Indianapolis", "America/Indiana/Indianapolis"),
        ("AR", "America/Mendoza", "America/Argentina/Mendoza"),
    ] {
        if Timezone::parse(old).is_ok() {
            assert_eq!(timezone_for(country, old), today);
        }
    }
}

#[test]
fn a_country_alone_replaces_a_time_zone_from_elsewhere() {
    // An account that started on UTC, or on this computer's own zone in an older version.
    for (country, current, usual) in [
        ("US", "UTC", "America/New_York"),
        ("US", "Asia/Taipei", "America/New_York"),
        ("JP", "Asia/Taipei", "Asia/Tokyo"),
        ("it", "UTC", "Europe/Rome"),
        ("XK", "UTC", "Europe/Belgrade"),
    ] {
        assert_eq!(timezone_for(country, current), usual);
    }
}

#[test]
fn a_country_whose_people_have_several_time_zones_is_a_guess() {
    let is_guess = |country, current| {
        let decision = decided(&exit(Some(country), None), current).unwrap();
        decision.is_guess
    };
    for current in ["UTC", "America/Los_Angeles"] {
        assert!(is_guess("US", current), "{current}");
    }
    for (country, current) in [("JP", "UTC"), ("ES", "UTC"), ("ES", "Atlantic/Canary")] {
        assert!(!is_guess(country, current), "{country} {current}");
    }
}

#[test]
fn nothing_is_decided_when_nothing_says_where_the_proxy_exits() {
    // Never the time zone the account has, and never UTC. `BV` is a country without people.
    let nowhere = ["XX", "T1", "A1", "EU", "", "BV"].map(Some);
    for country in nowhere.into_iter().chain([None]) {
        for timezone in [None, Some("UTC"), Some("Etc/GMT-9"), Some("Mars/Olympus")] {
            for current in ["Asia/Taipei", "UTC"] {
                let found = decided(&exit(country, timezone), current);
                assert_eq!(found, None, "{country:?} {timezone:?} {current}");
            }
        }
    }
}

#[test]
fn a_time_zone_that_names_no_place_leaves_the_country() {
    for timezone in [
        "",
        " ",
        "UTC",
        "Etc/UTC",
        "Etc/GMT-9",
        "GMT",
        "CET",
        "EST5EDT",
        "Mars/Olympus",
        "../../etc/passwd",
    ] {
        let decision = decided(&exit(Some("JP"), Some(timezone)), "UTC").unwrap();
        assert_eq!(decision.timezone.as_str(), "Asia/Tokyo", "{timezone:?}");
    }
}

#[test]
fn a_correction_counts_for_the_very_address_it_names() {
    let chicago = correction(Some("US"), Some("America/Chicago"));
    let with = |exit: &Exit, correction: &ProxyLocationOverride| {
        let decision = decide(exit, Some(correction), &zone("UTC")).unwrap();
        (
            decision.timezone.to_string(),
            decision.locale.map(|locale| locale.to_string()),
            decision.is_guess,
        )
    };
    let us = || Some("en_US.UTF-8".to_owned());
    assert_eq!(
        with(&los_angeles(), &chicago),
        ("America/Chicago".to_owned(), us(), false)
    );
    let elsewhere = Exit {
        ip: "203.0.113.1".to_owned(),
        ..los_angeles()
    };
    assert_eq!(
        with(&elsewhere, &chicago),
        ("America/Los_Angeles".to_owned(), us(), false)
    );
    // Claude sees another address of the same way out than the one that was corrected.
    let beside = Exit {
        others_ip: Some(EXIT_IP.to_owned()),
        ..elsewhere
    };
    assert_eq!(
        with(&beside, &chicago),
        ("America/Chicago".to_owned(), us(), false)
    );
    // It is enough by itself, and what it leaves out comes from the exit.
    assert_eq!(
        with(&exit(None, None), &chicago),
        ("America/Chicago".to_owned(), us(), false)
    );
    assert_eq!(
        with(&los_angeles(), &correction(None, None)),
        ("America/Los_Angeles".to_owned(), us(), false)
    );
    assert_eq!(
        with(&los_angeles(), &correction(Some("JP"), None)),
        (
            "America/Los_Angeles".to_owned(),
            Some("ja_JP.UTF-8".to_owned()),
            false
        )
    );
}

#[test]
fn old_names_of_places_become_the_ones_linux_has() {
    let named = |name: &str| {
        let decision = decided(&exit(None, Some(name)), "UTC");
        decision.map(|decision| decision.timezone.to_string())
    };
    for (old, today) in RENAMED {
        assert!(!Country::all().any(|country| country.has(old)), "{old}");
        if is_place(old) {
            assert_eq!(named(old).as_deref(), Some(*today), "{old}");
            assert!(Country::all().any(|country| country.has(today)), "{today}");
        } else {
            assert_eq!(named(old), None, "{old}");
        }
    }
    for (old, today) in LISTED_BY_OLD_NAMES {
        assert_eq!(named(old).as_deref(), Some(today), "{old}");
    }
    assert_eq!(named("asia/calcutta").as_deref(), Some("Asia/Kolkata"));
    // Named after no place, whatever they are called today.
    for name in ["CET", "EST5EDT", "Japan", "US/Pacific"] {
        assert_eq!(named(name), None, "{name}");
    }
}

#[test]
fn every_country_has_time_zones_that_exist() {
    let mut codes = BTreeSet::new();
    for country in Country::all() {
        let code = country.code;
        assert!(codes.insert(code), "{code} is there twice");
        assert!(code.len() == 2 && code.bytes().all(|byte| byte.is_ascii_uppercase()));
        assert!(country.usual_zone().is_some(), "{code}");
        assert!(
            !country.is_spread() || country.zones().count() > 1,
            "{code}"
        );
        for name in country.zones() {
            let parsed = Timezone::parse(name).map(|zone| zone.to_string());
            assert_eq!(parsed.ok().as_deref(), Some(name), "{code}");
        }
        assert_eq!(timezone_for(code, "UTC"), country.usual_zone().unwrap());
    }
    assert_eq!(codes.len(), 248);
    // This computer's own list, where it has one, may be newer.
    let Ok(listed) = std::fs::read_to_string("/usr/share/zoneinfo/zone.tab") else {
        return;
    };
    let listed: BTreeSet<_> = listed
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| Some(line.split_once('\t')?.0))
        .collect();
    assert!(!listed.is_empty());
    let missing: Vec<_> = listed.difference(&codes).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

/// `const NAME: Record<string, string> = { … };` of the app's file.
fn app_table(name: &str) -> BTreeMap<String, String> {
    let start = format!("const {name}: Record<string, string> = {{");
    let (_, rest) = APP_TABLES
        .split_once(&start)
        .unwrap_or_else(|| panic!("the app has no {name}"));
    let (body, _) = rest.split_once('}').expect("the table ends");
    let table: BTreeMap<_, _> = body
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let (code, value) = entry.split_once(':').expect("a country and its value");
            let value = value.trim().trim_matches('\'');
            (code.trim().to_owned(), value.to_owned())
        })
        .collect();
    assert!(!table.is_empty(), "{name} is empty");
    table
}

#[test]
fn the_app_has_the_same_time_zones_and_languages() {
    for (table, is_spread) in [
        ("TIMEZONE_BY_REGION", false),
        ("MAIN_TIMEZONE_BY_REGION", true),
    ] {
        for (code, timezone) in app_table(table) {
            let ours = Country::find(&code)
                .map(|country| (country.usual_zone().unwrap(), country.is_spread()));
            assert_eq!(ours, Some((timezone.as_str(), is_spread)), "{code}");
        }
    }
    let ours: BTreeMap<_, _> = LOCALES
        .iter()
        .map(|(code, locale)| ((*code).to_owned(), (*locale).to_owned()))
        .collect();
    assert_eq!(ours, app_table("LOCALE_BY_REGION"));
    for (code, locale) in &ours {
        let decision = decided(&exit(Some(code), None), "UTC").unwrap();
        assert_eq!(decision.locale, Some(Locale::parse(locale).unwrap()));
    }
}

fn check(country: Option<&str>, location: Option<ProxyLocation>) -> Checked {
    Checked {
        check: ProxyCheck {
            exit_ip: EXIT_IP.to_owned(),
            country: country.map(str::to_owned),
            latency_ms: 1,
            location,
            is_split: false,
            others_ip: None,
        },
        is_for_claude: true,
        awaits_claude: false,
    }
}

fn location(country_code: Option<&str>) -> ProxyLocation {
    ProxyLocation {
        country: "United States".to_owned(),
        country_code: country_code.map(str::to_owned),
        region: Some("California".to_owned()),
        city: Some("Los Angeles".to_owned()),
        timezone: Some("America/Los_Angeles".to_owned()),
        source: "location.example.com".to_owned(),
    }
}

#[test]
fn a_check_says_where_the_proxy_exits() {
    assert_eq!(
        Exit::of(&check(Some("CA"), Some(location(Some("US"))))),
        los_angeles(),
        "the location service knows more than the address service"
    );
    for code in [None, Some("EU")] {
        let found = Exit::of(&check(Some("US"), Some(location(code))));
        assert_eq!(found, los_angeles(), "{code:?}");
    }
    assert_eq!(Exit::of(&check(Some("US"), None)), exit(Some("US"), None));
    assert_eq!(Exit::of(&check(Some("XX"), None)), exit(None, None));
}

#[test]
fn an_exit_keeps_what_is_not_known_of_claude_yet() {
    let others_ip = || Some("203.0.113.1".to_owned());
    let mut found = check(Some("US"), None);
    found.check.others_ip = others_ip();
    found.awaits_claude = true;
    let expected = Exit {
        others_ip: others_ip(),
        awaits_claude: true,
        ..exit(Some("US"), None)
    };
    assert_eq!(Exit::of(&found), expected);
}

#[test]
fn an_exit_is_never_written_out() {
    assert_eq!(format!("{:?}", los_angeles()), "Exit { .. }");
}
