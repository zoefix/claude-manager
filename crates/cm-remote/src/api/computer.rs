use cm_chat_proto::{ChatHello, ChatHelloReply, InstanceId};
use serde::{Deserialize, Serialize};

use super::capability::PhoneCapabilities;
use super::codex::CodexStanding;
use super::method::Method;

/// `computer.get`: the phone's side of the chat contract's hello. Unlike every other request it
/// is read leniently, so that any two versions can at least tell each other apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetComputer {
    pub chat: ChatHello,
    /// What of this contract beyond its first reading the phone takes, apart from the chat
    /// contract's capabilities in `chat`. Older phones leave it out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<PhoneFeature>,
}

/// A part of this contract a phone takes only when it says so in `computer.get`: until then the
/// computer sends it nothing of it, and refuses the requests that need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PhoneFeature {
    /// 協作 as the computer shows it since its second phone version (`docs/crew.md`, 手機): the
    /// new fields of goals, tasks, waits and members, the new values of what they say (such as
    /// [`CrewMergeResult::HandedIn`](super::CrewMergeResult)), and the `crew.watch` events
    /// `inbox`, `watch` and `job`. A phone without it gets each new value as the nearest it
    /// knows, and none of the new fields or events.
    Crew2,
    /// 協作 as the computer shows it since its third phone version (`remote.md`, 第三期契約):
    /// what the computer's own app added after `crew2` (new goals its 駕駛員 opened, the handover
    /// page, any of several files, the flow, the dashboard, the decisions, …). It includes
    /// `crew2`: asking for it asks for that too. A phone without it gets each value as a phone
    /// with `crew2` alone reads it ([`ForCrew2Phone`](super::ForCrew2Phone)).
    Crew3,
    /// 協作 as the computer shows it since its board (`docs/crew-board.md`): an inbox item of a
    /// board thread that waits for the person, and a task waiting for an answer on the board.
    /// It includes `crew3` and `crew2`: asking for it asks for those too. A phone without it
    /// reads such an item, and such a wait, as one of a kind it does not know (`Unknown`), so
    /// that its counts still match.
    Crew4,
    /// A conversation's terminal (`chatTerminal.*`), and the switch for it in
    /// [`ComputerInfo::capabilities`]: a phone without it is never told of that switch.
    ChatTerminal,
    /// The terminal follows the phone's width while the phone uses it (`chatTerminal.open`'s
    /// `size`, `chatTerminal.size` and `chatTerminal.release`, the wheel's keys and the `owner`
    /// event). Given only along with `chatTerminal`. A phone without it reads the terminal at
    /// the size the computer's pane gives it, as before.
    ChatTerminalFit,
    /// Accounts and conversations with OpenAI's Codex (`remote.md`, Codex): who an account has
    /// and how its Codex stands, `provider` when a conversation starts, the words of its cards
    /// by code, its members in 協作 and its name in notifications. It comes with no other and
    /// brings none. A phone without it is not told of an account that has Codex alone, and reads
    /// a conversation with Codex as one with Claude.
    Codex,
    /// One a newer phone or computer added.
    #[serde(other)]
    Unknown,
}

impl PhoneFeature {
    /// Every one this version knows.
    pub const ALL: &[PhoneFeature] = &[
        PhoneFeature::Crew2,
        PhoneFeature::Crew3,
        PhoneFeature::Crew4,
        PhoneFeature::ChatTerminal,
        PhoneFeature::ChatTerminalFit,
        PhoneFeature::Codex,
    ];

    /// What a computer that serves `served` gives a phone that asked for `asked`: those of
    /// both, in [`PhoneFeature::ALL`]'s order, never `Unknown`. Asking for `crew3` asks for
    /// `crew2` too, and `crew4` for both; each is given only along with those it includes;
    /// `chatTerminalFit` only along with `chatTerminal`.
    pub fn granted(asked: &[PhoneFeature], served: &[PhoneFeature]) -> Vec<PhoneFeature> {
        let is_asked = |feature: PhoneFeature| {
            let crew4 = asked.contains(&PhoneFeature::Crew4);
            asked.contains(&feature)
                || (feature == PhoneFeature::Crew3 && crew4)
                || (feature == PhoneFeature::Crew2
                    && (crew4 || asked.contains(&PhoneFeature::Crew3)))
        };
        let given: Vec<PhoneFeature> = Self::ALL
            .iter()
            .copied()
            .filter(|feature| is_asked(*feature) && served.contains(feature))
            .collect();
        let has_crew2 = given.contains(&PhoneFeature::Crew2);
        let has_crew3 = has_crew2 && given.contains(&PhoneFeature::Crew3);
        let has_terminal = given.contains(&PhoneFeature::ChatTerminal);
        given
            .into_iter()
            .filter(|feature| match feature {
                PhoneFeature::Crew3 => has_crew2,
                PhoneFeature::Crew4 => has_crew3,
                _ => true,
            })
            .filter(|feature| *feature != PhoneFeature::ChatTerminalFit || has_terminal)
            .collect()
    }
}

