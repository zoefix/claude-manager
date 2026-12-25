use std::io;

use cm_proto::{ApiError, ErrorCode};
use thiserror::Error;

/// The file an archive operation was working on when the system refused it. The app may name
/// it; a path never leaves the daemon this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// The folder a copy is saved to and the file written there.
    Destination,
    /// The account's settings, keys, seed and firmware variables.
    AccountFiles,
    /// The account's Linux disk.
    LinuxDisk,
    /// The private folder an export or import works in, and the copies made inside it.
    Workspace,
    /// An account copy being read.
    Archive,
}

impl Role {
    fn describe(self) -> &'static str {
        match self {
            Self::Destination => "writing the archive file",
            Self::AccountFiles => "reading the account's files",
            Self::LinuxDisk => "reading the Linux disk",
            Self::Workspace => "using the private archive workspace",
            Self::Archive => "reading the archive file",
        }
    }

    /// `item` of `file_in_use`.
    fn item(self) -> &'static str {
        match self {
            Self::Destination | Self::Archive => "archive_file",
            Self::AccountFiles => "account_files",
            Self::LinuxDisk => "linux_disk",
            Self::Workspace => "workspace",
        }
    }

    /// Files of the account itself, which a stopped account keeps still.
    fn is_source(self) -> bool {
        matches!(self, Self::AccountFiles | Self::LinuxDisk)
    }
}

