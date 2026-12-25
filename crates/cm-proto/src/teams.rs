//! Who a member of a project (`docs/crew.md`) is, how it looks, and who did something.

use cm_model::{InstanceId, Provider};
use serde::de::{self, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Most folders one project has.
pub const MAX_TEAM_FOLDERS: usize = 16;
/// Most characters of a text avatar (a monogram such as `監` or `UI`).
pub const MAX_ROLE_MONOGRAM_CHARS: usize = 2;

/// Whether `id` is a project's id, a team's of before the crew too: `g` and five lowercase
/// letters or digits.
pub fn is_team_id(id: &str) -> bool {
    is_short_id(id, b'g')
}

/// Whether `id` is a goal id: `o` and five lowercase letters or digits.
pub fn is_goal_id(id: &str) -> bool {
    is_short_id(id, b'o')
}

/// Whether `id` is a role id of a team of before the crew: a preset's (`coding`) or a role the
/// person added (`r` and five lowercase letters or digits). Safe in file names.
pub fn is_role_id(id: &str) -> bool {
    TeamRolePreset::ALL.iter().any(|preset| preset.id() == id) || is_short_id(id, b'r')
}

fn is_short_id(id: &str, prefix: u8) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 6
        && bytes[0] == prefix
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The roles every team of before the crew started with. A preset role's id is
/// [`TeamRolePreset::id`], the same in every team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRolePreset {
    /// 駕駛員: runs the main conversations, splits the work and hands it to roles.
    Lead,
    /// 調研
    Research,
    /// 產品規劃
    Product,
    /// 架構設計
    Architecture,
    /// UI 設計
    UiDesign,
    /// 程式設計
    Coding,
    /// 程式碼審查
    CodeReview,
    /// 測試
    Testing,
    /// 調試
    Debugging,
    /// 驗收
    Acceptance,
    /// 運維: deploys and releases, fully automatic.
    Operations,
    /// 文件撰寫
    Docs,
}

impl TeamRolePreset {
    pub const ALL: [Self; 12] = [
        Self::Lead,
        Self::Research,
        Self::Product,
        Self::Architecture,
        Self::UiDesign,
        Self::Coding,
        Self::CodeReview,
        Self::Testing,
        Self::Debugging,
        Self::Acceptance,
        Self::Operations,
        Self::Docs,
    ];

    /// The role's id in every team; the wire name of the preset.
    pub fn id(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Research => "research",
            Self::Product => "product",
            Self::Architecture => "architecture",
            Self::UiDesign => "ui_design",
            Self::Coding => "coding",
            Self::CodeReview => "code_review",
            Self::Testing => "testing",
            Self::Debugging => "debugging",
            Self::Acceptance => "acceptance",
            Self::Operations => "operations",
            Self::Docs => "docs",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.id() == id)
    }

    /// The avatar a preset role starts with, in every team.
    pub fn default_avatar(self) -> TeamRoleAvatar {
        let (icon, color) = match self {
            Self::Lead => (TeamRoleIcon::Lead, TeamColor::Amber),
            Self::Research => (TeamRoleIcon::Research, TeamColor::Teal),
            Self::Product => (TeamRoleIcon::Product, TeamColor::Violet),
            Self::Architecture => (TeamRoleIcon::Architecture, TeamColor::Indigo),
            Self::UiDesign => (TeamRoleIcon::Design, TeamColor::Pink),
            Self::Coding => (TeamRoleIcon::Code, TeamColor::Blue),
            Self::CodeReview => (TeamRoleIcon::Review, TeamColor::Orange),
            Self::Testing => (TeamRoleIcon::Test, TeamColor::Green),
            Self::Debugging => (TeamRoleIcon::Debug, TeamColor::Red),
            Self::Acceptance => (TeamRoleIcon::Acceptance, TeamColor::Teal),
            Self::Operations => (TeamRoleIcon::Operations, TeamColor::Slate),
            Self::Docs => (TeamRoleIcon::Docs, TeamColor::Violet),
        };
        TeamRoleAvatar::Icon { icon, color }
    }
}

/// One of the built-in role pictures; the app draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRoleIcon {
    Lead,
    Research,
    Product,
    Architecture,
    Design,
    Code,
    Review,
    Test,
    Debug,
    Acceptance,
    Operations,
    Docs,
    Security,
    Performance,
    Data,
    Translate,
    Writing,
    Marketing,
}

/// The app's palette for role avatars; each has a light and a dark shade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamColor {
    Slate,
    Red,
    Orange,
    Amber,
    Green,
    Teal,
    Blue,
    Indigo,
    Violet,
    Pink,
}

