use super::*;

fn os(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

fn mapped(role: Role, source: io::Error) -> ApiError {
    ApiError::from(ArchiveError::File { role, source })
}

#[test]
fn an_archive_cut_short_reads_as_incomplete() {
    let eof = || io::Error::from(io::ErrorKind::UnexpectedEof);
    for cut in [
        ArchiveError::Contents(eof()),
        ArchiveError::Decrypt(age::DecryptError::Io(eof())),
    ] {
        let error = ApiError::from(cut);
        assert_eq!(error.code, ErrorCode::BackupCorrupt);
        assert!(error.message.contains("incomplete"), "{}", error.message);
    }
    let damaged = ApiError::from(ArchiveError::Contents(io::ErrorKind::InvalidData.into()));
    assert_eq!(damaged.code, ErrorCode::BackupCorrupt);
    assert!(!damaged.message.contains("incomplete"));
}

#[test]
fn a_source_that_shrinks_while_a_copy_is_made_changed_rather_than_broke() {
    let error = ApiError::from(ArchiveError::Io(io::ErrorKind::UnexpectedEof.into()));
    assert_eq!(error.code, ErrorCode::AccountArchiveSourceChanged);
    assert!(!error.message.contains("incomplete"));
    let disk = mapped(Role::LinuxDisk, io::ErrorKind::UnexpectedEof.into());
    assert_eq!(disk.code, ErrorCode::AccountArchiveSourceChanged);
    let checked = ApiError::from(ArchiveError::SourceChanged("source changed during export"));
    assert_eq!(checked.code, ErrorCode::AccountArchiveSourceChanged);
    assert!(checked.message.contains("source changed during export"));
}

#[test]
fn a_destination_that_refuses_the_file_says_why() {
    let denied = mapped(Role::Destination, io::ErrorKind::PermissionDenied.into());
    assert_eq!(denied.code, ErrorCode::FolderAccessDenied);
    assert_eq!(denied.params["reason"], "archive_destination");
    let read_only = mapped(Role::Destination, io::ErrorKind::ReadOnlyFilesystem.into());
    assert_eq!(read_only.code, ErrorCode::FolderAccessDenied);
    let full = mapped(Role::Destination, io::ErrorKind::StorageFull.into());
    assert_eq!(full.code, ErrorCode::NotEnoughDisk);
    assert_eq!(full.params["reason"], "archive_destination");
    let name = mapped(Role::Destination, io::ErrorKind::InvalidFilename.into());
    assert_eq!(name.code, ErrorCode::FileNameInvalid);
    let large = mapped(Role::Destination, io::ErrorKind::FileTooLarge.into());
    assert_eq!(large.code, ErrorCode::FileTooLarge);
    let gone = mapped(Role::Destination, io::ErrorKind::NotFound.into());
    assert_eq!(gone.code, ErrorCode::FolderMissing);
    assert_eq!(gone.params["reason"], "archive_destination");
}

#[test]
fn a_copy_among_accounts_disks_needs_another_destination() {
    let refused = ApiError::from(ArchiveError::AmongDisks);
    assert_eq!(refused.code, ErrorCode::FolderAccessDenied);
    assert_eq!(refused.params["reason"], "archive_destination");
}

#[test]
fn an_export_never_says_that_a_file_is_damaged() {
    let unfit = || {
        let nameless = cm_model::ProxyCredentials {
            username: String::new(),
            password: "".into(),
        };
        [
            ArchiveError::Invalid("unsupported Linux disk layout"),
            ArchiveError::Json(serde_json::from_str::<u8>("{").unwrap_err()),
            ArchiveError::Validation(nameless.validate().unwrap_err()),
        ]
    };
    for error in unfit() {
        assert_eq!(ApiError::from(error).code, ErrorCode::BackupCorrupt);
    }
    for error in unfit() {
        let told = export_failure(error);
        assert_eq!(told.code, ErrorCode::AccountArchiveUnsupported);
        assert!(!told.message.contains("damaged"), "{}", told.message);
        assert_eq!(told.param("reason"), None, "no disk with errors");
    }
    let changed = export_failure(ArchiveError::SourceChanged("its proxy is gone"));
    assert_eq!(changed.code, ErrorCode::AccountArchiveSourceChanged);
    let cancelled = export_failure(ArchiveError::Cancelled);
    assert_eq!(cancelled.code, ErrorCode::Cancelled);
}

#[test]
fn an_archive_that_cannot_be_read_names_the_file() {
    let denied = mapped(Role::Archive, io::ErrorKind::PermissionDenied.into());
    assert_eq!(denied.code, ErrorCode::FolderAccessDenied);
    assert_eq!(denied.params["reason"], "archive_file");
    let gone = mapped(Role::Archive, io::ErrorKind::NotFound.into());
    assert_eq!(gone.code, ErrorCode::NotFound);
    assert_eq!(gone.params["reason"], "archive_file");
}

#[test]
fn a_file_another_program_holds_is_named_by_its_role() {
    let busy = mapped(Role::LinuxDisk, io::ErrorKind::ResourceBusy.into());
    assert_eq!(busy.code, ErrorCode::FileInUse);
    assert_eq!(busy.params["item"], "linux_disk");
    let scanned = mapped(Role::AccountFiles, io::ErrorKind::PermissionDenied.into());
    assert_eq!(scanned.code, ErrorCode::FileInUse);
    assert_eq!(scanned.params["item"], "account_files");
    let full = mapped(Role::Workspace, io::ErrorKind::StorageFull.into());
    assert_eq!(full.code, ErrorCode::NotEnoughDisk);
    assert_eq!(full.params["reason"], "archive_workspace");
}

#[test]
fn a_shortage_found_before_writing_reports_both_sizes() {
    let error = ApiError::from(ArchiveError::NoSpace {
        role: Role::Destination,
        needed: 19 << 30,
        available: 3 << 30,
    });
    assert_eq!(error.code, ErrorCode::NotEnoughDisk);
    assert_eq!(error.params["needed"], (19_u64 << 30).to_string());
    assert_eq!(error.params["available"], (3_u64 << 30).to_string());
    assert_eq!(error.params["reason"], "archive_destination");
}

#[test]
fn an_unknown_failure_stays_internal_with_its_role_and_os_code_only() {
    let error = mapped(
        Role::Destination,
        io::Error::other("/Users/someone/private/path"),
    );
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(error.message.contains("writing the archive file"));
    assert!(!error.message.contains("/Users"));
    let coded = mapped(Role::Workspace, os(5_000));
    assert_eq!(coded.code, ErrorCode::Internal);
    assert!(
        coded.message.ends_with("(os error 5000)"),
        "{}",
        coded.message
    );
}

#[cfg(unix)]
#[test]
fn unix_failures_map_from_their_error_numbers() {
    assert_eq!(
        mapped(Role::Destination, os(libc::ENOSPC)).code,
        ErrorCode::NotEnoughDisk
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::EDQUOT)).code,
        ErrorCode::NotEnoughDisk
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::EACCES)).code,
        ErrorCode::FolderAccessDenied
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::EPERM)).code,
        ErrorCode::FolderAccessDenied
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::EROFS)).code,
        ErrorCode::FolderAccessDenied
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::ENAMETOOLONG)).code,
        ErrorCode::FileNameInvalid
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::EFBIG)).code,
        ErrorCode::FileTooLarge
    );
    assert_eq!(
        mapped(Role::Destination, os(libc::ENXIO)).code,
        ErrorCode::FolderMissing
    );
    assert_eq!(
        mapped(Role::LinuxDisk, os(libc::EBUSY)).code,
        ErrorCode::FileInUse
    );
    assert_eq!(
        mapped(Role::Workspace, os(libc::EIO)).code,
        ErrorCode::Internal
    );
}

