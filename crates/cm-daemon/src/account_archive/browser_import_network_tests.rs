#![cfg(any(
    target_os = "linux",
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]

use std::fs;

use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::browser_metadata::{
    ArchivedBrowser, CHROMIUM_MAJOR, ENCRYPTION_VERSION, FINGERPRINT_VERSION,
    PROFILE_FORMAT_VERSION,
};
use super::{browser_import, files, tests};

#[tokio::test]
async fn independent_account_copies_keep_the_original_linux_network_identity() {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([37; 32]),
        algorithm_version: FINGERPRINT_VERSION,
        encryption_version: ENCRYPTION_VERSION,
        key: Zeroizing::new([83; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    let record = br#"{"format":1,"base_image":"fixture","guest_user":{"name":"copy","uid":501,"gid":20,"home":"/home/copy"},"first_boot_done":true}"#;
    fs::write(source.path().join("instance.json"), record).unwrap();
    fs::write(source.path().join("vm/disk.img"), b"owned Linux fixture").unwrap();
    manifest.entries = files::scan(source.path(), &CancellationToken::new()).unwrap();
    let original_id = manifest.instance.id;
    let mut previous_id = original_id;
    let mut copied_record = record.to_vec();
    for _ in 0..2 {
        let stage = tempfile::tempdir().unwrap();
        let account = stage.path().join("account");
        files::make_directory(&account).unwrap();
        files::make_directory(&account.join("vm")).unwrap();
        fs::write(account.join("instance.json"), &copied_record).unwrap();
        fs::write(account.join("vm/disk.img"), b"owned Linux fixture").unwrap();
        browser_import::prepare(&mut manifest, stage.path(), &CancellationToken::new())
            .await
            .unwrap();
        assert_ne!(manifest.instance.id, original_id);
        assert_ne!(manifest.instance.id, previous_id);
        copied_record = fs::read(account.join("instance.json")).unwrap();
        let changed: serde_json::Value = serde_json::from_slice(&copied_record).unwrap();
        assert_eq!(changed["network_identity"], original_id.to_string());
        assert_eq!(changed["guest_user"]["home"], "/home/copy");
        assert_eq!(changed["first_boot_done"], true);
        assert_eq!(
            fs::read(account.join("vm/disk.img")).unwrap(),
            b"owned Linux fixture"
        );
        previous_id = manifest.instance.id;
    }
    assert_eq!(
        fs::read(source.path().join("instance.json")).unwrap(),
        record
    );
}