/// The computer as this phone sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerInfo {
    pub name: String,
    pub platform: ComputerPlatform,
    /// Claude Manager's version on the computer.
    pub app_version: String,
    /// The chat contract's versions, and what of it this phone is given.
    pub chat: ChatHelloReply,
    /// The methods the computer serves this phone, by name: a phone calls no other.
    #[serde(default)]
    pub methods: Vec<String>,
    /// The switches the person at the computer set for this phone.
    #[serde(default = "PhoneCapabilities::none")]
    pub capabilities: PhoneCapabilities,
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The features of `computer.get` this computer gives this phone: only those it asked for.
    /// Empty, and left out, for a phone that asked for none, and from an older computer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<PhoneFeature>,
}

impl ComputerInfo {
    pub fn serves(&self, method: Method) -> bool {
        self.methods.iter().any(|name| name == method.name())
    }

    pub fn has(&self, feature: PhoneFeature) -> bool {
        feature != PhoneFeature::Unknown && self.features.contains(&feature)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerPlatform {
    Mac,
    Windows,
    #[serde(other)]
    Unknown,
}

/// One account on the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: InstanceId,
    pub name: String,
    /// The account's colour, 0–7.
    pub color_index: u8,
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub state: AccountState,
    /// The member account lets it start.
    #[serde(default)]
    pub is_startable: bool,
    /// The version of the account's picture, to fetch with `account.avatar` when it is not the
    /// one the phone keeps. None when the account has none, and from an older computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// Why the computer cannot start a conversation of this account for a phone now. None when
    /// nothing stands in the way, and from an older computer; a computer of 0.1.56 or later
    /// always leaves it out, as every conversation there runs on the engine phones use.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::lenient::or_unknown"
    )]
    pub chat_start_blocked: Option<ChatStartBlock>,
    /// Whether it has Claude: an account has Claude, Codex or both. Left out where it does, and by
    /// an older computer.
    #[serde(
        default = "super::codex::has_it",
        skip_serializing_if = "super::codex::is_had"
    )]
    pub has_claude: bool,
    /// How its Codex stands. None when it has none, and from an older computer.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::lenient::or_unknown"
    )]
    pub codex: Option<CodexStanding>,
}

/// Why a phone cannot start a conversation on this computer now. The same word is the `what` of
/// [`ApiError::Unsupported`](super::ApiError::Unsupported) when `chat.start` is refused for it;
/// an older phone reads that as any other refusal. Conversations already running for phones go
/// on. Both words are kept for computers before 0.1.56; since then the conversation engine
/// phones use is the only one, and neither is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatStartBlock {
    /// The new conversation engine is off at the computer: its person turns it on there, in
    /// Settings › Phone or Settings › Advanced. No longer sent since 0.1.56.
    EngineOff,
    /// The server paused the new conversation engine for everyone for now. No longer sent
    /// since 0.1.56.
    EnginePaused,
    #[serde(other)]
    Unknown,
}

impl ChatStartBlock {
    pub fn code(self) -> &'static str {
        match self {
            Self::EngineOff => "engineOff",
            Self::EnginePaused => "enginePaused",
            Self::Unknown => "unknown",
        }
    }

    /// What a refusal of `chat.start` or `chat.command` says stood in the way, if it was this.
    pub fn of_error(error: &super::ApiError) -> Option<Self> {
        match error {
            super::ApiError::Unsupported { what } => match what.as_str() {
                "engineOff" => Some(Self::EngineOff),
                "enginePaused" => Some(Self::EnginePaused),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Where the account's Linux environment stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AccountState {
    Stopped,
    Starting {
        /// Of the whole start, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        percent: Option<u8>,
    },
    Running,
    Stopping,
    /// The last start failed and the account can be started again; `code` is the computer's,
    /// for the phone to word.
    Failed {
        #[serde(default)]
        code: String,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

impl AccountState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// `computer.watch`: follow the accounts, the open conversations' entries and the name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchComputer {}

/// `account.start`: start the account's Linux environment. The answer is the account as it
/// then stands; its progress follows as `accountChanged` on the computer's stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartAccount {
    pub account: InstanceId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crew4_comes_only_with_crew3_and_brings_both_along() {
        let all = PhoneFeature::ALL;
        assert_eq!(
            PhoneFeature::granted(&[PhoneFeature::Crew4], all),
            [
                PhoneFeature::Crew2,
                PhoneFeature::Crew3,
                PhoneFeature::Crew4
            ]
        );
        let without_crew3 = [PhoneFeature::Crew2, PhoneFeature::Crew4];
        assert_eq!(
            PhoneFeature::granted(&[PhoneFeature::Crew4], &without_crew3),
            [PhoneFeature::Crew2]
        );
        assert_eq!(
            PhoneFeature::granted(&[PhoneFeature::Crew3], all),
            [PhoneFeature::Crew2, PhoneFeature::Crew3]
        );
    }
}
