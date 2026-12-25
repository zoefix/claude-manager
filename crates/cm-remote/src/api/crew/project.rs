//! Projects with their member cards, and what changes them. A folder is named by the computer's
//! own id alone, as in `folder.list`: no request carries a path.

use cm_chat_proto::{EngineId, InstanceId, Provider, Timestamp};
use serde::{Deserialize, Serialize};

use super::handin::CrewWorkflow;
use super::words::{CrewColor, CrewIcon};
use super::worker::CrewWorkerRef;
use crate::api::lenient::or_unknown;

/// A folder of the computer. The phone names it back by `id` alone: never by a path.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFolder {
    /// 1–64 of `[A-Za-z0-9_-]`, the computer's own name for it.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Where it is, to show: `~/Developer`.
    #[serde(default)]
    pub location: String,
}

/// One project, whole: what every change of it answers, and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewProject {
    pub id: String,
    /// The person's own name for it; without one it is called after its first folder, else after
    /// `from_account`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The account whose old 協作 it came from, and that account's name while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_account: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_account_name: Option<String>,
    /// Goals start in the first.
    #[serde(default)]
    pub folders: Vec<CrewFolder>,
    /// In the person's order, leads first.
    #[serde(default)]
    pub members: Vec<CrewMember>,
    #[serde(default)]
    pub capacities: Vec<CrewCapacity>,
    /// 合併前問我: 駕駛員 asks before it lands a goal on the work branch.
    #[serde(default)]
    pub ask_before_landing: bool,
    /// When 駕駛員 last changed the handbook, until the person writes it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handbook_changed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// `crew2`: what of it runs on the computer, shown only, and how its worktrees are kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<Box<CrewWorkflow>>,
    /// `crew3`: 駕駛員可以開新目標, its leads may open goals of their own (the computer's default
    /// is on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads_open_goals: Option<bool>,
    /// `crew3`: its leads open none while this many of its goals are open, 1 to
    /// [`MAX_CREW_OPEN_GOALS`](crate::api::limits::MAX_CREW_OPEN_GOALS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_open_goals: Option<u32>,
    /// `crew3`: watches each goal's 駕駛員 keeps pending at once,
    /// [`MIN_CREW_LEAD_WATCHES`](crate::api::limits::MIN_CREW_LEAD_WATCHES) to
    /// [`MAX_CREW_LEAD_WATCHES`](crate::api::limits::MAX_CREW_LEAD_WATCHES); members' waits do
    /// not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_watches: Option<u32>,
    /// `crew3`: folders its members may read without asking and never change, at most
    /// [`MAX_CREW_READ_FOLDERS`](crate::api::limits::MAX_CREW_READ_FOLDERS); set only at the
    /// computer, as each is a path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_folders: Vec<CrewFolder>,
}

/// One member card: a duty and who does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMember {
    pub id: String,
    /// The duty, such as 前端; unique in the project regardless of case.
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub avatar: CrewAvatar,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    /// The account's or agent's own name.
    #[serde(default)]
    pub worker_name: String,
    #[serde(default)]
    pub is_lead: bool,
    /// `None`: the worker's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Tasks (for a lead: goals) at once.
    #[serde(default)]
    pub seats: u32,
    /// What 駕駛員 should know about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// An account: whose sign-in it works with; `None` follows the account's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
    /// The person holds it: it starts nothing.
    #[serde(default)]
    pub is_held: bool,
    /// `crew2`: the parts a task's spec for it should have, as `##` titles; empty: the usual
    /// ones (「任務說明範本」).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_template: Vec<String>,
    /// `crew2`: `##` sections of the handbook that go with its tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handbook_sections: Vec<String>,
}

/// How a member looks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CrewAvatar {
    Icon {
        #[serde(default, deserialize_with = "or_unknown")]
        icon: CrewIcon,
        #[serde(default, deserialize_with = "or_unknown")]
        color: CrewColor,
    },
    /// One or two characters.
    Text {
        #[serde(default)]
        text: String,
        #[serde(default, deserialize_with = "or_unknown")]
        color: CrewColor,
    },
    /// A picture: `crew.memberImage` fetches it once per version.
    Image {
        #[serde(default)]
        version: String,
    },
    /// A kind a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

impl CrewAvatar {
    /// Whether this version knows all of it.
    pub(crate) fn is_known(&self) -> bool {
        match self {
            Self::Icon { icon, color } => {
                *icon != CrewIcon::Unknown && *color != CrewColor::Unknown
            }
            Self::Text { color, .. } => *color != CrewColor::Unknown,
            Self::Image { .. } => true,
            Self::Unknown => false,
        }
    }
}

/// How many tasks that need one scarce thing run at once (「建置 3」).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCapacity {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub limit: u32,
}

