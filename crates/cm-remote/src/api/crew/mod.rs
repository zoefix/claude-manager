//! 協作 on a phone (`docs/crew.md`, `docs/daemon-chat/remote.md`): the computer's projects,
//! goals, tasks and members as a phone reads them, and what it may ask of them. Every type here
//! is this contract's own, made field by field from the computer's, so that what it never says
//! is decided in one place: no path of the computer (a folder is an id and words to show, a
//! worktree a name and an id), no address of an account. Words a member wrote are data, cut to
//! fit. What runs on the computer (a hand-in, a member's or a job's command, an agent's program)
//! is shown verbatim, each hidden character named ([`mark_hidden`]), and set only there.
//!
//! 駕駛員's and an account member's conversations are read with the chat methods; speaking to them
//! goes through `crew.sendGoal` and `crew.send`.
//!
//! What the computer's second phone version added is marked `crew2`: it goes only to a phone
//! that asked for [`PhoneFeature::Crew2`](crate::api::PhoneFeature); [`ForOlderPhone`] makes
//! the rest of what any other phone reads as it was. What its third version added is marked
//! `crew3` likewise: [`ForCrew2Phone`] makes what a phone with `crew2` alone reads as it read it
//! before, and the computer applies both, that one first. What its fourth version added, the
//! board ([`board`]), is marked `crew4`: the computer leaves it out for a phone without it.

mod agents;
mod board;
mod checks;
mod checks3;
mod checks4;
mod command;
mod crew3;
mod dashboard;
mod decisions;
mod diff;
mod digest;
mod flow;
mod goal;
mod handbook;
mod handin;
mod handover;
mod images;
mod inbox;
mod jobs;
mod older;
mod overview;
mod project;
mod refusal;
mod review;
mod runs;
mod steer;
mod strict;
mod task;
mod task_act;
mod task_notes;
mod transcript;
mod validate;
mod verify;
mod waits;
mod words;
mod words3;
mod worker;
mod worktrees;

pub(crate) use validate::{goal as check_goal, task as check_task};

pub use agents::*;
pub use board::*;
pub use command::{CrewCommandText, mark_hidden};
pub use crew3::ForCrew2Phone;
pub use dashboard::*;
pub use decisions::*;
pub use diff::*;
pub use digest::*;
pub use flow::*;
pub use goal::*;
pub use handbook::*;
pub use handin::*;
pub use handover::*;
pub use images::*;
pub use inbox::*;
pub use jobs::*;
pub use older::ForOlderPhone;
pub use overview::*;
pub use project::*;
pub use refusal::CrewRefusal;
pub use review::*;
pub use runs::CrewRunsWith;
pub use steer::*;
pub use task::*;
pub use task_act::*;
pub use task_notes::*;
pub use transcript::*;
pub use verify::*;
pub use waits::*;
pub use words::{
    CrewActivityKind, CrewActor, CrewClosedHow, CrewColor, CrewDelivery, CrewDeliveryState,
    CrewGoalDelayReason, CrewGoalNeed, CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy,
    CrewHandoverCause, CrewHistoryKind, CrewIcon, CrewLandingProblem, CrewLandingState,
    CrewLineupState, CrewMergeResult, CrewNext, CrewOutcome, CrewOutputStream, CrewProblem,
    CrewQuestionTo, CrewQuotaSource, CrewQuotaWindow, CrewShortage, CrewSpeaker, CrewStopReason,
    CrewTaskState, CrewTextOf, CrewTodoStatus, CrewTranscriptSpeaker, CrewWaitReason,
    CrewWorkerKind, CrewWorkerState, CrewWorkspace,
};
pub use words3::{
    CrewBranchState, CrewDashboardProblemKind, CrewDashboardStatus, CrewDueStage, CrewFlowStep,
    CrewMetricBetter, CrewMetricFault, CrewTaskResult, CrewUrgency,
};
pub use worker::*;
pub use worktrees::*;
