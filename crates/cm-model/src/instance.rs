use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::build_place::BuildPlace;
use crate::claude_engine::ClaudeEngineSetting;
use crate::claude_version::ClaudeVersion;
use crate::environment::Environment;
use crate::hardware::HardwareProfile;
use crate::id::{DiskLocationId, InstanceId, ProxyId};
use crate::name::InstanceName;
use crate::provider::Provider;
use crate::validation::{ParseEnumError, ResourceField, ValidationError};

/// An account: one Linux VM with its own proxy, folders, and command ([`Instance::command`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: InstanceId,
    pub slot: Slot,
    pub name: InstanceName,
    pub color: Color,
    pub proxy_id: Option<ProxyId>,
    pub environment: Environment,
    pub resources: Resources,
    /// The machine this account's Linux believes it runs on. Older records, which predate
    /// profiles, read back with the fixture profile; the store fills them in on upgrade.
    #[serde(default)]
    pub hardware: HardwareProfile,
    #[serde(default)]
    pub proxy_location_override: Option<crate::ProxyLocationOverride>,
    /// Whether the time zone and the language follow where the proxy exits
    /// (`docs/proxies.md`〈時區與語言跟隨代理〉); `false` when the person chose them. `None` for
    /// an account from before the daemon kept this, until the app says what it had recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub follow_proxy_region: Option<bool>,
    /// Whether the time zone is the person's own choice, or was confirmed by where the proxy
    /// the account has now exits. An account does not start before it is.
    #[serde(default)]
    pub is_timezone_settled: bool,
    pub share_sessions: bool,
    #[serde(default)]
    pub sync_host_sessions: bool,
    /// Lets Linux reach private (LAN) addresses directly from this computer; off by default.
    #[serde(default)]
    pub lan_access: bool,
    /// Claude Code launch options added to every new `claude` session, by id: sorted, without
    /// duplicates. Ids this build does not know (from a newer version) are kept and ignored.
    #[serde(default)]
    pub claude_options: Vec<String>,
    /// Most of Claude's own work that runs at once in this account: the sub-sessions it opens
    /// and the delegated tasks it works on, together (`docs/delegation.md`〈同時進行的任務〉).
    /// `None` is automatic: no limit of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task_limit: Option<u32>,
    /// Where its agents' builds, test suites and package installs run (docs/host-builds.md).
    #[serde(default)]
    pub build_place: BuildPlace,
    /// The Claude Code release this account is held to, with Claude Code's own updates off;
    /// `None` follows the latest release and lets Claude Code update itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub claude_version: Option<ClaudeVersion>,
    /// Which sign-in conversations and 協作 work with when they choose none (docs/engines.md).
    #[serde(default)]
    pub engine: ClaudeEngineSetting,
    /// Whether the account has Claude. It has Claude, Codex or both; one that does not say is
    /// from before Codex, and has Claude alone.
    #[serde(default = "has_it")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_claude: bool,
    /// Whether the account has OpenAI's Codex.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_codex: bool,
    /// Version of the account's picture (`avatar.png` in its folder): a short hash of the
    /// file, so clients know when to fetch it again. `None` shows its initial on its color.
    #[serde(default)]
    pub avatar: Option<String>,
    /// Which folder holds the account's Linux disk (docs/data-model.md); `None` is Claude
    /// Manager's data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub disk_location: Option<DiskLocationId>,
    pub sort_order: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn has_it() -> bool {
    true
}

impl Instance {
    pub fn has(&self, provider: Provider) -> bool {
        match provider {
            Provider::Claude => self.has_claude,
            Provider::Codex => self.has_codex,
        }
    }

    /// What the crew calls the account's `provider`, one of its workers.
    pub fn worker_name(&self, provider: Provider) -> String {
        let mut others = Provider::ALL.into_iter().filter(|other| *other != provider);
        let has_other = others.any(|other| self.has(other));
        provider.worker_name(self.name.as_str(), has_other)
    }

    /// Whom a new conversation is with that names nobody: Claude, where the account has it.
    pub fn default_provider(&self) -> Provider {
        if self.has_claude {
            Provider::Claude
        } else {
            Provider::Codex
        }
    }