#[derive(Debug, Error)]
pub(super) enum ArchiveError {
    #[error("account archive directory is unavailable")]
    Paths(#[from] cm_platform::PathsError),
    #[error("account archive I/O failed")]
    Io(#[from] io::Error),
    #[error("account archive I/O failed while {}", .role.describe())]
    File {
        role: Role,
        #[source]
        source: io::Error,
    },
    #[error("not enough free disk space while {}", .role.describe())]
    NoSpace {
        role: Role,
        needed: u64,
        available: u64,
    },
    #[error("the account changed while it was copied: {0}")]
    SourceChanged(&'static str),
    #[error("account archive JSON is invalid")]
    Json(#[from] serde_json::Error),
    #[error("account archive encryption failed")]
    Encrypt(#[source] age::EncryptError),
    #[error("account archive decryption failed")]
    Decrypt(#[source] age::DecryptError),
    #[error("account archive contents are damaged")]
    Contents(#[source] io::Error),
    #[error("account archive database operation failed")]
    Store(#[from] cm_store::StoreError),
    #[error("account credentials could not be transferred")]
    Secrets(#[from] cm_platform::SecretError),
    #[error("the account's proxy could not be read")]
    Proxy(#[source] ApiError),
    #[error("invalid account settings")]
    Validation(#[from] cm_model::ValidationError),
    #[error("the archive password is incorrect")]
    Password,
    #[error("the archive is damaged or unsafe: {0}")]
    Invalid(&'static str),
    #[error(
        "the archive requires a supported schema, an App version at most ten releases apart, and the same platform and architecture"
    )]
    Platform,
    #[error("the archive output file already exists")]
    Exists,
    #[error("an archive cannot be saved in a folder that holds accounts' Linux disks")]
    AmongDisks,
    #[error("the account already exists or an import is incomplete")]
    Conflict,
    #[error("account archive operation was cancelled")]
    Cancelled,
    #[error("the copy holds a company-managed Claude seat this user may not copy")]
    CopyRestricted,
}

/// What a refused file operation means for the person, whatever the platform called it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OsFailure {
    NoSpace,
    TooLarge,
    Denied,
    InUse,
    BadName,
    Missing,
    CutShort,
    Other,
}

fn os_failure(error: &io::Error) -> OsFailure {
    use io::ErrorKind as Kind;
    #[cfg(windows)]
    if let Some(code) = error.raw_os_error() {
        match code {
            // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_USER_MAPPED_FILE, and the
            // virus scanner's ERROR_VIRUS_INFECTED / ERROR_VIRUS_DELETED.
            32 | 33 | 1224 | 225 | 226 => return OsFailure::InUse,
            // ERROR_INVALID_NAME, ERROR_BAD_PATHNAME, ERROR_FILENAME_EXCED_RANGE.
            123 | 161 | 206 => return OsFailure::BadName,
            // ERROR_NOT_READY, ERROR_DEV_NOT_EXIST, ERROR_DEVICE_NOT_CONNECTED: the drive left.
            21 | 55 | 1167 => return OsFailure::Missing,
            // ERROR_FILE_TOO_LARGE: FAT32 and its 4 GB limit.
            223 => return OsFailure::TooLarge,
            // ERROR_CLOUD_FILE_*: OneDrive and other synced folders refusing a write.
            358..=406 => return OsFailure::Denied,
            _ => {}
        }
    }
    #[cfg(unix)]
    if let Some(code) = error.raw_os_error() {
        match code {
            libc::EFBIG => return OsFailure::TooLarge,
            libc::EILSEQ => return OsFailure::BadName,
            libc::ENXIO | libc::ENODEV => return OsFailure::Missing,
            _ => {}
        }
    }
    match error.kind() {
        Kind::StorageFull | Kind::QuotaExceeded => OsFailure::NoSpace,
        Kind::FileTooLarge => OsFailure::TooLarge,
        Kind::PermissionDenied | Kind::ReadOnlyFilesystem => OsFailure::Denied,
        Kind::ResourceBusy | Kind::ExecutableFileBusy => OsFailure::InUse,
        Kind::InvalidFilename => OsFailure::BadName,
        Kind::NotFound => OsFailure::Missing,
        Kind::UnexpectedEof => OsFailure::CutShort,
        _ => OsFailure::Other,
    }
}

/// Another program holds the file only for a moment, such as a scan of a file just written.
#[cfg(windows)]
pub(super) fn may_clear_soon(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

fn changed(reason: &'static str) -> ApiError {
    ApiError::new(
        ErrorCode::AccountArchiveSourceChanged,
        format!("the account changed while it was copied: {reason}"),
    )
}

fn file_error(role: Role, source: &io::Error, message: String) -> ApiError {
    let in_use =
        || ApiError::new(ErrorCode::FileInUse, message.clone()).with_param("item", role.item());
    match (os_failure(source), role) {
        (OsFailure::NoSpace, _) => ApiError::new(ErrorCode::NotEnoughDisk, message.clone())
            .with_param("reason", space_reason(role)),
        (OsFailure::TooLarge, Role::Destination) => ApiError::new(ErrorCode::FileTooLarge, message),
        (OsFailure::Denied, Role::Destination) => {
            ApiError::new(ErrorCode::FolderAccessDenied, message)
                .with_param("reason", "archive_destination")
        }
        (OsFailure::BadName, Role::Destination) => {
            ApiError::new(ErrorCode::FileNameInvalid, message)
        }
        (OsFailure::Missing, Role::Destination) => ApiError::new(ErrorCode::FolderMissing, message)
            .with_param("reason", "archive_destination"),
        (OsFailure::Denied, Role::Archive) => ApiError::new(ErrorCode::FolderAccessDenied, message)
            .with_param("reason", "archive_file"),
        (OsFailure::Missing, Role::Archive) => ApiError::new(ErrorCode::NotFound, message)
            .with_param("what", "archive")
            .with_param("reason", "archive_file"),
        (OsFailure::InUse, _) => in_use(),
        // A scanner or backup tool holding one of the account's own files refuses access to it.
        (OsFailure::Denied, role) if role.is_source() => in_use(),
        (OsFailure::Missing | OsFailure::CutShort, role) if role.is_source() => {
            changed("a file disappeared or shrank")
        }
        _ => ApiError::internal(match source.raw_os_error() {
            Some(code) => format!("{message} (os error {code})"),
            None => message,
        }),
    }
}

fn space_reason(role: Role) -> &'static str {
    if role == Role::Destination {
        "archive_destination"
    } else {
        "archive_workspace"
    }
}

impl From<ArchiveError> for ApiError {
    fn from(error: ArchiveError) -> Self {
        // The reply only names the kind of failure; the cause has to reach the log.
        if !matches!(
            error,
            ArchiveError::Exists
                | ArchiveError::AmongDisks
                | ArchiveError::Password
                | ArchiveError::Cancelled
                | ArchiveError::CopyRestricted
        ) {
            tracing::warn!(error = ?error, "account archive operation failed");
        }
        // An archive being read that ends early was cut short on its way here.
        if error.is_cut_short() {
            return ApiError::new(
                ErrorCode::BackupCorrupt,
                "the archive is incomplete: the file ends early",
            );
        }
        let message = error.to_string();
        let code = match error {
            ArchiveError::File { role, source } => return file_error(role, &source, message),
            // A file of the account itself that the reading could not attribute.
            ArchiveError::Io(source) => return file_error(Role::AccountFiles, &source, message),
            ArchiveError::NoSpace {
                role,
                needed,
                available,
            } => {
                return ApiError::new(ErrorCode::NotEnoughDisk, message)
                    .with_param("reason", space_reason(role))
                    .with_param("needed", needed)
                    .with_param("available", available);
            }
            ArchiveError::SourceChanged(reason) => return changed(reason),
            ArchiveError::Exists => ErrorCode::BackupFileExists,
            ArchiveError::AmongDisks => {
                return ApiError::new(ErrorCode::FolderAccessDenied, message)
                    .with_param("reason", "archive_destination");
            }
            ArchiveError::Password => ErrorCode::BackupWrongPassword,
            ArchiveError::Platform => ErrorCode::AccountArchiveUnsupported,
            ArchiveError::Conflict => ErrorCode::AccountArchiveConflict,
            ArchiveError::Cancelled => ErrorCode::Cancelled,
            ArchiveError::CopyRestricted => return crate::seat_copies::refused(),
            ArchiveError::Proxy(error) => return error,
            ArchiveError::Paths(_)
            | ArchiveError::Encrypt(_)
            | ArchiveError::Store(_)
            | ArchiveError::Secrets(_) => ErrorCode::Internal,
            ArchiveError::Json(_)
            | ArchiveError::Invalid(_)
            | ArchiveError::Decrypt(_)
            | ArchiveError::Contents(_)
            | ArchiveError::Validation(_) => ErrorCode::BackupCorrupt,
        };
        ApiError::new(code, message)
    }
}

/// What an export says when it fails. It reads no archive that could be damaged: what is invalid
/// there is something of the account itself, which no copy can hold.
pub(super) fn export_failure(error: ArchiveError) -> ApiError {
    let reason = match &error {
        ArchiveError::Invalid(reason) => *reason,
        ArchiveError::Json(_) | ArchiveError::Validation(_) => "its settings are invalid",
        _ => return error.into(),
    };
    tracing::warn!(error = ?error, "account export failed");
    ApiError::new(
        ErrorCode::AccountArchiveUnsupported,
        format!("the account cannot be copied: {reason}"),
    )
}

pub(super) type Result<T> = std::result::Result<T, ArchiveError>;

impl ArchiveError {
    /// Whether the archive being read ended before its contents did.
    fn is_cut_short(&self) -> bool {
        let cause = match self {
            Self::Contents(cause) | Self::Decrypt(age::DecryptError::Io(cause)) => cause,
            _ => return false,
        };
        cause.kind() == io::ErrorKind::UnexpectedEof
    }

    /// Names the file a plain I/O failure happened to; other failures keep what they say.
    pub(super) fn in_role(self, role: Role) -> Self {
        match self {
            Self::Io(source) => Self::File { role, source },
            other => other,
        }
    }
}

/// Names the file an operation works on, for the failure it may end in.
pub(super) trait Context<T> {
    fn role(self, role: Role) -> Result<T>;
}

impl<T> Context<T> for io::Result<T> {
    fn role(self, role: Role) -> Result<T> {
        self.map_err(|source| ArchiveError::File { role, source })
    }
}

impl<T> Context<T> for Result<T> {
    fn role(self, role: Role) -> Result<T> {
        self.map_err(|error| error.in_role(role))
    }
}

pub(super) fn require(condition: bool, reason: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(ArchiveError::Invalid(reason))
    }
}

/// Like [`require`], for a check that the account's files stayed as they were scanned.
pub(super) fn unchanged(condition: bool, reason: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(ArchiveError::SourceChanged(reason))
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
