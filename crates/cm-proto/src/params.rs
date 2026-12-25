//! Request parameters. Values arrive unvalidated; the daemon checks them and answers with a
//! specific error code (for example `invalid_name`) rather than a generic decoding error.

use std::collections::BTreeSet;

use cm_model::{
    Appearance, Color, FolderId, HardwareEdit, InstanceId, LanguagePreference, ProxyCredentials,
    ProxyId, QuitBehavior, VoicePreferences,
};
use serde::{Deserialize, Serialize};

use crate::desk_notices::NoticesPatch;
use crate::wallpaper::WallpaperPatch;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ShutdownParams {
    /// Stop running accounts instead of refusing with `busy`.
    pub force: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct SubscribeParams {
    /// Limit account events to one account (any reference form).
    pub instance: Option<String>,
}

/// Names one account by UUID, slot, `claudeN`, or name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceTarget {
    pub instance: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ResourcesPatch {
    pub cpus: Option<u32>,
    pub memory_mib: Option<u32>,
    pub disk_gib: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NewInstance {
    pub name: String,
    #[serde(default)]
    pub proxy_id: Option<ProxyId>,
    /// Defaults to a color picked by slot.
    #[serde(default)]
    pub color: Option<Color>,
    /// Without one the account follows its proxy, and starts once the daemon knows where that
    /// exits; never this computer's own.
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    /// Whether the time zone and the language follow where the proxy exits
    /// (`Instance::follow_proxy_region`); absent: not with a `timezone`, else they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub follow_proxy_region: Option<bool>,
    /// Missing values come from the default resources preference.
    #[serde(default)]
    pub resources: ResourcesPatch,
    /// Retired account conversation pool; kept for older clients and always ignored.
    #[serde(default)]
    pub share_sessions: bool,
    /// Conversation sync (`docs/conversation-sync.md`): on unless asked otherwise.
    #[serde(default = "is_on")]
    pub sync_host_sessions: bool,
    /// The Claude Code release to hold the account to, such as `2.1.325` (at least
    /// `cm_model::ClaudeVersion::MINIMUM`); absent or `latest` follows the latest release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_version: Option<String>,
    /// Whether the account has Claude; it does unless told otherwise. One of the two at least.
    #[serde(default = "is_on")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_claude: bool,
    /// Whether the account has OpenAI's Codex, which its Linux then installs.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_codex: bool,
}

fn is_on() -> bool {
    true
}

/// Changes to an account; absent fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct InstancePatch {
    pub name: Option<String>,
    pub color: Option<Color>,
    /// Switch to another proxy. An account's proxy can be replaced but not removed.
    pub proxy_id: Option<ProxyId>,
    pub timezone: Option<String>,
    pub locale: Option<String>,
    /// Whether the time zone and the language follow where the proxy exits
    /// (`Instance::follow_proxy_region`). `true` looks at once. Absent, a new `timezone` or
    /// `locale` is the person's own choice, and the account stops following.
    pub follow_proxy_region: Option<bool>,
    pub resources: ResourcesPatch,
    pub proxy_location_override: Option<ProxyLocationChange>,
    pub share_sessions: Option<bool>,
    pub sync_host_sessions: Option<bool>,
    pub lan_access: Option<bool>,
    /// Replaces the account's Claude Code launch options (ids from `claude.launchOptions`);
    /// ids it already has that this daemon does not know may stay.
    pub claude_options: Option<Vec<String>>,
    /// The account's limit of Claude's own work at once (`Instance::task_limit`).
    pub task_limit: Option<TaskLimitChange>,
    /// Where its agents' builds, tests and package installs run (`Instance::build_place`).
    pub build_place: Option<cm_model::BuildPlace>,
    /// Hold the account to a Claude Code release, or follow the latest again
    /// (`Instance::claude_version`); applied at the next start.
    pub claude_version: Option<ClaudeVersionChange>,
    /// Which sign-in conversations and 協作 work with when they choose none
    /// (`Instance::engine`); the conversations that run keep theirs until they start again.
    pub engine: Option<cm_model::ClaudeEngineSetting>,
    pub sort_order: Option<u32>,
    /// Changes to the machine the Linux presents; applied at the next boot. Boxed: the whole
    /// patch travels inside the method registry's single request enum.
    pub hardware: Option<Box<HardwareEdit>>,
}

/// A new task limit: automatic, or a number from 1 to `cm_model::MAX_TASK_LIMIT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum TaskLimitChange {
    Auto,
    Set(u32),
}

