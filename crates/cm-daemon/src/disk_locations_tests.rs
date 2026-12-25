#![allow(clippy::unwrap_used)]

use std::path::Path;

use cm_model::{
    Environment, HardwareProfile, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_proto::ErrorCode;
use cm_store::NewInstanceRecord;
use jiff::Timestamp;

use super::*;

const DATA: &str = "/data";

pub(super) fn empty() -> DiskLocations {
    let store = StoreHandle::new(Store::open_in_memory().unwrap());
    let paths = Paths::with_root(Profile::Dev, DATA.into());
    DiskLocations::new(&paths, store, Vec::new())
}

fn location(path: &str) -> DiskLocationRecord {
    DiskLocationRecord {
        id: DiskLocationId::generate(),
        path: path.into(),
        created_at: Timestamp::UNIX_EPOCH,
    }
}

pub(super) async fn account(locations: &DiskLocations, place: Option<DiskLocationId>) -> Instance {
    let record = NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("Work").unwrap(),
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse(Locale::DEFAULT).unwrap(),
        },
        resources: Resources::DEFAULT,
        hardware: HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        disk_location: place,
        has_claude: true,
        has_codex: false,
        created_at: Timestamp::UNIX_EPOCH,
    };
    locations
        .store
        .call(move |store| store.create_instance(record))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_account_without_a_folder_has_its_disk_in_the_data_folder() {
    let locations = empty();
    let work = account(&locations, None).await;
    assert_eq!(locations.of(&work), None);
    assert!(locations.roots().is_empty());
    let own = Path::new(DATA).join("instances").join(work.id.to_string());
    let dir = locations.dir(&work);
    assert_eq!(dir.root(), own);
    assert_eq!(dir.vm(), own.join("vm"));
}

#[tokio::test]
async fn only_the_disk_of_an_account_is_in_its_folder() {
    let locations = empty();
    let disk = location("/Volumes/Disk/Claude Manager Linux (dev)");
    locations.add(disk.clone()).await.unwrap();
    let work = account(&locations, Some(disk.id)).await;

    let found = locations.of(&work).unwrap();
    assert_eq!(found.id, disk.id.as_uuid());
    assert_eq!(found.root, Path::new(&disk.path));
    assert_eq!(found.profile, Profile::Dev, "never another profile's disks");
    let dir = locations.dir(&work);
    assert_eq!(
        dir.vm(),
        Path::new(&disk.path).join(work.id.to_string()),
        "one folder for each account"
    );
    assert_eq!(
        dir.root(),
        Path::new(DATA).join("instances").join(work.id.to_string())
    );
}

#[tokio::test]
async fn a_folder_that_is_not_known_is_never_taken_for_the_data_folder() {
    let locations = empty();
    let mut work = account(&locations, None).await;
    work.disk_location = Some(DiskLocationId::generate());

    let found = locations.of(&work).unwrap();
    assert!(!found.root.exists());
    assert!(found.check().is_err());
    let own = Path::new(DATA).join("instances").join(work.id.to_string());
    assert!(!locations.dir(&work).vm().starts_with(own));
}

#[tokio::test]
async fn follows_every_change_that_was_saved_and_no_other() {
    let locations = empty();
    let (first, second) = (
        location("/Volumes/One/Linux"),
        location("/Volumes/Two/Linux"),
    );
    locations.add(first.clone()).await.unwrap();
    locations.add(second.clone()).await.unwrap();
    assert_eq!(locations.all(), [first.clone(), second.clone()]);

    assert!(locations.add(location(&first.path)).await.is_err());
    assert!(
        locations
            .relocate(second.id, first.path.clone())
            .await
            .is_err()
    );
    assert_eq!(
        locations.roots(),
        [PathBuf::from(&first.path), PathBuf::from(&second.path)]
    );

    locations
        .relocate(second.id, "/Volumes/Two 1/Linux".into())
        .await
        .unwrap();
    assert_eq!(locations.roots()[1], Path::new("/Volumes/Two 1/Linux"));

    account(&locations, Some(first.id)).await;
    assert!(locations.remove(first.id).await.is_err(), "a disk is there");
    locations.remove(second.id).await.unwrap();
    assert_eq!(locations.all(), std::slice::from_ref(&first));
    let saved = locations.store.call(|store| store.disk_locations()).await;
    assert_eq!(saved.unwrap(), locations.all());

    let gone = locations.remove(second.id).await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn folders_whose_disks_traded_letters_trade_paths() {
    let locations = empty();
    let (first, second) = (location("/Volumes/D/Linux"), location("/Volumes/E/Linux"));
    locations.add(first.clone()).await.unwrap();
    locations.add(second.clone()).await.unwrap();

    locations.trade(first.id, second.id).await.unwrap();
    assert_eq!(
        locations.roots(),
        [PathBuf::from(&second.path), PathBuf::from(&first.path)]
    );
    let saved = locations.store.call(|store| store.disk_locations()).await;
    assert_eq!(saved.unwrap(), locations.all());

    let gone = DiskLocationId::generate();
    let refused = locations.trade(first.id, gone).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    assert_eq!(locations.roots()[0], Path::new(&second.path));
}

#[tokio::test]
async fn drops_what_removing_all_data_erased() {
    let locations = empty();
    let kept = location("/Volumes/One/Linux");
    let unused = location("/Volumes/Two/Linux");
    locations.add(kept.clone()).await.unwrap();
    locations.add(unused.clone()).await.unwrap();
    account(&locations, Some(kept.id)).await;

    let erased = locations
        .store
        .call(|store| store.erase(&[], &[]))
        .await
        .unwrap();
    assert_eq!(erased.disk_locations, [unused]);
    locations.forget(&erased.disk_locations);
    assert_eq!(locations.all(), [kept]);
}
