use std::fs;
use std::io::{Seek, SeekFrom, Write};

use cm_model::{
    BackupPassword, Color, Environment, Instance, InstanceId, InstanceName, Resources, Slot,
};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::error::ArchiveError;
use super::format::{self, Manifest};
use super::{codec, files};

fn instance() -> Instance {
    Instance {
        id: InstanceId::generate(),
        slot: Slot::FIRST,
        name: InstanceName::parse("Portable").unwrap(),
        color: Color::Blue,
        proxy_id: None,
        environment: Environment {
            timezone: cm_model::Timezone::utc(),
            locale: cm_model::Locale::parse(cm_model::Locale::DEFAULT).unwrap(),
        },
        resources: Resources::DEFAULT,
        proxy_location_override: None,
        follow_proxy_region: Some(false),
        is_timezone_settled: true,
        hardware: cm_model::HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        lan_access: false,
        claude_options: Vec::new(),
        task_limit: None,
        build_place: Default::default(),
        engine: Default::default(),
        has_claude: true,
        has_codex: false,
        claude_version: None,
        avatar: None,
        disk_location: None,
        sort_order: 0,
        created_at: Timestamp::now(),
        updated_at: Timestamp::now(),
    }
}
pub(super) fn fixture() -> (tempfile::TempDir, Manifest) {
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("instance.json"), b"{\"format\":1}").unwrap();
    cm_platform::create_private_dir(&source.path().join("vm")).unwrap();
    let mut disk = fs::File::create(source.path().join("vm/disk.img")).unwrap();
    disk.set_len(12 * 1024 * 1024 + 7).unwrap();
    disk.seek(SeekFrom::Start(3 * 1024 * 1024 + 91)).unwrap();
    disk.write_all(b"persisted app state").unwrap();
    disk.seek(SeekFrom::End(-7)).unwrap();
    disk.write_all(b"lastbit").unwrap();
    let (platform, architecture) = format::platform().unwrap();
    let manifest = Manifest {
        schema: 1,
        platform: platform.into(),
        architecture: architecture.into(),
        created_at: Timestamp::now(),
        app_version: cm_proto::VERSION.into(),
        instance: instance(),
        avatar_image: None,
        claude_email: None,
        desktop_keyring: None,
        proxy: None,
        external_folders: vec!["/external/notes".into()],
        port_forwards: Vec::new(),
        browser: None,
        entries: files::scan(source.path(), &CancellationToken::new()).unwrap(),
        legacy_hardware_missing: false,
    };
    (source, manifest)
}
pub(super) fn password() -> BackupPassword {
    BackupPassword::from("a good archive password".to_owned())
}

#[test]
fn an_existing_archive_is_replaced_only_when_asked() {
    let (source, manifest) = fixture();
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("account.cmaccount");
    fs::write(&path, b"previous").unwrap();
    let write = |overwrite| {
        codec::write(
            source.path(),
            &path,
            &manifest,
            &password(),
            overwrite,
            4,
            &CancellationToken::new(),
        )
    };
    assert!(matches!(write(false), Err(ArchiveError::Exists)));
    assert_eq!(fs::read(&path).unwrap(), b"previous");
    write(true).unwrap();
    codec::read(&path, &password(), None, &CancellationToken::new()).unwrap();
}

