use cm_model::{
    Color, Environment, HardwareProfile, InstanceId, InstanceName, Locale, ProxyId, Resources,
    Slot, Timezone,
};
use jiff::Timestamp;

use super::*;

fn account(timezone: &str) -> Instance {
    Instance {
        id: InstanceId::generate(),
        slot: Slot::new(1).unwrap(),
        name: InstanceName::parse("Work").unwrap(),
        color: Color::Blue,
        proxy_id: Some(ProxyId::generate()),
        environment: Environment {
            timezone: Timezone::parse(timezone).unwrap(),
            locale: Locale::parse("en_US.UTF-8").unwrap(),
        },
        resources: Resources::DEFAULT,
        proxy_location_override: None,
        follow_proxy_region: None,
        is_timezone_settled: false,
        hardware: HardwareProfile::default(),
        share_sessions: true,
        sync_host_sessions: false,
        lan_access: false,
        claude_options: Vec::new(),
        task_limit: None,
        build_place: Default::default(),
        engine: Default::default(),
        has_claude: true,
        has_codex: false,
        claude_version: None,
        disk_location: None,
        avatar: None,
        sort_order: 0,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn assumed(account: &Instance, before: &str) -> Region {
    Region {
        follow: RegionFollow::Timezone,
        confirmed_by: account.proxy_id,
        before: Some(Timezone::parse(before).unwrap()),
    }
}

fn own() -> Region {
    Region {
        follow: RegionFollow::Own,
        ..Region::default()
    }
}

#[test]
fn naming_a_time_zone_or_a_language_is_choosing() {
    let of = |timezone: Option<&str>, locale: Option<&str>, follows| {
        RegionChoice::of(&InstancePatch {
            timezone: timezone.map(str::to_owned),
            locale: locale.map(str::to_owned),
            follow_proxy_region: follows,
            ..InstancePatch::default()
        })
    };
    let (timezone, locale) = (Some("Asia/Tokyo"), Some("ja_JP.UTF-8"));
    let own = RegionChoice::Own;
    assert_eq!(of(None, None, None), RegionChoice::Nothing);
    assert_eq!(of(timezone, None, None), own(Named::Timezone));
    assert_eq!(of(timezone, locale, None), own(Named::Timezone));
    assert_eq!(of(None, locale, None), own(Named::Language));
    assert_eq!(of(timezone, None, Some(false)), own(Named::Timezone));
    assert_eq!(of(None, locale, Some(false)), own(Named::Language));
    assert_eq!(of(None, None, Some(false)), own(Named::Nothing));
    assert_eq!(of(timezone, None, Some(true)), RegionChoice::Follow);
}

#[test]
fn whoever_stops_following_names_a_time_zone_unless_the_account_has_one() {
    let is_refused = |follow, timezone: &str, is_settled, choice: RegionChoice| {
        let region = Region {
            follow,
            ..Region::default()
        };
        let current = Instance {
            is_timezone_settled: is_settled,
            ..account(timezone)
        };
        choice.check(&region, &current).is_err()
    };
    let (both, undecided) = (RegionFollow::Both, RegionFollow::Undecided);
    let own = RegionChoice::Own;
    // The proxy of a new account has not said where it exits yet.
    assert!(is_refused(both, "UTC", false, own(Named::Nothing)));
    assert!(is_refused(both, "UTC", false, own(Named::Language)));
    assert!(!is_refused(both, "UTC", false, own(Named::Timezone)));
    assert!(!is_refused(both, "UTC", false, RegionChoice::Follow));
    assert!(!is_refused(both, "UTC", false, RegionChoice::Nothing));
    // What an earlier proxy confirmed is not the time zone of the one it has now.
    assert!(is_refused(both, "Asia/Tokyo", false, own(Named::Nothing)));
    assert!(!is_refused(both, "Asia/Tokyo", true, own(Named::Nothing)));
    assert!(!is_refused(both, "Asia/Tokyo", true, own(Named::Language)));
    // From before the daemon kept it: the app says what it had recorded.
    assert!(!is_refused(undecided, "UTC", false, own(Named::Nothing)));
    assert!(!is_refused(
        undecided,
        "Asia/Tokyo",
        false,
        own(Named::Language)
    ));
    assert!(is_refused(undecided, "UTC", false, own(Named::Language)));
}

#[test]
fn a_change_of_something_else_leaves_the_region_alone() {
    let current = account("Asia/Tokyo");
    let mut updated = current.clone();
    let region = assumed(&current, "Europe/Paris");
    assert_eq!(
        RegionChoice::Nothing.applied(&region, &current, &mut updated),
        region
    );
    assert_eq!(updated, current);
}

#[test]
fn an_owner_who_chose_the_time_zone_gets_it_back() {
    let current = account("Asia/Tokyo");
    let region = assumed(&current, "Europe/Paris");
    let mut updated = current.clone();
    let choice = RegionChoice::Own(Named::Nothing);
    assert_eq!(choice.applied(&region, &current, &mut updated), own());
    assert_eq!(updated.environment.timezone.as_str(), "Europe/Paris");

    // One named with the choice wins over the earlier one.
    let mut updated = current.clone();
    updated.environment.timezone = Timezone::parse("Asia/Seoul").unwrap();
    let choice = RegionChoice::Own(Named::Timezone);
    assert_eq!(choice.applied(&region, &current, &mut updated), own());
    assert_eq!(updated.environment.timezone.as_str(), "Asia/Seoul");
}

#[test]
fn following_again_keeps_only_what_the_proxy_confirmed() {
    let current = account("Asia/Tokyo");
    let region = assumed(&current, "Europe/Paris");
    let mut same = current.clone();
    let follows = RegionChoice::Follow.applied(&region, &current, &mut same);
    assert_eq!(follows.follow, RegionFollow::Both);
    assert_eq!(follows.confirmed_by, current.proxy_id);
    assert_eq!(follows.before, None);

    let mut other = current.clone();
    other.environment.timezone = Timezone::parse("Asia/Seoul").unwrap();
    let follows = RegionChoice::Follow.applied(&region, &current, &mut other);
    assert_eq!(follows.confirmed_by, None, "nobody confirmed that one");

    let follows = RegionChoice::Follow.applied(&own(), &current, &mut current.clone());
    assert_eq!(follows.confirmed_by, None);
}
