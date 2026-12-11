//! All of 協作 at a glance (`crew.overview`), followed with `crew.watch`; the lineups 駕駛員
//! proposes, and the pause of everything.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::board::CrewBoardChange;
use super::goal::CrewGoal;
use super::project::{CrewMemberDraft, CrewProject, NewCrewMember};
use super::task::CrewTask;
use super::words::{CrewActor, CrewLineupState};
use super::worker::{CrewWorker, CrewWorkerRef};
use crate::api::lenient::or_unknown;

/// `crew.overview`: every project with its cards, how every worker stands, every goal that is
/// not archived, the tasks that need the person, the lineups that wait for them, and whether all
/// is paused. It comes in as many pages as it needs, as it was when the first was asked for; a
/// page's `next` is good until another first page is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewOverview {
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// One page: what each list holds is added to what the pages before held. Whatever changes while
/// its pages are read comes on the stream after them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewOverview {
    #[serde(default)]
    pub pause: CrewPause,
    /// In the order they were made.
    #[serde(default)]
    pub projects: Vec<CrewProject>,
    #[serde(default)]
    pub workers: Vec<CrewWorker>,
    /// Newest first, project by project; at most
    /// [`MAX_OVERVIEW_GOALS`](crate::api::limits::MAX_OVERVIEW_GOALS) of each (`crew.goals` has
    /// the rest).
    #[serde(default)]
    pub goals: Vec<CrewGoal>,
    /// Those whose `next` is `you`.
    #[serde(default)]
    pub tasks: Vec<CrewTask>,
    /// Those `pending`.
    #[serde(default)]
    pub lineups: Vec<CrewLineup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.watch`: follow 協作. Each event holds the whole of what changed, at most one a second
/// of each thing. The computer holds events back while the phone does not keep up and then
/// sends each thing as it is, so none is lost. Asking again, as after a gap, keeps the
/// subscription: then read the overview again. It holds while the computer's crew cannot be read,
/// as just after its daemon started, when the overview is refused: `reload` comes once it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchCrew {}

/// `crew.unwatch`: the phone no longer shows 協作.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnwatchCrew {}

/// Events of the stream `crew.watch` opens.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CrewChange {
    Project {
        project: Box<CrewProject>,
    },
    /// With its goals, tasks and lineups.
    ProjectRemoved {
        project: String,
    },
    Goal {
        goal: Box<CrewGoal>,
    },
    GoalRemoved {
        goal: String,
    },
    /// A task changed, whoever's move it is; a closed one too.
    Task {
        task: Box<CrewTask>,
    },
    /// A worker, added or changed.
    Worker {
        worker: Box<CrewWorker>,
    },
    WorkerRemoved {
        #[serde(default, deserialize_with = "or_unknown")]
        worker: CrewWorkerRef,
    },
    Lineup {
        lineup: Box<CrewLineup>,
    },
    Pause {
        pause: CrewPause,
    },
    /// A project's handbook changed: `crew.handbook` has it.
    Handbook {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<Timestamp>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<CrewActor>,
    },
    /// `crew2`: what waits for the person in a project changed: read `crew.inbox` again.
    Inbox {
        project: String,
    },
    /// `crew2`: a project's outside conditions changed: read `crew.watches` again.
    Watch {
        project: String,
    },
    /// `crew2`: a project's background jobs changed: read `crew.jobs` again.
    Job {
        project: String,
    },
    /// `crew4`: a thread of a goal's board changed, or only its budget.
    Board {
        board: Box<CrewBoardChange>,
    },
    /// Too much changed to say: read the overview again.
    Reload,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Whether all of 協作 is paused (`crew.pauseAll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewPause {
    #[serde(default)]
    pub is_paused: bool,
    /// When the person paused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// Tasks it paused, pausing or paused now.
    #[serde(default)]
    pub held: u32,
    /// Tasks that wait only because of it.
    #[serde(default)]
    pub waiting: u32,
}

/// `crew.pauseAll`: nothing starts or merges, and working tasks stop after their tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseCrew {}

/// `crew.resumeAll`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeCrew {}

/// One lineup 駕駛員 proposed for a goal: member cards the project needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewLineup {
    pub id: String,
    pub project: String,
    pub goal: String,
    /// One or two sentences, in the person's language.
    #[serde(default)]
    pub intro: String,
    #[serde(default)]
    pub cards: Vec<CrewLineupCard>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewLineupState,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<CrewActor>,
    /// What was applied, as edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<Vec<CrewMemberDraft>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewLineupCard {
    #[serde(default)]
    pub member: CrewMemberDraft,
    /// The account's or agent's own name.
    #[serde(default)]
    pub worker_name: String,
    /// Why the goal needs it, one sentence.
    #[serde(default)]
    pub reason: String,
    /// A card of this name is in the project already; applying changes it to this.
    #[serde(default)]
    pub exists: bool,
}

/// `crew.lineups`: a project's latest lineups, newest first, as many as fit (at most
/// [`MAX_CREW_LINEUPS`](crate::api::limits::MAX_CREW_LINEUPS)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewLineupsQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewLineups {
    #[serde(default)]
    pub lineups: Vec<CrewLineup>,
}

/// `crew.applyLineup`: as `members` says (as proposed without it). A card whose name the project
/// has is changed, others are added; none is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyCrewLineup {
    pub lineup: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<NewCrewMember>>,
}

/// `crew.dismissLineup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DismissCrewLineup {
    pub lineup: String,
}