    /// Whether its conversations are in this computer's library while that is on: Claude's are,
    /// Codex keeps its own.
    pub fn syncs_conversations(&self) -> bool {
        self.has_claude && self.sync_host_sessions
    }

    /// The terminal command the account goes by, in messages and to confirm its removal: `claudeN`,
    /// or `codexN` where it has Codex alone.
    pub fn command(&self) -> String {
        self.slot.command(self.default_provider())
    }
}

/// The highest [`Instance::task_limit`] the user can set.
pub const MAX_TASK_LIMIT: u32 = 1024;

/// Whether `limit` is a task limit the user can set: 1 to [`MAX_TASK_LIMIT`].
pub fn is_task_limit(limit: u32) -> bool {
    (1..=MAX_TASK_LIMIT).contains(&limit)
}

/// The `N` in `claudeN` and `codexN`, which are one account. Starts at 1 and is never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "number"))]
#[serde(try_from = "u32", into = "u32")]
pub struct Slot(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("slot numbers start at 1")]
pub struct InvalidSlot;

impl Slot {
    pub const FIRST: Slot = Slot(1);

    pub fn new(number: u32) -> Option<Self> {
        (number >= 1).then_some(Self(number))
    }

    pub fn get(self) -> u32 {
        self.0
    }

    /// The command that opens `provider` in this slot's account, such as `claude2`. What the
    /// account itself goes by is [`Instance::command`].
    pub fn command(self, provider: Provider) -> String {
        format!("{provider}{}", self.0)
    }

    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl TryFrom<u32> for Slot {
    type Error = InvalidSlot;

    fn try_from(number: u32) -> Result<Self, Self::Error> {
        Self::new(number).ok_or(InvalidSlot)
    }
}

impl From<Slot> for u32 {
    fn from(slot: Slot) -> Self {
        slot.0
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Accent color that tells accounts apart in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Blue,
    Purple,
    Pink,
    Orange,
    Yellow,
    Green,
    Teal,
    Graphite,
}

impl Color {
    pub const ALL: [Color; 8] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Graphite,
    ];

    /// Default color for a new account, cycling through the palette by slot.
    pub fn for_slot(slot: Slot) -> Self {
        let index = (slot.get() - 1) as usize % Self::ALL.len();
        Self::ALL[index]
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Graphite => "graphite",
        }
    }
}

impl FromStr for Color {
    type Err = ParseEnumError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|color| color.as_str().eq_ignore_ascii_case(text))
            .ok_or_else(|| ParseEnumError {
                kind: "color",
                value: text.to_owned(),
            })
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Virtual hardware for an account's VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    pub cpus: u32,
    pub memory_mib: u32,
    pub disk_gib: u32,
}

impl Resources {
    pub const CPUS: (u32, u32) = (1, 64);
    pub const MEMORY_MIB: (u32, u32) = (2048, 256 * 1024);
    pub const DISK_GIB: (u32, u32) = (16, 8192);

    pub const DEFAULT: Self = Self {
        cpus: 4,
        memory_mib: 4096,
        disk_gib: 32,
    };

    pub fn validate(&self) -> Result<(), ValidationError> {
        check_range(ResourceField::Cpus, self.cpus, Self::CPUS)?;
        check_range(ResourceField::MemoryMib, self.memory_mib, Self::MEMORY_MIB)?;
        check_range(ResourceField::DiskGib, self.disk_gib, Self::DISK_GIB)
    }

    /// Validates a change from `current`. Disks can grow but never shrink.
    pub fn validate_change(&self, current: &Self) -> Result<(), ValidationError> {
        self.validate()?;
        if self.disk_gib < current.disk_gib {
            return Err(ValidationError::DiskShrink {
                current_gib: current.disk_gib,
            });
        }
        Ok(())
    }
}

impl Default for Resources {
    fn default() -> Self {
        Self::DEFAULT
    }
}