/// How a member looks: a built-in icon on a color, a monogram, or a picture the person gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum TeamRoleAvatar {
    Icon {
        icon: TeamRoleIcon,
        color: TeamColor,
    },
    /// At most [`MAX_ROLE_MONOGRAM_CHARS`] characters, no control characters.
    Text { text: String, color: TeamColor },
    /// Set only by `crew.setMemberImage`; `crew.memberImage` fetches the picture once per
    /// version. Anything else takes it only unchanged.
    Image { version: String },
}

/// One worker: an account's Claude (Claude Code in its Linux), an account's Codex (OpenAI's, in
/// the same Linux) or an agent on this computer (`HostAgent::id`). On the wire
/// `{"account": "<uuid>"}`, `{"codex": "<uuid>"}` or `{"agent": "a7k2"}`. An account with both is
/// two workers, each with tasks and usage of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberRef {
    /// The account's Claude.
    Account(InstanceId),
    /// The account's Codex.
    Codex(InstanceId),
    Agent(String),
    /// A kind this build does not know: only read, so that one new worker fails no whole answer,
    /// and passed on as an object, as the others are.
    #[cfg_attr(feature = "ts", ts(skip))]
    #[serde(serialize_with = "nothing")]
    Unknown,
}

impl TeamMemberRef {
    /// How the store names it: `account:<uuid>`, `account:<uuid>#codex` or `agent:<id>` (as
    /// `crew_tasks.worker`).
    pub fn key(&self) -> String {
        match self {
            Self::Account(id) => format!("account:{id}"),
            Self::Codex(id) => format!("account:{id}#codex"),
            Self::Agent(id) => format!("agent:{id}"),
            Self::Unknown => "unknown".to_owned(),
        }
    }

    /// The account in whose Linux it works, whichever of the account's two it is; `None` for what
    /// runs on this computer itself.
    pub fn account(&self) -> Option<InstanceId> {
        match self {
            Self::Account(id) | Self::Codex(id) => Some(*id),
            Self::Agent(_) | Self::Unknown => None,
        }
    }

    /// The account's `provider`, as a worker.
    pub fn of(account: InstanceId, provider: Provider) -> Self {
        match provider {
            Provider::Claude => Self::Account(account),
            Provider::Codex => Self::Codex(account),
        }
    }

    /// Which of an account's two it is; `None` for what runs on this computer itself.
    pub fn provider(&self) -> Option<Provider> {
        match self {
            Self::Account(_) => Some(Provider::Claude),
            Self::Codex(_) => Some(Provider::Codex),
            Self::Agent(_) | Self::Unknown => None,
        }
    }
}

fn nothing<S: Serializer>(serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_unit()
}

impl<'de> Deserialize<'de> for TeamMemberRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(WorkerVisitor)
    }
}

struct WorkerVisitor;

impl<'de> Visitor<'de> for WorkerVisitor {
    type Value = TeamMemberRef;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a worker under its kind: account, codex or agent")
    }

    fn visit_str<E: de::Error>(self, kind: &str) -> Result<Self::Value, E> {
        match kind {
            "account" | "codex" | "agent" => {
                Err(E::invalid_type(de::Unexpected::UnitVariant, &self))
            }
            _ => Ok(TeamMemberRef::Unknown),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let Some(kind) = map.next_key::<String>()? else {
            return Err(de::Error::invalid_length(0, &self));
        };
        let worker = match kind.as_str() {
            "account" => TeamMemberRef::Account(map.next_value()?),
            "codex" => TeamMemberRef::Codex(map.next_value()?),
            "agent" => TeamMemberRef::Agent(map.next_value()?),
            _ => {
                map.next_value::<IgnoredAny>()?;
                TeamMemberRef::Unknown
            }
        };
        if map.next_key::<IgnoredAny>()?.is_some() {
            return Err(de::Error::invalid_length(2, &self));
        }
        Ok(worker)
    }
}

/// A worker and its name as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMemberName {
    #[serde(deserialize_with = "of_a_known_kind")]
    pub worker: TeamMemberRef,
    pub name: String,
}

/// Whatever holds a name is read by [`crate::lenient`], which leaves out what it cannot read.
fn of_a_known_kind<'de, D: Deserializer<'de>>(deserializer: D) -> Result<TeamMemberRef, D::Error> {
    match TeamMemberRef::deserialize(deserializer)? {
        TeamMemberRef::Unknown => Err(de::Error::custom("a worker of a kind not known here")),
        worker => Ok(worker),
    }
}

/// `crew.memberImage`: a member's picture, `null` when its avatar is not one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRoleImage {
    /// The version the member's `avatar` names once these bytes are current.
    pub version: String,
    /// A PNG as a `data:` URL.
    pub data_url: String,
}

