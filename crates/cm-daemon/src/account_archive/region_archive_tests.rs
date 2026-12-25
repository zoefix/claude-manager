//! Whether an account's time zone and language follow its proxy, in account copies: what the
//! person said travels, and what the proxy confirmed where the copy was made does not.

use cm_store::{Region, RegionFollow};

use super::configuration;
use super::format::Manifest;
use super::front_node_tests::import;
use super::proxy_archive_tests::{archived_node, manifest};

#[test]
fn the_persons_choice_arrives_without_the_confirmation() {
    for told in [Some(true), Some(false), None] {
        let (source, mut copy) = manifest(archived_node());
        copy.instance.follow_proxy_region = told;
        copy.instance.is_timezone_settled = true;
        let read: Manifest = serde_json::from_value(serde_json::to_value(&copy).unwrap()).unwrap();
        assert_eq!(read.instance, copy.instance);

        let mut there = import(&source, copy);
        let imported = there.applied.instance.clone();
        assert_eq!(imported.follow_proxy_region, told);
        assert_eq!(imported.is_timezone_settled, told == Some(false));
        let (stored, region) = there.store.region(imported.id).unwrap().unwrap();
        assert_eq!(stored.follow_proxy_region, told);
        assert_eq!(stored.is_timezone_settled, told == Some(false));
        let said = Region {
            follow: RegionFollow::said(told),
            ..Region::default()
        };
        assert_eq!(region, said);

        let confirmed = Region {
            confirmed_by: imported.proxy_id,
            ..said
        };
        there.store.update_with_region(&stored, &confirmed).unwrap();
        let again = configuration::collect(&there.store, &there.secrets, imported.id).unwrap();
        assert_eq!(again.instance.follow_proxy_region, told);
    }
}

#[test]
fn copies_from_before_say_nothing_of_it() {
    let (_source, copy) = manifest(archived_node());
    let mut json = serde_json::to_value(&copy).unwrap();
    let account = json["instance"].as_object_mut().unwrap();
    assert!(account.remove("followProxyRegion").is_some());
    assert!(account.remove("isTimezoneSettled").is_some());
    let older: Manifest = serde_json::from_value(json).unwrap();
    older.validate().unwrap();
    assert_eq!(older.instance.follow_proxy_region, None);
    assert!(!older.instance.is_timezone_settled);
}