/// A new Claude Code version choice: the latest release, with Claude Code's own updates, or
/// one release (`2.1.325`, unvalidated until the daemon reads it) with them off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum ClaudeVersionChange {
    Latest,
    Pin(String),
}

/// An omitted patch field keeps the current override; auto removes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum ProxyLocationChange {
    Auto,
    Set(Box<cm_model::ProxyLocationOverride>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstance {
    pub id: InstanceId,
    pub patch: InstancePatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeleteInstance {
    pub id: InstanceId,
    /// Must equal the account's command, such as `claude2`.
    pub confirm: String,
    /// Also delete the account's proxy if no other account uses it.
    #[serde(default)]
    pub delete_proxy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartInstance {
    pub instance: String,
    /// Answer only once the account is running (or failed to start).
    #[serde(default)]
    pub wait: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StopInstance {
    pub instance: String,
    /// Skip the graceful shutdown.
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct StopAll {
    pub force: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NewProxy {
    pub name: String,
    /// Empty when `link` is given.
    #[serde(default)]
    pub host: String,
    /// 0 when `link` is given.
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub credentials: Option<ProxyCredentials>,
    /// A share link or Xray outbound JSON. When present it defines the whole proxy, and
    /// `host`, `port` and `credentials` must be left empty.
    #[serde(default)]
    pub link: Option<String>,
    /// The saved proxy that connections to this one go through first.
    #[serde(default)]
    pub front: Option<ProxyId>,
}

impl std::fmt::Debug for NewProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewProxy")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("credentials", &self.credentials)
            .field("link", &self.link.as_ref().map(|_| "<redacted>"))
            .field("front", &self.front)
            .finish()
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyPatch {
    pub name: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    /// Replaces the whole proxy definition (protocol, server, secrets) from a share link or
    /// Xray outbound JSON. `host`, `port` and `credentials` must then be left unchanged.
    pub link: Option<String>,
}

impl std::fmt::Debug for ProxyPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyPatch")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("link", &self.link.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// What to do with a proxy's stored user name and password.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CredentialsChange {
    #[default]
    Keep,
    Clear,
    Set(ProxyCredentials),
}

/// What to do with the proxy that a proxy goes through first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FrontChange {
    #[default]
    Keep,
    /// Connects from this computer.
    Clear,
    Set(ProxyId),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateProxy {
    pub id: ProxyId,
    #[serde(default)]
    pub patch: ProxyPatch,
    #[serde(default)]
    pub credentials: CredentialsChange,
    #[serde(default)]
    pub front: FrontChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProxyTarget {
    pub id: ProxyId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AddFolder {
    pub path: String,
    /// Accounts to share with, in any reference form. Adds to existing access.
    pub instances: Vec<String>,
    /// Replace shared folders inside `path` with it, merging their access; without this,
    /// such a request fails with `folder_contains_shared`.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetFolderAccess {
    pub id: FolderId,
    /// The complete list of accounts that may see the folder.
    pub instances: Vec<InstanceId>,
}

/// Lets an account that sees a shared folder change it, or only read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetFolderReadOnly {
    pub id: FolderId,
    /// An account that may see the folder.
    pub instance: InstanceId,
    pub read_only: bool,
}

/// The words `system.reset` must be given, so that no request erases everything by accident.
pub const RESET_CONFIRMATION: &str = "remove all data";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResetParams {
    /// Must be exactly `remove all data` ([`RESET_CONFIRMATION`]), whatever the language.
    pub confirm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FolderTarget {
    pub id: FolderId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CheckFolder {
    pub path: String,
    pub instance: String,
}

/// Changes to preferences; absent fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct PreferencesPatch {
    pub language: Option<LanguagePreference>,
    pub appearance: Option<Appearance>,
    pub idle_stop_minutes: Option<u32>,
    pub quit_behavior: Option<QuitBehavior>,
    pub menu_bar: Option<bool>,
    pub hide_icon_in_background: Option<bool>,
    pub desktop_icon_avatar: Option<bool>,
    /// Replaces the whole set.
    pub desktop_icon_avatar_hidden: Option<BTreeSet<InstanceId>>,
    pub terminal: TerminalPatch,
    pub default_resources: ResourcesPatch,
    pub share_with_mac: Option<bool>,
    pub conversation_sync: Option<bool>,
    pub conversation_sync_introduced: Option<bool>,
    pub copy_from_linux: Option<bool>,
    pub onboarding_done: Option<bool>,
    pub wallpaper: WallpaperPatch,
    /// Replaces all of voice input's settings at once (`docs/voice-input.md`); the daemon
    /// restores missing built-in styles and emptied built-in prompts first.
    pub voice: Option<VoicePreferences>,
    /// The notices the app shows of its own; how long they are quiet is not changed here.
    pub notices: Option<NoticesPatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalPatch {
    pub font_size: Option<u32>,
    pub theme: Option<String>,
    pub screen_reader: Option<bool>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn proxy_location_patch_distinguishes_unchanged_and_automatic() {
        let unchanged: InstancePatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(unchanged.proxy_location_override, None);
        let automatic: InstancePatch =
            serde_json::from_value(json!({"proxyLocationOverride": {"kind": "auto"}})).unwrap();
        assert_eq!(
            automatic.proxy_location_override,
            Some(ProxyLocationChange::Auto)
        );
        assert!(
            serde_json::from_value::<ProxyLocationChange>(json!({"kind": "set", "value": {}}))
                .is_err()
        );
    }

    #[test]
    fn credentials_change_has_three_shapes() {
        let keep: UpdateProxy = serde_json::from_value(json!({"id": ProxyId::generate()})).unwrap();
        assert!(matches!(keep.credentials, CredentialsChange::Keep));
        let clear: CredentialsChange = serde_json::from_value(json!("clear")).unwrap();
        assert!(matches!(clear, CredentialsChange::Clear));
        let set: CredentialsChange =
            serde_json::from_value(json!({"set": {"username": "u", "password": "p"}})).unwrap();
        let CredentialsChange::Set(credentials) = set else {
            panic!("expected set");
        };
        assert_eq!(credentials.username, "u");
    }

    #[test]
    fn front_change_has_three_shapes() {
        let front = ProxyId::generate();
        let keep: UpdateProxy = serde_json::from_value(json!({"id": ProxyId::generate()})).unwrap();
        assert_eq!(keep.front, FrontChange::Keep);
        for (change, value) in [
            (FrontChange::Keep, json!("keep")),
            (FrontChange::Clear, json!("clear")),
            (FrontChange::Set(front), json!({ "set": front })),
        ] {
            assert_eq!(serde_json::to_value(change).unwrap(), value);
            let read: FrontChange = serde_json::from_value(value).unwrap();
            assert_eq!(read, change);
        }
    }

    #[test]
    fn new_instance_defaults() {
        let params: NewInstance = serde_json::from_value(json!({"name": "Work"})).unwrap();
        assert!(!params.share_sessions, "the pool is retired");
        assert!(params.sync_host_sessions, "conversations sync by default");
        assert!(
            params.has_claude && !params.has_codex,
            "one asked for before there was Codex has Claude alone"
        );
        assert_eq!(params.resources, ResourcesPatch::default());
    }

    #[test]
    fn read_only_must_be_spelled_out() {
        let id = FolderId::generate();
        let instance = InstanceId::generate();
        let params: SetFolderReadOnly =
            serde_json::from_value(json!({"id": id, "instance": instance, "readOnly": true}))
                .unwrap();
        assert!(params.read_only);
        assert!(
            serde_json::from_value::<SetFolderReadOnly>(json!({"id": id, "instance": instance}))
                .is_err(),
            "a request must say which way it changes access"
        );
    }
}
