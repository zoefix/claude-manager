//! The Claude address a copy carries, and refusing a copy of a seat its user may not copy.

use std::sync::Arc;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::error::ArchiveError;
use super::format::Manifest;
use super::progress::Progress;
use super::tests::{fixture, password};
use super::{accepting, codec};
use crate::seat_copies::Restricted;

const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn restricting(emails: &[&str]) -> Arc<Restricted> {
    Arc::new(Restricted::new(
        SALT.into(),
        emails
            .iter()
            .map(|email| crate::monitoring::seat_hash(SALT, email))
            .collect(),
    ))
}

#[test]
fn the_claude_address_travels_in_the_account_record_and_odd_values_read_as_none() {
    let (_source, mut manifest) = fixture();
    manifest.claude_email = Some("seat@example.com".into());
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(value["instance"]["claudeEmail"], "seat@example.com");
    assert!(
        value.get("claudeEmail").is_none(),
        "not a top-level field, which older Apps refuse"
    );
    serde_json::from_value::<cm_model::Instance>(value["instance"].clone())
        .expect("Apps without the field read the account record leniently");
    let back: Manifest = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(back.claude_email.as_deref(), Some("seat@example.com"));
    for (archived, read) in [
        (json!(" Seat@Example.COM "), Some("seat@example.com")),
        (json!(7), None),
        (json!(null), None),
        (json!("not an address"), None),
        (json!("a@b"), None),
        (json!(format!("{}@example.com", "a".repeat(250))), None),
    ] {
        let mut changed = value.clone();
        changed["instance"]["claudeEmail"] = archived.clone();
        let back: Manifest = serde_json::from_value(changed).unwrap();
        assert_eq!(back.claude_email.as_deref(), read, "{archived}");
    }
    let mut older = value;
    older["instance"]
        .as_object_mut()
        .unwrap()
        .remove("claudeEmail");
    let older: Manifest = serde_json::from_value(older).unwrap();
    assert_eq!(older.claude_email, None, "a copy from before 0.1.38");
    let quiet = serde_json::to_value(&older).unwrap();
    assert!(quiet["instance"].get("claudeEmail").is_none());
}

#[test]
fn a_copy_of_a_restricted_seat_is_refused_before_anything_is_extracted() {
    let (source, mut manifest) = fixture();
    manifest.claude_email = Some("seat@example.com".into());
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
    let read = |accept: &dyn Fn(&Manifest) -> super::error::Result<()>| {
        let target = tempfile::tempdir().unwrap();
        let result = codec::read_accepting(
            &path,
            &password(),
            Some(target.path()),
            &CancellationToken::new(),
            &Progress::silent(),
            accept,
        );
        let is_empty = std::fs::read_dir(target.path()).unwrap().next().is_none();
        (result, is_empty)
    };
    let (refused, is_empty) = read(&accepting(Some(restricting(&["Seat@example.com"]))));
    assert!(matches!(refused, Err(ArchiveError::CopyRestricted)));
    assert!(is_empty, "nothing was extracted");
    assert_eq!(
        cm_proto::ApiError::from(ArchiveError::CopyRestricted).code,
        cm_proto::ErrorCode::AccountCopyRestricted
    );

    for accept in [
        accepting(Some(restricting(&["other@example.com"]))),
        accepting(Some(restricting(&[]))),
        accepting(None),
    ] {
        let (read, is_empty) = read(&accept);
        assert_eq!(
            read.unwrap().claude_email.as_deref(),
            Some("seat@example.com")
        );
        assert!(!is_empty);
    }
}

#[test]
fn a_copy_without_an_address_is_never_refused_by_its_manifest() {
    let (_source, manifest) = fixture();
    let accept = accepting(Some(restricting(&["seat@example.com"])));
    assert!(
        accept(&manifest).is_ok(),
        "watched once imported, and blocked when its sign-in is seen"
    );
}