/// A [`CrewCapacity`] as a phone writes it, read strictly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewCapacity {
    pub name: String,
    pub limit: u32,
}

/// A member card as a lineup says it. A phone writes one as [`NewCrewMember`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMemberDraft {
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    /// Absent: an icon that fits the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<CrewAvatar>,
    #[serde(default)]
    pub is_lead: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Absent: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
    /// `crew4`: whether it verifies others' work; absent, what the card has (a new card: no).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_verifier: Option<bool>,
}

/// A member card as a phone writes it, read strictly. Build it from a [`CrewMemberDraft`] with
/// `from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewMember {
    pub name: String,
    #[serde(deserialize_with = "super::strict::worker")]
    pub worker: CrewWorkerRef,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::strict::avatar"
    )]
    pub avatar: Option<CrewAvatar>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_lead: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::words::known_if_given"
    )]
    pub engine: Option<EngineId>,
    /// Absent: what the card had (a new card: the usual ones); empty: the usual ones. Sent only
    /// to a computer that serves `crew.inbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_template: Option<Vec<String>>,
    /// Absent: what the card had. As `spec_template`, only to a computer that serves
    /// `crew.inbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handbook_sections: Option<Vec<String>>,
    /// `crew4`: whether it verifies others' work; absent, what the card had (a new card: no).
    /// The computer leaves it aside from a session without `crew4`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_verifier: Option<bool>,
}

impl From<CrewMemberDraft> for NewCrewMember {
    fn from(draft: CrewMemberDraft) -> Self {
        Self {
            name: draft.name,
            worker: draft.worker,
            avatar: draft.avatar.filter(CrewAvatar::is_known),
            is_lead: draft.is_lead,
            model: draft.model,
            effort: draft.effort,
            tier: draft.tier,
            seats: draft.seats,
            note: draft.note,
            engine: draft.engine.filter(|engine| *engine != EngineId::Unknown),
            spec_template: None,
            handbook_sections: None,
            is_verifier: draft.is_verifier,
        }
    }
}

/// `crew.folders`: the folders a project may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCrewFolders {}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFolders {
    /// At most [`MAX_FOLDERS`](crate::api::limits::MAX_FOLDERS).
    #[serde(default)]
    pub folders: Vec<CrewFolder>,
}

/// `crew.createProject`. The same `key` again answers as the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCrewProject {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// [`CrewFolder::id`]s from `crew.folders`.
    pub folders: Vec<String>,
    /// The account of the first lead card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<InstanceId>,
    /// `codex`: which of that account's two leads. Absent: its Claude, or its Codex where it has
    /// no Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_provider: Option<Provider>,
}

/// `crew.updateProject`: what is given replaces what the project had; an empty `name` clears it.
/// What runs on the computer (the hand-in, status, members', machine and dashboard commands) and
/// the folders members may read are set only there: a request that names one is refused. The
/// fields marked `crew2` go only to a computer that serves `crew.inbox`, those marked `crew3`
/// only to one that gave `crew3`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewProject {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// [`CrewFolder::id`]s, from `crew.folders` or the project's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacities: Option<Vec<NewCrewCapacity>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_before_landing: Option<bool>,
    /// `crew2`: worktrees stay after a confirmed merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_merged_worktrees: Option<bool>,
    /// `crew2`: worktrees made ahead for tasks to come, 0–3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spare_worktrees: Option<u32>,
    /// `crew3`: as [`CrewProject::leads_open_goals`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads_open_goals: Option<bool>,
    /// `crew3`: as [`CrewProject::max_open_goals`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_open_goals: Option<u32>,
    /// `crew3`: as [`CrewProject::max_watches`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_watches: Option<u32>,
}

/// `crew.deleteProject`: its goals, tasks and lineups go; folders and branches stay. The phone
/// asks the person first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteCrewProject {
    pub project: String,
}

/// `crew.addMember`. The same `key` again answers as the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddCrewMember {
    pub key: String,
    pub project: String,
    pub member: NewCrewMember,
}

/// `crew.updateMember`: the card as `member` says, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewMember {
    pub project: String,
    pub id: String,
    pub member: NewCrewMember,
}

/// `crew.removeMember`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveCrewMember {
    pub project: String,
    pub member: String,
}

/// `crew.moveMember`: a card goes before `before`, or last; leads stay ahead of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewMember {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// `crew.holdMember`. Holding needs the switch to send; letting it go on, full access too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldCrewMember {
    pub project: String,
    pub member: String,
    pub is_held: bool,
}

/// `crew.giveFolder`: lets an account that is a member of the project change the whole shared
/// folder around the project's ([`CrewWiderFolder`](super::CrewWiderFolder)), as the phone
/// showed the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GiveCrewFolder {
    pub project: String,
    /// [`CrewFolder::id`] of the wider folder.
    pub folder: String,
    pub account: InstanceId,
}