impl std::fmt::Debug for TeamRoleImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TeamRoleImage")
            .field("version", &self.version)
            .field("encoded_bytes", &self.data_url.len())
            .finish()
    }
}

/// Who did something either may do: the person in the app, or 駕駛員 with its tools (who landed a
/// goal, who decided a lineup proposal).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamActor {
    /// The person, in the app or `cm`.
    #[default]
    User,
    /// The goal's 駕駛員, with its tools.
    Lead,
    /// A plugin, by its own calls (`docs/plugins.md`): neither the person nor 駕駛員. Which one
    /// is beside it, as a [`PluginActor`].
    Plugin,
}

impl TeamActor {
    pub fn is_user(&self) -> bool {
        *self == Self::User
    }
}

/// A plugin that did something in the crew, as the store named it when it did: it still reads
/// so once the plugin is renamed or removed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginActor {
    /// Its id in the store.
    pub id: String,
    /// The name its programs know it by.
    pub slug: String,
    /// Its name, from its signed manifest.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_a_letter_and_five_characters() {
        assert!(is_team_id("g7k2ab"));
        assert!(is_goal_id("o7k2ab"));
        assert!(is_role_id("coding") && is_role_id("r7k2ab"));
        for id in ["", "g", "g7k2a", "g7k2abc", "G7K2AB", "g7k2a/", "o7k2ab"] {
            assert!(!is_team_id(id), "{id}");
        }
        assert!(!is_role_id("../etc"));
    }

    #[test]
    fn a_worker_is_read_as_it_was_written() {
        let account = InstanceId::generate();
        for (worker, wire, key) in [
            (
                TeamMemberRef::Account(account),
                format!(r#"{{"account":"{account}"}}"#),
                format!("account:{account}"),
            ),
            (
                TeamMemberRef::Codex(account),
                format!(r#"{{"codex":"{account}"}}"#),
                format!("account:{account}#codex"),
            ),
            (
                TeamMemberRef::Agent("a7k2".to_owned()),
                r#"{"agent":"a7k2"}"#.to_owned(),
                "agent:a7k2".to_owned(),
            ),
        ] {
            assert_eq!(serde_json::to_string(&worker).unwrap(), wire);
            assert_eq!(
                serde_json::from_str::<TeamMemberRef>(&wire).unwrap(),
                worker
            );
            assert_eq!(worker.key(), key);
        }
    }

    #[test]
    fn an_accounts_two_are_one_linux() {
        let account = InstanceId::generate();
        for provider in Provider::ALL {
            let worker = TeamMemberRef::of(account, provider);
            assert_eq!(worker.account(), Some(account));
            assert_eq!(worker.provider(), Some(provider));
        }
        let agent = TeamMemberRef::Agent("a7k2".to_owned());
        assert_eq!((agent.account(), agent.provider()), (None, None));
    }

    /// A window of an earlier version reads what else a later daemon says, and its page is given
    /// an object for it.
    #[test]
    fn a_worker_of_a_later_version_fails_no_whole_answer() {
        #[derive(Debug, Deserialize)]
        struct Holder {
            worker: TeamMemberRef,
        }
        let read = |worker: &str| {
            serde_json::from_str::<Holder>(&format!(r#"{{"worker":{worker}}}"#))
                .map(|holder| holder.worker)
        };
        for later in [
            r#"{"robot":{"id":[1,2]}}"#,
            r#""robot""#,
            r#"{"unknown":null}"#,
        ] {
            let worker = read(later).unwrap();
            assert_eq!(worker, TeamMemberRef::Unknown, "{later}");
            assert_eq!(
                serde_json::to_string(&worker).unwrap(),
                r#"{"unknown":null}"#
            );
            // Where it is named besides, that is left out whole.
            let named = format!(r#"{{"worker":{later},"name":"Work"}}"#);
            assert!(
                serde_json::from_str::<TeamMemberName>(&named).is_err(),
                "{later}"
            );
        }
        for broken in [
            r#"{"account":"nobody"}"#,
            r#"{"codex":7}"#,
            r#"{"agent":null}"#,
            r#"{"agent":"a7k2","robot":1}"#,
            r#""account""#,
            "{}",
            "7",
            "null",
        ] {
            assert!(read(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn a_member_names_its_worker_one_way() {
        let worker: TeamMemberRef = serde_json::from_str(r#"{"agent":"a7k2"}"#).unwrap();
        assert_eq!(worker.key(), "agent:a7k2");
        assert!(
            serde_json::from_str::<TeamRoleAvatar>(
                r#"{"kind":"icon","icon":"code","color":"blue","x":1}"#
            )
            .is_err()
        );
    }
}
