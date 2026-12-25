use cm_model::{BackupPassword, InstanceId, InstanceName, Slot};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateAccountArchive {
    pub instance_id: InstanceId,
    pub path: String,
    pub password: BackupPassword,
    #[serde(default)]
    pub overwrite: bool,
    /// Changes nothing: copies hold no browser profile. Versions up to 0.1.62 left it out of the
    /// copy with this.
    #[serde(default)]
    pub without_browser: bool,
    /// Go on although folders of `codex --worktree` stay behind, instead of failing with
    /// `codex_worktrees_left_out`.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub without_codex_worktrees: bool,
    /// Names this export in `account.archive.progress` and `account.archive.cancel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub operation: Option<ArchiveOperation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenAccountArchive {
    pub path: String,
    pub password: BackupPassword,
    /// Names this inspection or import in `account.archive.progress` and
    /// `account.archive.cancel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub operation: Option<ArchiveOperation>,
}

/// A name the client picks for one archive operation: 1–64 letters, digits, `-` or `_`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(feature = "ts", ts(type = "string"))]
pub struct ArchiveOperation(String);

impl ArchiveOperation {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ArchiveOperation {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (1..=64).contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            Ok(Self(value))
        } else {
            Err("an archive operation is 1-64 letters, digits, '-' or '_'")
        }
    }
}

impl From<ArchiveOperation> for String {
    fn from(value: ArchiveOperation) -> Self {
        value.0
    }
}

/// `account.archive.cancel`: the operation to stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveOperationTarget {
    pub operation: ArchiveOperation,
}

/// What an archive operation is doing, in the order an export or import goes through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ArchiveStage {
    /// Checking the account and setting up a private workspace.
    Preparing,
    /// The isolated worker copies the Linux files, leaving conversation history out.
    LinuxCopy,
    /// The worker compares every copied Linux file with its original.
    LinuxCheck,
    /// Copying the browser profile; only versions up to 0.1.62 report it.
    Browser,
    /// Listing what the file will hold.
    Scanning,
    /// Encrypting and writing the file.
    Writing,
    /// Checking that the account did not change and finishing the file.
    Verifying,
    /// Unlocking the file and checking every part of it.
    Reading,
    /// Unpacking the file into a private folder.
    Extracting,
    /// Adding the account.
    Finishing,
}

/// Data of `account.archive.progress`, at most four a second per operation and once at
/// every change of stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountArchiveProgress {
    pub operation: ArchiveOperation,
    pub stage: ArchiveStage,
    /// Every stage this operation goes through, in order; it may grow while it runs.
    pub stages: Vec<ArchiveStage>,
    /// Bytes of this stage done so far.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub done: u64,
    /// Bytes this stage handles; 0 while unknown.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub total: u64,
}

/// Virtual environments and account-owned state. Every schema but the first excludes the
/// conversations. Schema 3 copies of versions up to 0.1.62 may also hold a browser profile,
/// which an import leaves out.
/// Legacy schema 1 may include history inside guest disks. External shared-folder
/// contents are excluded; copied credentials may still require server revalidation, and the
/// sign-in to Codex, which is for one computer, is never copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountArchiveSummary {
    pub schema: u32,
    pub platform: String,
    pub architecture: String,
    pub created_at: Timestamp,
    pub app_version: String,
    pub account_id: InstanceId,
    pub name: InstanceName,
    pub slot: Slot,
    pub file_count: u32,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub logical_bytes: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub stored_bytes: u64,
    pub includes_linux: bool,
    /// The copy holds a browser profile, as versions up to 0.1.62 made them; an import leaves it
    /// out.
    #[serde(default)]
    pub includes_browser: bool,
    /// Whether the account has Claude; copies from before there was a choice do not say.
    #[serde(default = "has_it")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_claude: bool,
    /// Whether the account has Codex, which somebody has to sign in to once more.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_codex: bool,
    /// `excluded`; legacy schema 1 uses `guest-disk-only`.
    pub conversation_scope: String,
    /// References only; import grants no access and requires explicit rebinding.
    pub external_folders: Vec<String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn has_it() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountArchiveCreated {
    pub path: String,
    pub summary: AccountArchiveSummary,
    /// Always empty: copies hold no browser profile. Versions up to 0.1.62 named the browser
    /// sign-ins their copy could not carry.
    #[serde(default)]
    pub left_out: BrowserLeftOut,
}

/// Sign-ins bound to the source device (device-bound sessions, passkeys kept in the
/// device's enclave, bound browser sign-in tokens, app-bound cookies). They cannot move,
/// so an export leaves them out; their sites need a new sign-in after import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserLeftOut {
    /// `device_session`, `passkeys`, `chrome_sign_in`, `app_bound_cookie`.
    pub kinds: Vec<String>,
    /// Lowercase host names, at most 64.
    pub sites: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountArchiveImported {
    pub id: InstanceId,
    pub name: InstanceName,
    pub slot: Slot,
    pub external_folders: Vec<String>,
}
