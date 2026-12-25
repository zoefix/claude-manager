//! What sharing changes, by who asks: the person as before, a plugin only within its rules.

use std::collections::BTreeMap;

use cm_model::{
    Environment, FolderId, FolderIdentity, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_platform::FolderInfo;
use cm_proto::{ApiError, ErrorCode};
use cm_store::{FolderRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::read_only::assign;
use super::{Sharer, reassign, share};

/// `path` as this computer spells it.
fn native(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{}", path.replace('/', "\\"))
    } else {
        path.to_owned()
    }
}

fn home() -> String {
    native("/Users/me")
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn info(path: &str, file_id: u64) -> FolderInfo {
    FolderInfo {
        path: native(path),
        identity: FolderIdentity {
            file_id,
            birth_ns: 1,
        },
    }
}

fn commands(ids: &[InstanceId]) -> BTreeMap<InstanceId, String> {
    ids.iter().map(|id| (*id, format!("claude-{id}"))).collect()
}

fn shared(
    store: &mut Store,
    path: &str,
    file_id: u64,
    ids: &[InstanceId],
    replace: bool,
    sharer: Sharer,
) -> Result<FolderRecord, ApiError> {
    let shared = share(store, info(path, file_id), &commands(ids), replace, sharer).unwrap()?;
    Ok(store.folder(shared.id).unwrap().unwrap())
}

fn reason(error: &ApiError) -> Option<&str> {
    error.param("reason")
}

#[test]
fn accounts_the_person_adds_may_change_the_folder() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, two) = (account(&mut store, "One"), account(&mut store, "Two"));
    let record = shared(
        &mut store,
        "/Users/me/code",
        1,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    assert!(record.can_write(one));

    let again = shared(
        &mut store,
        "/Users/me/code",
        1,
        &[two],
        false,
        Sharer::Person,
    )
    .unwrap();
    assert!(again.can_write(two));
    let id = again.folder.id;
    let three = account(&mut store, "Three");
    let changed = reassign(&mut store, id, &[one, two, three], None)
        .unwrap()
        .unwrap();
    assert!(changed.can_write(three));
    let read = assign(&mut store, id, three, true, None).unwrap().unwrap();
    assert!(!read.can_write(three));
    let written = assign(&mut store, id, three, false, None).unwrap().unwrap();
    assert!(
        written.can_write(three),
        "the person lets it change it again"
    );
}

#[test]
fn accounts_a_plugin_adds_only_read_the_folder() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, two) = (account(&mut store, "One"), account(&mut store, "Two"));
    let new = shared(
        &mut store,
        "/Users/me/new",
        1,
        &[one],
        false,
        Sharer::Plugin,
    )
    .unwrap();
    assert_eq!(new.read_only, vec![one]);

    shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    let existing = shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one, two],
        false,
        Sharer::Plugin,
    )
    .unwrap();
    assert!(existing.can_write(one), "what the person gave stays");
    assert!(!existing.can_write(two));

    let three = account(&mut store, "Three");
    let id = existing.folder.id;
    let changed = reassign(&mut store, id, &[one, two, three], Some(&home()))
        .unwrap()
        .unwrap();
    assert!(changed.can_write(one));
    assert!(
        !changed.can_write(three),
        "a plugin's new account only reads"
    );
    let fewer = reassign(&mut store, id, &[one], Some(&home()))
        .unwrap()
        .unwrap();
    assert_eq!(fewer.instances, vec![one], "a plugin may take access away");
}

#[test]
fn a_plugin_makes_folders_read_only_but_never_writable() {
    let mut store = Store::open_in_memory().unwrap();
    let one = account(&mut store, "One");
    let record = shared(
        &mut store,
        "/Users/me/code",
        1,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    let id = record.folder.id;
    let read = assign(&mut store, id, one, true, Some(&home()))
        .unwrap()
        .unwrap();
    assert!(!read.can_write(one));
    let refused = assign(&mut store, id, one, false, Some(&home()))
        .unwrap()
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::FolderForbidden);
    assert_eq!(reason(&refused), Some("reads_only"));
    assert!(!store.folder(id).unwrap().unwrap().can_write(one));
    let missing = assign(&mut store, FolderId::generate(), one, true, Some(&home()))
        .unwrap()
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[test]
fn a_plugin_changes_nothing_of_folders_it_may_not_share() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, two) = (account(&mut store, "One"), account(&mut store, "Two"));
    for path in [
        "/Users/me",
        "/Users/me/.ssh",
        "/Users/me/Library/Keychains",
        "/etc",
    ] {
        let record = shared(&mut store, path, 9, &[one], false, Sharer::Person).unwrap();
        let id = record.folder.id;
        let access = reassign(&mut store, id, &[one, two], Some(&home()))
            .unwrap()
            .unwrap_err();
        assert_eq!(access.code, ErrorCode::FolderForbidden, "{path}");
        let read_only = assign(&mut store, id, one, true, Some(&home()))
            .unwrap()
            .unwrap_err();
        assert_eq!(read_only.code, ErrorCode::FolderForbidden, "{path}");
        let after = store.folder(id).unwrap().unwrap();
        assert_eq!(after.instances, vec![one], "{path}");
        assert!(after.can_write(one), "{path}");
        store.delete_folder(id).unwrap();
    }
}

#[test]
fn a_plugin_never_accepts_what_is_now_at_a_shared_path() {
    let mut store = Store::open_in_memory().unwrap();
    let one = account(&mut store, "One");
    let first = shared(
        &mut store,
        "/Users/me/code",
        1,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    let by_plugin = shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one],
        false,
        Sharer::Plugin,
    )
    .unwrap();
    assert_eq!(by_plugin.folder.identity, first.folder.identity);
    let by_person = shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    assert_eq!(
        by_person.folder.identity.file_id, 2,
        "the person accepts it"
    );
}

#[test]
fn a_plugin_never_replaces_shared_folders() {
    let mut store = Store::open_in_memory().unwrap();
    let one = account(&mut store, "One");
    let inner = shared(
        &mut store,
        "/Users/me/code/app",
        1,
        &[one],
        false,
        Sharer::Person,
    )
    .unwrap();
    let refused = shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one],
        true,
        Sharer::Plugin,
    )
    .unwrap_err();
    assert_eq!(refused.code, ErrorCode::FolderContainsShared);
    assert!(store.folder(inner.folder.id).unwrap().is_some());
    let replaced = shared(
        &mut store,
        "/Users/me/code",
        2,
        &[one],
        true,
        Sharer::Person,
    )
    .unwrap();
    assert!(store.folder(inner.folder.id).unwrap().is_none());
    assert!(replaced.can_write(one), "the person may replace them");
}