fn check_range(
    field: ResourceField,
    value: u32,
    (min, max): (u32, u32),
) -> Result<(), ValidationError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ValidationError::Resources { field, min, max })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_start_at_one() {
        assert_eq!(Slot::new(0), None);
        assert_eq!(Slot::FIRST.command(Provider::Claude), "claude1");
        assert_eq!(Slot::FIRST.command(Provider::Codex), "codex1");
        assert!(serde_json::from_str::<Slot>("0").is_err());
        assert_eq!(serde_json::from_str::<Slot>("3").unwrap().get(), 3);
    }

    #[test]
    fn colors_cycle_by_slot() {
        assert_eq!(Color::for_slot(Slot::FIRST), Color::Blue);
        assert_eq!(Color::for_slot(Slot::new(9).unwrap()), Color::Blue);
        assert_eq!(Color::for_slot(Slot::new(8).unwrap()), Color::Graphite);
        assert_eq!("Teal".parse::<Color>().unwrap(), Color::Teal);
        assert!("red".parse::<Color>().is_err());
    }

    #[test]
    fn resources_enforce_minimums_and_grow_only_disks() {
        assert!(Resources::DEFAULT.validate().is_ok());
        let small_memory = Resources {
            memory_mib: 1024,
            ..Resources::DEFAULT
        };
        assert!(matches!(
            small_memory.validate(),
            Err(ValidationError::Resources {
                field: ResourceField::MemoryMib,
                ..
            })
        ));
        let no_cpu = Resources {
            cpus: 0,
            ..Resources::DEFAULT
        };
        assert!(no_cpu.validate().is_err());
        let smaller_disk = Resources {
            disk_gib: 16,
            ..Resources::DEFAULT
        };
        assert!(matches!(
            smaller_disk.validate_change(&Resources::DEFAULT),
            Err(ValidationError::DiskShrink { current_gib: 32 })
        ));
        let bigger_disk = Resources {
            disk_gib: 64,
            ..Resources::DEFAULT
        };
        assert!(bigger_disk.validate_change(&Resources::DEFAULT).is_ok());
    }

    fn account() -> serde_json::Value {
        serde_json::json!({
            "id": "0190b8a0-0000-7000-8000-000000000001",
            "slot": 1,
            "name": "Work",
            "color": "blue",
            "proxyId": null,
            "environment": { "timezone": "Etc/UTC", "locale": "en_US.UTF-8" },
            "resources": Resources::DEFAULT,
            "shareSessions": false,
            "sortOrder": 0,
            "createdAt": Timestamp::UNIX_EPOCH,
            "updatedAt": Timestamp::UNIX_EPOCH,
        })
    }

    #[test]
    fn an_account_from_before_codex_has_claude_alone() {
        let earlier: Instance = serde_json::from_value(account()).unwrap();
        assert!(earlier.has(Provider::Claude) && !earlier.has(Provider::Codex));
        assert_eq!(earlier.default_provider(), Provider::Claude);

        let mut both = earlier.clone();
        both.has_codex = true;
        assert!(both.has(Provider::Claude) && both.has(Provider::Codex));
        assert_eq!(both.default_provider(), Provider::Claude);

        let mut codex = both.clone();
        codex.has_claude = false;
        assert_eq!(codex.default_provider(), Provider::Codex);
        let commands = [&earlier, &both, &codex].map(Instance::command);
        assert_eq!(commands, ["claude1", "claude1", "codex1"]);
        let named = |account: &Instance| Provider::ALL.map(|own| account.worker_name(own));
        assert_eq!(named(&both), ["Work · Claude", "Work · Codex"]);
        assert_eq!(named(&earlier)[0], "Work");
        assert_eq!(named(&codex)[1], "Work");
        for account in [earlier, both, codex] {
            let wire = serde_json::to_value(&account).unwrap();
            // Both are always said, unlike a conversation's provider.
            assert_eq!(wire["hasClaude"], account.has_claude);
            assert_eq!(wire["hasCodex"], account.has_codex);
            assert_eq!(serde_json::from_value::<Instance>(wire).unwrap(), account);
        }
    }

    #[test]
    fn only_an_account_with_its_disk_elsewhere_says_where() {
        let mut account: Instance = serde_json::from_value(account()).unwrap();
        assert_eq!(account.disk_location, None);
        let wire = serde_json::to_value(&account).unwrap();
        assert!(
            wire.get("diskLocation").is_none(),
            "as before there was a choice"
        );

        let place = DiskLocationId::generate();
        account.disk_location = Some(place);
        let wire = serde_json::to_value(&account).unwrap();
        assert_eq!(wire["diskLocation"], place.to_string());
        assert_eq!(serde_json::from_value::<Instance>(wire).unwrap(), account);
    }
}
