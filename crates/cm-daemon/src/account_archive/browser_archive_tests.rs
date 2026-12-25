use std::fs;

use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::browser_metadata::{
    ArchivedBrowser, CHROMIUM_MAJOR, ENCRYPTION_VERSION, FINGERPRINT_VERSION,
    PROFILE_FORMAT_VERSION,
};
use super::super::{codec, tests};

fn manifest(profile_present: bool) -> (tempfile::TempDir, super::Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([59; 32]),
        algorithm_version: FINGERPRINT_VERSION,
        encryption_version: ENCRYPTION_VERSION,
        key: Zeroizing::new([173; 32]),
        profile_present,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    (source, manifest)
}

#[test]
fn unlaunched_browser_keeps_original_identity_and_key_inside_encrypted_manifest() {
    let (source, manifest) = manifest(false);
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("copy.cmaccount");
    codec::write(
        source.path(),
        &archive,
        &manifest,
        &tests::password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let imported = codec::read(
        &archive,
        &tests::password(),
        None,
        &CancellationToken::new(),
    )
    .unwrap();
    let browser = imported.browser.as_ref().unwrap();
    assert_eq!(imported.instance.id, manifest.instance.id);
    assert_eq!(browser.seed.as_slice(), &[59; 32]);
    assert_eq!(browser.key.as_slice(), &[173; 32]);
    assert!(!browser.profile_present);
    assert_eq!(imported.summary().conversation_scope, "excluded");
    let public = serde_json::to_string(&imported.summary()).unwrap();
    assert!(!public.contains("seed"));
    assert!(!public.contains("key"));
    let plaintext_key = serde_json::to_vec(browser.key.as_slice()).unwrap();
    assert!(
        !fs::read(archive)
            .unwrap()
            .windows(plaintext_key.len())
            .any(|part| part == plaintext_key)
    );
}

#[test]
fn mismatched_profile_flags_legacy_browser_metadata_and_unicode_outside_browser_are_rejected() {
    let (_, mut manifest) = manifest(false);
    manifest.validate().unwrap();
    for schema in [1, 2] {
        manifest.schema = schema;
        assert!(manifest.validate().is_err());
    }
    manifest.schema = 3;
    manifest.browser.as_mut().unwrap().profile_present = true;
    assert!(manifest.validate().is_err());
    manifest.browser.as_mut().unwrap().profile_present = false;
    let mut entry = manifest.entries[0].clone();
    entry.path = "keys/私有".into();
    manifest.entries.push(entry);
    assert!(manifest.validate().is_err());
}