#[cfg(windows)]
#[test]
fn windows_failures_map_from_their_error_codes() {
    for (code, expected) in [
        (32, ErrorCode::FileInUse),
        (33, ErrorCode::FileInUse),
        (1224, ErrorCode::FileInUse),
        (225, ErrorCode::FileInUse),
        (5, ErrorCode::FolderAccessDenied),
        (19, ErrorCode::FolderAccessDenied),
        (362, ErrorCode::FolderAccessDenied),
        (112, ErrorCode::NotEnoughDisk),
        (39, ErrorCode::NotEnoughDisk),
        (206, ErrorCode::FileNameInvalid),
        (123, ErrorCode::FileNameInvalid),
        (223, ErrorCode::FileTooLarge),
        (21, ErrorCode::FolderMissing),
        (3, ErrorCode::FolderMissing),
    ] {
        assert_eq!(mapped(Role::Destination, os(code)).code, expected, "{code}");
    }
    assert_eq!(mapped(Role::LinuxDisk, os(32)).code, ErrorCode::FileInUse);
    assert_eq!(mapped(Role::LinuxDisk, os(5)).code, ErrorCode::FileInUse);
    assert!(may_clear_soon(&os(32)));
    assert!(!may_clear_soon(&os(5)));
}

#[test]
fn naming_a_role_only_changes_plain_io_failures() {
    let named = Err::<(), _>(ArchiveError::Io(io::ErrorKind::PermissionDenied.into()))
        .role(Role::Destination)
        .unwrap_err();
    assert!(matches!(
        named,
        ArchiveError::File {
            role: Role::Destination,
            ..
        }
    ));
    let kept = Err::<(), _>(ArchiveError::Invalid("reason"))
        .role(Role::Destination)
        .unwrap_err();
    assert!(matches!(kept, ArchiveError::Invalid("reason")));
    let first = Err::<(), _>(io::Error::from(io::ErrorKind::NotFound))
        .role(Role::LinuxDisk)
        .role(Role::Destination)
        .unwrap_err();
    assert!(matches!(
        first,
        ArchiveError::File {
            role: Role::LinuxDisk,
            ..
        }
    ));
}
