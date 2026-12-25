//! Account copies and Codex: that of an account with Codex alone has a schema which older Apps
//! refuse, what is kept here of conversations is in none, and with every import it is written down
//! that somebody has to sign in to Codex once more.

use std::fs;

use cm_platform::MemoryStore;
use cm_store::{CodexAccountRecord, Store};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::browser_metadata::{
    ArchivedBrowser, CHROMIUM_MAJOR, ENCRYPTION_VERSION, FINGERPRINT_VERSION,
    PROFILE_FORMAT_VERSION,
};
use super::error::ArchiveError;
use super::format::Manifest;
use super::{commit, files, tests};

/// A copy, without Linux, of an account that has these.
fn copy(has_claude: bool, has_codex: bool) -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = if has_claude { 3 } else { 6 };
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([71; 32]),
        algorithm_version: FINGERPRINT_VERSION,
        encryption_version: ENCRYPTION_VERSION,
        key: Zeroizing::new([19; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    manifest.instance.has_claude = has_claude;
    manifest.instance.has_codex = has_codex;
    (source, manifest)
}

/// How Apps before schema 6 read the account of a copy.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OlderAccount {
    name: String,
    #[serde(default)]
    has_codex: bool,
}

#[test]
fn older_apps_refuse_a_copy_with_codex_alone_by_its_schema() {
    let (_source, copy) = copy(false, true);
    copy.validate().unwrap();
    let json = serde_json::to_value(&copy).unwrap();
    // It reads the record without a word about Claude, and would make an account with Claude of
    // it. Its check of the schema comes first, and names an App that is too old.
    let older: OlderAccount = serde_json::from_value(json["instance"].clone()).unwrap();
    assert_eq!((older.name.as_str(), older.has_codex), ("Portable", true));
    assert_eq!(json["schema"], 6);
    let is_known_to_older = |schema: u64| (1..=5).contains(&schema);
    assert!(!json["schema"].as_u64().is_some_and(is_known_to_older));

    let read: Manifest = serde_json::from_value(json).unwrap();
    read.validate().unwrap();
    let summary = read.summary();
    assert!(!summary.has_claude && summary.has_codex);
}

#[test]
fn the_schema_and_what_the_account_has_agree() {
    let refused = |has_claude, has_codex, schema| {
        let (_source, mut copy) = copy(has_claude, has_codex);
        copy.schema = schema;
        copy.validate().err()
    };
    for (has_claude, has_codex, schema) in [(false, true, 6), (true, true, 3), (true, false, 3)] {
        assert!(refused(has_claude, has_codex, schema).is_none());
    }
    // An account with Claude stays as it was, for older Apps too.
    for has_codex in [true, false] {
        let newer = refused(true, has_codex, 6);
        assert!(matches!(newer, Some(ArchiveError::Platform)), "{newer:?}");
    }
    for schema in [3, 4, 5] {
        let odd = refused(false, true, schema);
        assert!(matches!(odd, Some(ArchiveError::Invalid(_))), "{odd:?}");
    }
    let nothing = refused(false, false, 6);
    assert!(
        matches!(nothing, Some(ArchiveError::Invalid(_))),
        "{nothing:?}"
    );
    let newer = refused(false, true, 7);
    assert!(matches!(newer, Some(ArchiveError::Platform)), "{newer:?}");
}

#[test]
fn a_copy_from_before_there_was_a_choice_has_claude_alone() {
    let (_source, copy) = copy(true, false);
    let mut json = serde_json::to_value(&copy).unwrap();
    let account = json["instance"].as_object_mut().unwrap();
    account.remove("hasClaude");
    account.remove("hasCodex");
    let older: Manifest = serde_json::from_value(json).unwrap();
    older.validate().unwrap();
    let summary = older.summary();
    assert!(summary.has_claude && !summary.has_codex);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn an_account_with_codex_alone_goes_with_any_proxy_and_with_none() {
    use super::configuration;
    use super::front_node_tests::{archived_fronted, archived_plain, import};
    use super::proxy_archive_tests::archived_node;

    let proxies = [archived_plain(), archived_node(), archived_fronted()];
    for proxy in proxies.map(Some).into_iter().chain([None]) {
        let (source, mut copy) = copy(false, true);
        copy.instance.proxy_id = proxy.as_ref().map(|proxy| proxy.proxy.id);
        copy.proxy = proxy;
        copy.validate().unwrap();
        let there = import(&source, copy);
        let account = there.applied.instance.id;
        let again = configuration::collect(&there.store, &there.secrets, account).unwrap();
        assert_eq!(again.schema, 6);
        assert!(!again.instance.has_claude && again.instance.has_codex);
        again.validate().unwrap();
    }
}

#[test]
fn whoever_imports_one_is_to_sign_in_to_codex_again() {
    for (has_claude, has_codex) in [(true, true), (false, true), (true, false)] {
        let (source, manifest) = copy(has_claude, has_codex);
        let data = tempfile::tempdir().unwrap();
        let instances = data.path().join("instances");
        cm_platform::create_private_dir(&instances).unwrap();
        let mut store = Store::open(&data.path().join("state.db")).unwrap();
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        let secrets = MemoryStore::new();
        let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
        let account = store.instance(applied.instance.id).unwrap().unwrap();
        assert_eq!(
            (account.has_claude, account.has_codex),
            (has_claude, has_codex)
        );
        let left_behind = CodexAccountRecord {
            instance: account.id,
            version: None,
            sign_in: Some(r#"{"kind":"leftBehind"}"#.into()),
            models: None,
            quota: None,
        };
        let seen = store.codex_accounts().unwrap();
        assert_eq!(seen, Vec::from_iter(has_codex.then_some(left_behind)));
        assert_eq!(store.codex_threads(account.id).unwrap(), []);
    }
}

#[test]
fn what_is_kept_here_of_conversations_is_in_no_copy() {
    let (source, _) = tests::fixture();
    let kept = source.path().join("codex-conversations");
    cm_platform::create_private_dir(&kept).unwrap();
    let conversation = kept.join("01a2a27a-e147-7863-b5d1-9c1962e8cee8.jsonl");
    fs::write(conversation, b"what was said").unwrap();
    let entries = files::scan(source.path(), &CancellationToken::new()).unwrap();
    let paths: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths, ["instance.json", "vm", "vm/disk.img"]);
}