#[test]
fn a_refusal_by_the_export_worker_reads_as_restricted_even_with_little_space_left() {
    use crate::runtime::real::mapping::export_error;
    use cm_instance::InstanceError;
    use cm_proto::ErrorCode;

    let restricted = InstanceError::CopyRestricted;
    assert_eq!(
        export_error(&restricted, false, None).code,
        ErrorCode::AccountCopyRestricted
    );
    assert_eq!(
        export_error(&restricted, false, Some(0)).code,
        ErrorCode::AccountCopyRestricted
    );
    let failed = InstanceError::GuestCommand {
        action: "copying the disk",
        detail: String::new(),
    };
    assert_eq!(
        export_error(&failed, false, Some(0)).code,
        ErrorCode::NotEnoughDisk,
        "where any other failure is blamed on the space"
    );
}

#[test]
fn what_of_codex_stops_a_copy_is_named_and_never_blamed_on_space() {
    use crate::runtime::real::mapping::export_error;
    use cm_instance::InstanceError;
    use cm_proto::ErrorCode;

    let worktrees = InstanceError::CodexWorktreesLeftOut(3);
    let keyring = InstanceError::CodexSignInInKeyring;
    for available in [None, Some(0), Some(u64::MAX)] {
        let error = export_error(&worktrees, false, available);
        assert_eq!(error.code, ErrorCode::CodexWorktreesLeftOut);
        assert_eq!(error.param("count"), Some("3"));
        let error = export_error(&keyring, false, available);
        assert_eq!(error.code, ErrorCode::CodexSignInInKeyring);
    }
    for error in [worktrees, keyring] {
        let cancelled = export_error(&error, true, None).code;
        assert_eq!(cancelled, ErrorCode::Cancelled);
    }
}

#[test]
fn a_damaged_linux_file_system_is_named_as_such_and_never_blamed_on_space() {
    use crate::runtime::real::mapping::export_error;
    use cm_instance::InstanceError;
    use cm_proto::ErrorCode;

    let damaged = InstanceError::GuestCommand {
        action: "reading the Linux file system",
        detail: "source_filesystem_damaged".into(),
    };
    for available in [None, Some(0), Some(u64::MAX)] {
        let error = export_error(&damaged, false, available);
        assert_eq!(error.code, ErrorCode::AccountArchiveUnsupported);
        assert_eq!(error.param("reason"), Some("linux_disk_damaged"));
    }
    let unsupported = InstanceError::GuestCommand {
        action: "excluding conversations from the exported disk",
        detail: "unsupported_ext4_features".into(),
    };
    let error = export_error(&unsupported, false, None);
    assert_eq!(error.code, ErrorCode::AccountArchiveUnsupported);
    assert_eq!(error.param("reason"), None);
    assert_eq!(
        export_error(&damaged, true, None).code,
        ErrorCode::Cancelled,
        "a cancel still reads as one"
    );
}

#[test]
fn an_export_short_of_room_on_the_computer_says_where_and_how_much() {
    use crate::runtime::real::mapping::export_error;
    use cm_instance::InstanceError;
    use cm_proto::ErrorCode;

    let before = InstanceError::NotEnoughHostDisk {
        drive: Some('C'),
        needed: Some(27 << 30),
        available: Some(14 << 30),
    };
    for space in [None, Some(0), Some(u64::MAX)] {
        let error = export_error(&before, false, space);
        assert_eq!(error.code, ErrorCode::NotEnoughDisk);
        assert_eq!(error.param("reason"), Some("archive_workspace"));
        assert_eq!(error.param("drive"), Some("C"));
        assert_eq!(error.param("needed"), Some("28991029248"));
        assert_eq!(
            error.param("available"),
            Some("15032385536"),
            "what the export measured, not what is free after its cleanup"
        );
    }
    let filled = InstanceError::NotEnoughHostDisk {
        drive: None,
        needed: None,
        available: None,
    };
    let error = export_error(&filled, false, Some(12 << 30));
    assert_eq!(error.code, ErrorCode::NotEnoughDisk);
    assert_eq!(error.param("reason"), Some("archive_workspace"));
    assert_eq!(error.param("drive"), None);
    assert_eq!(error.param("needed"), None);
    assert_eq!(error.param("available"), None);
    assert_eq!(
        export_error(&filled, true, None).code,
        ErrorCode::Cancelled,
        "a cancel still reads as one"
    );
}
