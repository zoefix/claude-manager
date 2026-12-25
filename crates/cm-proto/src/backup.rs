//! Settings backups: an encrypted file holding accounts, proxy servers with their
//! credentials, shared folders, and preferences.

use cm_model::{BackupPassword, InstanceId, InstanceName, ProxyId, ProxyName, Slot};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Parameters of `backup.create`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreateBackup {
    /// Absolute path of the file to write.
    pub path: String,
    pub password: BackupPassword,
    /// Replace an existing file instead of failing with `backup_file_exists`.
    #[serde(default)]
    pub overwrite: bool,
}

/// Parameters of `backup.inspect` and `backup.restore`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenBackup {
    /// Absolute path of the backup file.
    pub path: String,
    pub password: BackupPassword,
}

/// Result of `backup.create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BackupCreated {
    pub path: String,
    pub summary: BackupSummary,
}

/// What a backup holds. Result of `backup.inspect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    pub created_at: Timestamp,
    /// The Claude Manager version that made the backup.
    pub app_version: String,
    /// In slot order.
    pub accounts: Vec<BackupAccount>,
    pub proxies: u32,
    pub folders: u32,
    /// Some proxy server's user name and password are in the backup.
    pub has_credentials: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BackupAccount {
    pub name: InstanceName,
    pub slot: Slot,
    pub proxy_name: Option<ProxyName>,
    /// Whether the account has Claude; daemons from before there was a choice do not say.
    #[serde(default = "has_it")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_claude: bool,
    /// Whether the account has OpenAI's Codex.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_codex: bool,
}

fn has_it() -> bool {
    true
}

/// Result of `backup.restore`: everything in the backup, as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// In slot order.
    pub accounts: Vec<RestoredAccount>,
    pub proxies: Vec<RestoredProxy>,
    pub folders: Vec<RestoredFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RestoredAccount {
    pub id: InstanceId,
    pub name: InstanceName,
    pub slot: Slot,
    /// The name in the backup, when another account already had it.
    pub backup_name: Option<InstanceName>,
    /// The slot in the backup, when another account already had it.
    pub backup_slot: Option<Slot>,
    /// Whether the account has Claude now; daemons from before there was a choice do not say.
    #[serde(default = "has_it")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_claude: bool,
    /// Whether the account has OpenAI's Codex now.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_codex: bool,
    /// Created by the restore. It has no Linux disk yet, so its first start sets up Linux
    /// from scratch.
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RestoredProxy {
    pub id: ProxyId,
    pub name: ProxyName,
    /// The name in the backup, when another proxy server already had it.
    pub backup_name: Option<ProxyName>,
    pub has_credentials: bool,
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RestoredFolder {
    pub path: String,
    pub state: RestoredFolderState,
}

/// Whether a restored shared folder can be used as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RestoredFolderState {
    Ok,
    /// Nothing is at the path on this Mac.
    Missing,
    /// Something other than the shared folder is at the path; it must be shared again.
    Changed,
    /// The folder could not be checked, for example because macOS denied access.
    Inaccessible,
    /// The folder rules do not allow sharing it here. It stays unusable.
    Forbidden,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parameters_carry_the_password_but_never_show_it() {
        let params: CreateBackup = serde_json::from_value(json!({
            "path": "/Users/a/settings.cmbackup",
            "password": "correct horse battery",
        }))
        .unwrap();
        assert!(!params.overwrite);
        assert!(!format!("{params:?}").contains("correct horse"));
        let json = serde_json::to_value(&params).unwrap();
        assert_eq!(json["password"], "correct horse battery");
        let error = serde_json::from_value::<OpenBackup>(json!({
            "path": "/Users/a/settings.cmbackup",
            "password": 271828182845_u64,
        }))
        .unwrap_err();
        assert!(!error.to_string().contains("271828182845"), "{error}");
    }

    #[test]
    fn folder_states_are_camel_case() {
        assert_eq!(
            serde_json::to_value(RestoredFolderState::Forbidden).unwrap(),
            json!("forbidden")
        );
    }
}
