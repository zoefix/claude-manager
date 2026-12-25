use std::fs;
use std::io::Write;

use cm_model::{Folder, FolderId, FolderIdentity};
use cm_platform::MemoryStore;
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::format::{self, Manifest};
use super::tests::{extracted_stage, fixture, password};
use super::{codec, commit, configuration, files};

#[test]
fn new_export_omits_project_paths_and_leaves_source_shares_and_files_unchanged() {
    let (source, original) = fixture();
    let account = original.instance;
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_instance(NewInstanceRecord {
            id: account.id,
            name: account.name.clone(),
            color: Some(account.color),
            proxy_id: None,
            environment: account.environment,
            resources: account.resources,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: account.share_sessions,
            sync_host_sessions: account.sync_host_sessions,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: account.created_at,
        })
        .unwrap();
    let project = tempfile::tempdir().unwrap();
    let file = project.path().join("keep.txt");
    fs::write(&file, "source project data").unwrap();
    let folder = Folder {
        id: FolderId::generate(),
        path: project.path().to_str().unwrap().into(),
        identity: FolderIdentity {
            file_id: 1,
            birth_ns: 2,
        },
        created_at: Timestamp::now(),
    };
    store.create_folder(&folder, &[account.id], &[]).unwrap();
    let before = store.list_folders().unwrap();
    let collected = configuration::collect(&store, &MemoryStore::new(), account.id).unwrap();
    assert!(collected.external_folders.is_empty());
    assert!(collected.summary().external_folders.is_empty());
    let serialized = serde_json::to_value(&collected).unwrap();
    assert_eq!(serialized["external_folders"], json!([]));
    assert!(
        !serialized
            .to_string()
            .contains(project.path().to_str().unwrap())
    );
    assert_eq!(store.list_folders().unwrap(), before);
    assert_eq!(fs::read(file).unwrap(), b"source project data");
    assert!(source.path().join("vm/disk.img").is_file());
}

#[test]
fn encrypted_legacy_archives_accept_project_references_without_exposing_them() {
    let (_, original) = fixture();
    let mut schemas = vec![1, 2];
    if cfg!(any(
        target_os = "linux",
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )) {
        schemas.push(3);
    }
    for schema in schemas {
        let mut value = serde_json::to_value(&original).unwrap();
        value["schema"] = json!(schema);
        value["entries"] = json!([]);
        value["external_folders"] = json!(["/old/private/project", "D:\\OldProject"]);
        if schema == 3 {
            value["browser"] = json!({
                "seed": vec![17_u8; 32],
                "key": vec![19_u8; 32],
                "algorithm_version": super::browser_metadata::FINGERPRINT_VERSION,
                "encryption_version": super::browser_metadata::ENCRYPTION_VERSION,
                "profile_present": false,
                "profile_format_version": super::browser_metadata::PROFILE_FORMAT_VERSION,
                "chromium_major": super::browser_metadata::CHROMIUM_MAJOR,
            });
        }
        let directory = tempfile::tempdir().unwrap();
        let archive = directory.path().join("old.cmaccount");
        let mut file = fs::File::create(&archive).unwrap();
        let mut recipient = age::scrypt::Recipient::new(password().secret().clone());
        recipient.set_work_factor(4);
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .unwrap();
        let mut writer = encryptor.wrap_output(&mut file).unwrap();
        let data = serde_json::to_vec(&value).unwrap();
        writer.write_all(format::MAGIC).unwrap();
        writer
            .write_all(&(u32::try_from(data.len()).unwrap()).to_be_bytes())
            .unwrap();
        writer.write_all(&data).unwrap();
        writer.finish().unwrap();
        let decoded = codec::read(&archive, &password(), None, &CancellationToken::new()).unwrap();
        assert_eq!(decoded.external_folders.len(), 2);
        assert!(decoded.summary().external_folders.is_empty());
        if schema == 3 {
            assert_eq!(decoded.browser.unwrap().seed.as_slice(), &[17; 32]);
        }
    }
}

#[test]
fn legacy_references_do_not_become_imported_folders_or_remove_linux_data() {
    let (source, manifest) = fixture();
    assert!(!manifest.external_folders.is_empty());
    let disk_before = fs::read(source.path().join("vm/disk.img")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let instances = directory.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let stage = extracted_stage(source.path(), &manifest, directory.path());
    let result =
        commit::apply(&mut store, &MemoryStore::new(), &instances, stage, manifest).unwrap();
    assert!(result.external_folders.is_empty());
    assert!(store.list_folders().unwrap().is_empty());
    let exported = configuration::collect(&store, &MemoryStore::new(), result.instance.id).unwrap();
    assert_eq!(
        serde_json::to_value(&exported).unwrap()["external_folders"],
        json!([])
    );
    assert_eq!(
        fs::read(
            instances
                .join(result.instance.id.to_string())
                .join("vm/disk.img")
        )
        .unwrap(),
        disk_before,
    );
    assert_eq!(
        fs::read(source.path().join("vm/disk.img")).unwrap(),
        disk_before
    );
}

#[test]
fn project_workspace_files_are_not_added_to_the_account_archive() {
    let (source, _) = fixture();
    for name in ["workspace.json", "tabs.json", "sessions.json"] {
        fs::write(source.path().join(name), b"old project tabs").unwrap();
    }
    let scanned = files::scan(source.path(), &CancellationToken::new()).unwrap();
    for name in ["workspace.json", "tabs.json", "sessions.json"] {
        assert!(!format::persistent(name));
        assert!(!scanned.iter().any(|entry| entry.path == name));
        assert_eq!(
            fs::read(source.path().join(name)).unwrap(),
            b"old project tabs"
        );
    }
}

#[test]
fn omitted_legacy_project_field_remains_valid_but_invalid_references_still_fail_validation() {
    let (_, manifest) = fixture();
    let mut value = serde_json::to_value(&manifest).unwrap();
    value.as_object_mut().unwrap().remove("external_folders");
    let decoded: Manifest = serde_json::from_value(value.clone()).unwrap();
    assert!(decoded.external_folders.is_empty());
    assert!(decoded.validate().is_ok());
    let mut invalid = value;
    invalid["external_folders"] = json!(["/old/project\nprivate"]);
    let decoded: Manifest = serde_json::from_value(invalid).unwrap();
    assert!(decoded.validate().is_err());
}
