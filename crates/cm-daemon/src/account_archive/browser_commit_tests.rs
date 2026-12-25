use std::fs;

use cm_platform::MemoryStore;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::browser_metadata::{
    ArchivedBrowser, CHROMIUM_MAJOR, ENCRYPTION_VERSION, FINGERPRINT_VERSION,
    PROFILE_FORMAT_VERSION,
};
use super::format::{Entry, Manifest};
use super::progress::Progress;
use super::{browser_import, codec, commit, configuration, files, tests};

#[path = "browser_commit_recovery_tests.rs"]
mod recovery;

fn fixture() -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([81; 32]),
        algorithm_version: FINGERPRINT_VERSION,
        encryption_version: ENCRYPTION_VERSION,
        key: Zeroizing::new([93; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    (source, manifest)
}

fn destination() -> (tempfile::TempDir, cm_store::Store, MemoryStore) {
    let data = tempfile::tempdir().unwrap();
    files::make_directory(&data.path().join("instances")).unwrap();
    let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    (data, store, MemoryStore::new())
}

#[tokio::test]
async fn an_older_copy_with_a_browser_profile_imports_under_a_new_id_without_the_profile() {
    let (source, mut manifest) = fixture();
    let profile = source.path().join("browser");
    files::make_directory(&profile).unwrap();
    files::make_directory(&profile.join("Default")).unwrap();
    fs::write(profile.join("Default/登入資料"), b"older browser profile").unwrap();
    for path in ["browser", "browser/Default"] {
        manifest.entries.push(Entry {
            path: path.into(),
            directory: true,
            executable: false,
            size: 0,
            content_hash: String::new(),
            extents: Vec::new(),
            source: None,
        });
    }
    let token = CancellationToken::new();
    let file = files::scan_open_file(
        files::open(&profile.join("Default/登入資料")).unwrap(),
        "browser/Default/登入資料".into(),
        &mut files::Budget::default(),
        &token,
        &Progress::silent(),
    )
    .unwrap();
    manifest.entries.push(file);
    manifest.browser.as_mut().unwrap().profile_present = true;
    let source_id = manifest.instance.id;
    let (data, mut store, secrets) = destination();
    let instances = data.path().join("instances");
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    assert!(stage.path().join("account/instance.json").is_file());
    assert!(!stage.path().join("account/browser").exists());
    browser_import::prepare(&mut manifest, stage.path(), &token)
        .await
        .unwrap();
    let id = manifest.instance.id;
    assert_ne!(id, source_id);
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    assert_eq!(applied.instance.id, id);
    assert!(store.instance(source_id).unwrap().is_none());
    let account = instances.join(id.to_string());
    assert!(account.join("instance.json").is_file());
    assert!(!account.join("browser").exists());
}

#[tokio::test]
async fn copies_import_beside_their_account_on_the_same_computer() {
    let (source, original) = fixture();
    let id = original.instance.id;
    let (data, mut store, secrets) = destination();
    let instances = data.path().join("instances");
    let stage = tests::extracted_stage(source.path(), &original, data.path());
    commit::apply(&mut store, &secrets, &instances, stage, original).unwrap();
    let mut ids = vec![id];
    for _ in 0..2 {
        let (source, mut manifest) = fixture();
        manifest.instance.id = id;
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        browser_import::prepare(&mut manifest, stage.path(), &CancellationToken::new())
            .await
            .unwrap();
        let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
        assert!(!ids.contains(&applied.instance.id));
        ids.push(applied.instance.id);
    }
    assert_eq!(store.list_instances().unwrap().len(), 3);
}

#[test]
fn an_export_carries_a_browser_shell_without_a_profile_and_with_a_fresh_key() {
    let (source, manifest) = fixture();
    let id = manifest.instance.id;
    let (data, mut store, secrets) = destination();
    let instances = data.path().join("instances");
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    let account = instances.join(id.to_string());
    let mut exported = configuration::collect(&store, &secrets, id).unwrap();
    exported.entries = files::scan(&account, &CancellationToken::new()).unwrap();
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("export.cmaccount");
    codec::write(
        &account,
        &path,
        &exported,
        &tests::password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let copy = codec::read(&path, &tests::password(), None, &CancellationToken::new()).unwrap();
    assert_eq!(copy.schema, 3);
    assert!(!copy.browser.as_ref().unwrap().profile_present);
    assert_eq!(
        serde_json::to_value(&copy).unwrap()["browser"]["profile_present"],
        false
    );
    assert!(!copy.summary().includes_browser);
    let again = configuration::collect(&store, &secrets, id).unwrap();
    assert_ne!(
        exported.browser.as_ref().unwrap().key.as_slice(),
        again.browser.as_ref().unwrap().key.as_slice()
    );
}