#[test]
fn encrypted_sparse_roundtrip_authenticates_every_payload_and_preserves_bytes() {
    let (source, mut manifest) = fixture();
    // The account's settings travel with it, the Claude Code release it is held to among them.
    manifest.instance.claude_version = Some(cm_model::ClaudeVersion::MINIMUM);
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("account.cmaccount");
    codec::write(
        source.path(),
        &path,
        &manifest,
        &password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(fs::metadata(&path).unwrap().len() < 3 * 1024 * 1024);
    let target = tempfile::tempdir().unwrap();
    let imported = codec::read(
        &path,
        &password(),
        Some(target.path()),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(imported.instance, manifest.instance);
    assert_eq!(imported.summary().conversation_scope, "guest-disk-only");
    assert!(imported.summary().external_folders.is_empty());
    assert_eq!(
        fs::read(source.path().join("vm/disk.img")).unwrap(),
        fs::read(target.path().join("vm/disk.img")).unwrap()
    );
    assert!(
        codec::read(
            &path,
            &BackupPassword::from("incorrect archive password".to_owned()),
            None,
            &CancellationToken::new()
        )
        .is_err()
    );
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(codec::read(&path, &password(), None, &CancellationToken::new()).is_err());
}

#[test]
fn new_schema_allows_sharing_but_legacy_schema_keeps_its_original_restriction() {
    let (_, mut manifest) = fixture();
    manifest.instance.share_sessions = true;
    manifest.instance.sync_host_sessions = true;
    assert!(matches!(manifest.validate(), Err(ArchiveError::Platform)));
    manifest.schema = 2;
    assert!(manifest.validate().is_ok());
    assert_eq!(manifest.summary().conversation_scope, "excluded");
    manifest.schema = 3;
    assert!(manifest.validate().is_err());
}

#[test]
fn an_invalid_hardware_profile_is_refused_before_import() {
    let (_, mut manifest) = fixture();
    assert!(manifest.validate().is_ok());
    manifest.instance.hardware.version = 99;
    assert!(matches!(
        manifest.validate(),
        Err(ArchiveError::Invalid("invalid hardware profile"))
    ));
    manifest.instance.hardware = cm_model::HardwareProfile::default();
    manifest.instance.hardware.preset = "no-such-machine".into();
    assert!(manifest.validate().is_err());
    // A legacy archive has no profile yet; one is generated during import.
    manifest.legacy_hardware_missing = true;
    assert!(manifest.validate().is_ok());
}

fn disk_override(source: &std::path::Path, output: &std::path::Path) -> files::DiskOverride {
    let token = CancellationToken::new();
    let original = files::disk_source(source, &token).unwrap().unwrap();
    let mut cleaned = fs::File::create(output).unwrap();
    cleaned
        .set_len(fs::metadata(source.join("vm/disk.img")).unwrap().len())
        .unwrap();
    cleaned.write_all(b"cleaned environment fixture").unwrap();
    files::DiskOverride {
        path: output.to_owned(),
        original,
    }
}

#[test]
fn new_archives_encode_only_the_replacement_disk_and_keep_original_disk_unchanged() {
    let (source, mut manifest) = fixture();
    let output = tempfile::tempdir().unwrap();
    let original = fs::read(source.path().join("vm/disk.img")).unwrap();
    let disk = disk_override(source.path(), &output.path().join("cleaned.img"));
    manifest.schema = 2;
    manifest.instance.share_sessions = true;
    manifest.instance.sync_host_sessions = true;
    manifest.entries = files::scan_with_disk(
        &source.path().into(),
        Some(&disk),
        &CancellationToken::new(),
        &super::progress::Progress::silent(),
    )
    .unwrap();
    let json = serde_json::to_string(&manifest).unwrap();
    assert!(!json.contains("override_path"));
    assert!(!json.contains("original_disk"));
    assert!(!json.contains(output.path().to_str().unwrap()));
    let archive = output.path().join("new.cmaccount");
    codec::write(
        source.path(),
        &archive,
        &manifest,
        &password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let imported = tempfile::tempdir().unwrap();
    let restored = codec::read(
        &archive,
        &password(),
        Some(imported.path()),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(restored.summary().conversation_scope, "excluded");
    assert_eq!(
        fs::read(imported.path().join("vm/disk.img")).unwrap(),
        fs::read(&disk.path).unwrap()
    );
    assert_eq!(
        fs::read(source.path().join("vm/disk.img")).unwrap(),
        original
    );
    files::verify_disk(
        &disk.original,
        &CancellationToken::new(),
        &super::progress::Progress::silent(),
    )
    .unwrap();
}

#[test]
fn new_archive_refuses_unverified_disk_and_never_publishes_changed_original_or_replacement() {
    for changed in ["unverified", "original", "replacement"] {
        let (source, mut manifest) = fixture();
        let output = tempfile::tempdir().unwrap();
        let disk = disk_override(source.path(), &output.path().join("cleaned.img"));
        manifest.schema = 2;
        if changed != "unverified" {
            manifest.entries = files::scan_with_disk(
                &source.path().into(),
                Some(&disk),
                &CancellationToken::new(),
                &super::progress::Progress::silent(),
            )
            .unwrap();
            let path = if changed == "original" {
                source.path().join("vm/disk.img")
            } else {
                disk.path.clone()
            };
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            // Changing a former hole must be detected even when the mtime is restored.
            if changed == "original" {
                file.seek(SeekFrom::Start(1024 * 1024 + 19)).unwrap();
            }
            file.write_all(b"changed fixture content").unwrap();
            file.set_times(fs::FileTimes::new().set_modified(modified))
                .unwrap();
        }
        let archive = output.path().join("must-not-publish.cmaccount");
        assert!(
            codec::write(
                source.path(),
                &archive,
                &manifest,
                &password(),
                false,
                4,
                &CancellationToken::new(),
            )
            .is_err(),
            "{changed}"
        );
        assert!(!archive.exists(), "{changed}");
    }
}

#[test]
fn a_copy_is_not_written_into_the_account_it_is_made_of() {
    let (source, manifest) = fixture();
    let inside = source.path().join("copy.cmaccount");
    let refused = codec::write(
        source.path(),
        &inside,
        &manifest,
        &password(),
        false,
        4,
        &CancellationToken::new(),
    );
    assert!(matches!(refused, Err(ArchiveError::AmongDisks)));
    assert!(!inside.exists());
}

#[test]
fn disk_exclusion_requires_the_known_single_disk_layout() {
    let (source, mut manifest) = fixture();
    let token = CancellationToken::new();
    fs::write(
        source.path().join("vm/disk.raw"),
        b"must never bypass exclusion",
    )
    .unwrap();
    assert!(files::disk_source(source.path(), &token).is_err());
    manifest.schema = 2;
    manifest.entries = files::scan(source.path(), &token).unwrap();
    assert!(manifest.validate().is_err());
    fs::remove_file(source.path().join("vm/disk.raw")).unwrap();
    fs::write(
        source.path().join("vm/other.qcow2"),
        b"unknown disk fixture",
    )
    .unwrap();
    assert!(files::disk_source(source.path(), &token).is_err());
    fs::remove_file(source.path().join("vm/other.qcow2")).unwrap();
    fs::remove_file(source.path().join("vm/disk.img")).unwrap();
    fs::create_dir(source.path().join("vm/disk.img")).unwrap();
    assert!(files::disk_source(source.path(), &token).is_err());
}

#[test]
fn portable_linux_boot_state_and_keys_survive_and_other_platforms_are_rejected() {
    let (source, mut manifest) = fixture();
    cm_platform::create_private_dir(&source.path().join("keys")).unwrap();
    for (name, bytes) in [
        ("vm/seed.img", b"private seed".as_slice()),
        (
            "vm/uefi-vars.fd",
            b"persistent Windows QEMU firmware".as_slice(),
        ),
        ("keys/id_ed25519", b"test-only guest key".as_slice()),
        (
            "keys/host_ed25519.pub",
            b"test-only pinned host key".as_slice(),
        ),
    ] {
        fs::write(source.path().join(name), bytes).unwrap();
    }
    fs::write(source.path().join("vm/runtime.log"), b"must not transfer").unwrap();
    manifest.entries = files::scan(source.path(), &CancellationToken::new()).unwrap();
    assert!(
        !manifest
            .entries
            .iter()
            .any(|entry| entry.path.ends_with("runtime.log"))
    );
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("portable.cmaccount");
    codec::write(
        source.path(),
        &archive,
        &manifest,
        &password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let target = tempfile::tempdir().unwrap();
    let imported = codec::read(
        &archive,
        &password(),
        Some(target.path()),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(imported.instance.id, manifest.instance.id);
    for entry in &manifest.entries {
        if !entry.directory {
            assert_eq!(
                fs::read(source.path().join(&entry.path)).unwrap(),
                fs::read(target.path().join(&entry.path)).unwrap(),
                "{}",
                entry.path
            );
        }
    }
    let expected = format::platform().unwrap();
    manifest.platform = if expected.0 == "windows" {
        "macos"
    } else {
        "windows"
    }
    .into();
    assert!(matches!(manifest.validate(), Err(ArchiveError::Platform)));
    manifest.platform = expected.0.into();
    manifest.architecture = if expected.1 == "x86_64" {
        "aarch64"
    } else {
        "x86_64"
    }
    .into();
    assert!(matches!(manifest.validate(), Err(ArchiveError::Platform)));
}

#[test]
fn rejects_traversal_duplicate_parent_conflicts_and_resource_bombs() {
    let (_, mut manifest) = fixture();
    for bad in [
        "../disk.img",
        "/vm/disk.img",
        "vm\\disk.img",
        "vm/a:stream",
        "vm/CON",
        "vm/./x",
        "vm/x ",
        "vm/a?b",
    ] {
        assert!(!format::safe_relative(bad), "{bad}");
    }
    manifest.entries.push(manifest.entries[0].clone());
    assert!(manifest.validate().is_err());
    manifest.entries.pop();
    manifest.entries[0].size = format::MAX_LOGICAL + 1;
    assert!(manifest.validate().is_err());
    manifest.entries[0].size = 0;
    manifest.architecture = "other".into();
    assert!(matches!(manifest.validate(), Err(ArchiveError::Platform)));
}

#[test]
fn cancellation_and_source_changes_never_publish_an_archive() {
    let (source, manifest) = fixture();
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("account.cmaccount");
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        codec::write(
            source.path(),
            &path,
            &manifest,
            &password(),
            false,
            4,
            &token
        ),
        Err(ArchiveError::Cancelled)
    ));
    assert!(!path.exists());
    let mut disk = fs::OpenOptions::new()
        .write(true)
        .open(source.path().join("vm/disk.img"))
        .unwrap();
    disk.write_all(b"changed previous hole").unwrap();
    assert!(
        codec::write(
            source.path(),
            &path,
            &manifest,
            &password(),
            false,
            4,
            &CancellationToken::new()
        )
        .is_err()
    );
    assert!(!path.exists());
}

#[test]
fn a_copy_is_noted_before_it_is_begun_and_the_note_goes_with_it() {
    let (source, manifest) = fixture();
    let output = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let write = |notes: &std::path::Path, token: &CancellationToken| {
        codec::write_with_progress(
            &source.path().into(),
            &output.path().join("account.cmaccount"),
            &manifest,
            &password(),
            false,
            4,
            token,
            &super::progress::Progress::silent(),
            notes,
        )
    };
    let names = |folder: &std::path::Path| -> Vec<_> {
        fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect()
    };
    let no_folder = data.path().join("no folder");
    fs::write(&no_folder, b"").unwrap();
    let notes = data.path().join("notes");
    let cancelled = CancellationToken::new();
    cancelled.cancel();

    assert!(write(&no_folder, &CancellationToken::new()).is_err());
    assert!(names(output.path()).is_empty());

    let stopped = write(&notes, &cancelled);
    assert!(matches!(stopped, Err(ArchiveError::Cancelled)));
    assert!(names(output.path()).is_empty());
    assert!(names(&notes).is_empty());

    write(&notes, &CancellationToken::new()).unwrap();
    assert_eq!(names(output.path()), ["account.cmaccount"]);
    assert!(names(&notes).is_empty());
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_and_hard_link_sources_and_never_replaces_a_destination() {
    use std::os::unix::fs::symlink;
    let (source, manifest) = fixture();
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("account.cmaccount");
    fs::write(&path, b"existing file").unwrap();
    assert!(
        codec::write(
            source.path(),
            &path,
            &manifest,
            &password(),
            false,
            4,
            &CancellationToken::new()
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"existing file");
    symlink("/etc/passwd", source.path().join("keys")).unwrap();
    assert!(files::scan(source.path(), &CancellationToken::new()).is_err());
    fs::remove_file(source.path().join("keys")).unwrap();
    fs::hard_link(
        source.path().join("instance.json"),
        source.path().join("vm/seed.img"),
    )
    .unwrap();
    assert!(files::scan(source.path(), &CancellationToken::new()).is_err());
}

#[test]
fn manifest_duplicate_fields_and_unknown_fields_are_rejected() {
    let (_, manifest) = fixture();
    let json = serde_json::to_string(&manifest).unwrap();
    let duplicate = json.replacen("\"schema\":1", "\"schema\":1,\"schema\":1", 1);
    assert!(serde_json::from_str::<Manifest>(&duplicate).is_err());
    let unknown = json.replacen("\"schema\":1", "\"schema\":1,\"unexpected\":true", 1);
    assert!(serde_json::from_str::<Manifest>(&unknown).is_err());
}

pub(super) fn extracted_stage(
    source: &std::path::Path,
    manifest: &Manifest,
    data: &std::path::Path,
) -> tempfile::TempDir {
    let staging = data.join("account-archive-staging");
    cm_platform::create_private_dir(&staging).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(staging)
        .unwrap();
    cm_platform::create_private_dir(&stage.path().join("account")).unwrap();
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("stage.cmaccount");
    codec::write(
        source,
        &archive,
        manifest,
        &password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    codec::read(
        &archive,
        &password(),
        Some(&stage.path().join("account")),
        &CancellationToken::new(),
    )
    .unwrap();
    stage
}

#[test]
fn account_commit_preserves_uuid_avoids_name_conflicts_and_rejects_duplicate_uuid() {
    use super::commit;
    let (source, mut manifest) = fixture();
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = cm_platform::MemoryStore::new();
    let id = manifest.instance.id;
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    assert_eq!(applied.instance.id, id);
    assert_eq!(store.list_instances().unwrap().len(), 1);
    let before = fs::read(instances.join(id.to_string()).join("vm/disk.img")).unwrap();
    let (_, mut second) = fixture();
    second.entries = files::scan(source.path(), &CancellationToken::new()).unwrap();
    let stage = extracted_stage(source.path(), &second, data.path());
    let second = commit::apply(&mut store, &secrets, &instances, stage, second).unwrap();
    assert_eq!(second.instance.name.as_str(), "Portable (2)");
    assert_eq!(second.instance.slot.get(), 2);
    let (_, duplicate) = fixture();
    manifest = duplicate;
    manifest.instance.id = id;
    manifest.entries = files::scan(source.path(), &CancellationToken::new()).unwrap();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    assert!(matches!(
        commit::apply(&mut store, &secrets, &instances, stage, manifest),
        Err(ArchiveError::Conflict)
    ));
    assert_eq!(
        before,
        fs::read(instances.join(id.to_string()).join("vm/disk.img")).unwrap()
    );
}

#[test]
fn recovery_rolls_back_only_its_uncommitted_published_directory() {
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let root = data.path().join("account-archive-staging");
    cm_platform::create_private_dir(&root).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(&root)
        .unwrap()
        .keep();
    let account = stage.join("account");
    cm_platform::create_private_dir(&account).unwrap();
    fs::write(account.join("persistent"), b"partial import").unwrap();
    let identity = files::directory_identity(&account).unwrap();
    let id = InstanceId::generate();
    fs::write(
        stage.join("journal.json"),
        serde_json::to_vec(
            &serde_json::json!({"schema":1,"account":id,"proxy":null,"directory":identity}),
        )
        .unwrap(),
    )
    .unwrap();
    files::rename_exclusive(&account, &instances.join(id.to_string())).unwrap();
    let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    super::commit::recover(&store, &cm_platform::MemoryStore::new(), data.path()).unwrap();
    assert!(!instances.join(id.to_string()).exists());
    assert!(!stage.exists());
}

#[test]
fn recovery_preserves_an_unrelated_directory_when_inode_does_not_match() {
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let root = data.path().join("account-archive-staging");
    cm_platform::create_private_dir(&root).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(&root)
        .unwrap()
        .keep();
    let id = InstanceId::generate();
    let target = instances.join(id.to_string());
    cm_platform::create_private_dir(&target).unwrap();
    fs::write(target.join("do-not-touch"), b"existing account").unwrap();
    fs::write(stage.join("journal.json"),serde_json::to_vec(&serde_json::json!({"schema":1,"account":id,"proxy":null,"directory":{"device":0,"inode":0}})).unwrap()).unwrap();
    let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    assert!(super::commit::recover(&store, &cm_platform::MemoryStore::new(), data.path()).is_err());
    assert_eq!(
        fs::read(target.join("do-not-touch")).unwrap(),
        b"existing account"
    );
    assert!(stage.exists());
}

#[test]
fn legacy_manifest_without_hardware_gets_unique_profile_fitted_to_memory() {
    let (_, mut source) = fixture();
    source.instance.resources.memory_mib = 8192;
    let mut value = serde_json::to_value(&source).unwrap();
    value["instance"]
        .as_object_mut()
        .unwrap()
        .remove("hardware");

    let encoded = serde_json::to_string(&value).unwrap();
    let mut imported: Manifest = serde_json::from_str(&encoded).unwrap();
    assert!(imported.legacy_hardware_missing);
    let existing = vec![instance()];
    super::hydrate_legacy_hardware(&mut imported, &existing, None).unwrap();
    assert!(!imported.legacy_hardware_missing);
    assert!(imported.instance.hardware.presentation.is_none());
    assert_ne!(
        imported.instance.hardware.preset,
        existing[0].hardware.preset
    );
    assert_ne!(
        imported.instance.hardware.nic.mac,
        existing[0].hardware.nic.mac
    );
    assert!(imported.instance.hardware.memory_summary.contains("8 GB"));
    if !imported.instance.hardware.memory.is_empty() {
        assert_eq!(
            imported
                .instance
                .hardware
                .memory
                .iter()
                .map(|module| module.size_mib)
                .sum::<u32>(),
            8192
        );
    }

    let first_import = imported.instance.clone();
    let mut next_import: Manifest =
        serde_json::from_str(&serde_json::to_string(&value).unwrap()).unwrap();
    super::hydrate_legacy_hardware(
        &mut next_import,
        &[existing[0].clone(), first_import.clone()],
        None,
    )
    .unwrap();
    assert!(next_import.instance.hardware.presentation.is_none());
    assert_ne!(
        next_import.instance.hardware.preset,
        first_import.hardware.preset
    );
    assert_ne!(
        next_import.instance.hardware.nic.mac,
        first_import.hardware.nic.mac
    );
}

#[test]
fn archive_hydration_leaves_an_explicit_hardware_profile_unchanged() {
    let (_, mut manifest) = fixture();
    let new_profile = cm_model::HardwareProfile::generate_new(
        cm_model::HardwareArch::host(),
        [0x76; 32],
        &[],
        manifest.instance.resources.memory_mib,
    )
    .unwrap();
    assert!(new_profile.presentation.is_some());
    for profile in [manifest.instance.hardware.clone(), new_profile] {
        manifest.instance.hardware = profile.clone();
        let value = serde_json::to_value(&manifest).unwrap();
        assert!(value["instance"].get("hardware").is_some());
        assert_eq!(
            value["instance"]["hardware"].get("presentation").is_some(),
            profile.presentation.is_some()
        );

        let mut parsed: Manifest =
            serde_json::from_str(&serde_json::to_string(&value).unwrap()).unwrap();
        assert!(!parsed.legacy_hardware_missing);
        super::hydrate_legacy_hardware(&mut parsed, &[], None).unwrap();
        assert_eq!(parsed.instance.hardware, profile);
    }
}

#[test]
fn legacy_archive_profile_uses_the_copied_linux_seed_network_identity() {
    let (source, manifest) = fixture();
    let source_id = uuid::Uuid::from_u128(41);
    fs::write(
        source.path().join("instance.json"),
        serde_json::to_vec(&serde_json::json!({
            "format": 1, "base_image": "fixture",
            "guest_user": {"name": "copy", "uid": 501, "gid": 20, "home": "/home/copy"},
            "first_boot_done": true, "network_identity": source_id,
        }))
        .unwrap(),
    )
    .unwrap();
    let mut value = serde_json::to_value(manifest).unwrap();
    value["instance"]
        .as_object_mut()
        .unwrap()
        .remove("hardware");
    let mut imported: Manifest =
        serde_json::from_str(&serde_json::to_string(&value).unwrap()).unwrap();
    let mac = cm_instance::recorded_network_mac(source.path(), imported.instance.id.as_uuid())
        .unwrap()
        .unwrap();
    assert_eq!(mac, cm_model::legacy_mac(&source_id.to_string()));

    super::hydrate_legacy_hardware(&mut imported, &[], Some(&mac)).unwrap();

    assert!(imported.instance.hardware.presentation.is_none());
    assert_eq!(imported.instance.hardware.nic.mac, mac);
    imported.instance.hardware.validate().unwrap();
}
