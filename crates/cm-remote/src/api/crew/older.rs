//! What a phone that did not ask for [`PhoneFeature::Crew2`](crate::api::PhoneFeature) is sent:
//! everything of 協作 as the computer said it before its second phone version, byte for byte.
//! The computer builds each answer and event whole, then calls [`ForOlderPhone::for_older_phone`]
//! on it for such a phone: each field marked `crew2` goes, and each word marked `crew2` becomes
//! the nearest one an older phone knows, as the computer chose before. The `crew.watch` events
//! [`CrewChange::is_crew2_only`] names it does not send at all.

use super::goal::{CrewGoal, CrewGoalPage};
use super::overview::{CrewChange, CrewOverview};
use super::project::{CrewMember, CrewProject};
use super::refusal::CrewRefusal;
use super::task::{CrewTask, CrewTaskDetail, CrewTaskPage};
use super::task_act::{CrewMerge, CrewMerges, CrewSent};
use super::task_notes::CrewTaskNotes;
use super::words::{
    CrewGoalWaitReason, CrewHandoverCause, CrewHistoryKind, CrewMergeResult, CrewProblem,
    CrewWaitReason,
};
use super::worker::{CrewStanding, CrewWorker};
use crate::api::error::{ApiError, Missing};

/// A value of 協作 as a phone without `crew2` is sent it.
pub trait ForOlderPhone {
    /// Takes out what is `crew2`'s, and makes each `crew2` word the nearest older one.
    fn for_older_phone(&mut self);
}

impl CrewProblem {
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::OrgSettings => Self::CannotStart,
            word => word,
        }
    }
}

impl CrewGoalWaitReason {
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::Chats => Self::SeatsFull,
            word => word,
        }
    }
}

impl CrewHandoverCause {
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::RecordTooLarge => Self::Unavailable,
            Self::StartedAnew => Self::Unknown,
            word => word,
        }
    }
}

impl CrewWaitReason {
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::Quota => Self::Resting,
            Self::Chats => Self::Seat,
            Self::Condition => Self::Unknown,
            Self::HandIn => Self::Dependency,
            word => word,
        }
    }
}

impl CrewHistoryKind {
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::Forked | Self::HandedIn | Self::Returned | Self::Waits => Self::Note,
            Self::Approved | Self::Denied => Self::Answered,
            Self::Woke => Self::Resumed,
            Self::SentBack => Self::Messaged,
            word => word,
        }
    }
}

impl CrewMergeResult {
    /// A merge the project's queue took went: `isHandedIn` and the reason say so to a phone
    /// that knows only that (0.1.58).
    pub fn for_older_phone(self) -> Self {
        match self {
            Self::HandedIn => Self::Merged,
            word => word,
        }
    }
}

impl CrewRefusal {
    /// Whether only a phone with `crew2` is told this reason; another hears what the computer
    /// said before it had one ([`ForOlderPhone`] for [`ApiError`]).
    pub fn is_crew2(self) -> bool {
        matches!(
            self,
            Self::HandedIn | Self::NoHandIn | Self::Ended | Self::Active
        )
    }
}

impl CrewChange {
    /// An event only a phone with `crew2` is sent.
    pub fn is_crew2_only(&self) -> bool {
        matches!(
            self,
            Self::Inbox { .. } | Self::Watch { .. } | Self::Job { .. } | Self::Board { .. }
        )
    }
}

impl ForOlderPhone for CrewTask {
    fn for_older_phone(&mut self) {
        self.notes = CrewTaskNotes::default();
        if let Some(wait) = &mut self.wait {
            wait.reason = wait.reason.for_older_phone();
            wait.actual_reason = None;
            wait.position = None;
            wait.queue = None;
            wait.holders.clear();
            wait.eta = None;
            wait.condition = None;
            wait.watch = None;
        }
        if let Some(question) = &mut self.question {
            question.kind = None;
            question.command = None;
        }
        if let Some(stop) = &mut self.stop {
            stop.cause = None;
        }
        if let Some(closed) = &mut self.closed {
            closed.keeps_worktree = false;
        }
    }
}

impl ForOlderPhone for CrewTaskDetail {
    fn for_older_phone(&mut self) {
        self.task.for_older_phone();
        for entry in &mut self.history {
            entry.what = entry.what.for_older_phone();
        }
        self.report_card = None;
        self.watches.clear();
    }
}

impl ForOlderPhone for CrewGoal {
    fn for_older_phone(&mut self) {
        if let Some(waiting) = &mut self.waiting {
            waiting.reason = waiting.reason.for_older_phone();
        }
        if let Some(delay) = &mut self.delay {
            delay.cause = delay.cause.map(CrewHandoverCause::for_older_phone);
            delay.actual_cause = None;
        }
        for change in &mut self.lead_changes {
            change.cause = change.cause.map(CrewHandoverCause::for_older_phone);
            change.actual_cause = None;
        }
        self.asks.clear();
        self.card_since = None;
        self.record = None;
    }
}

impl ForOlderPhone for CrewMember {
    fn for_older_phone(&mut self) {
        self.spec_template.clear();
        self.handbook_sections.clear();
    }
}

impl ForOlderPhone for CrewProject {
    fn for_older_phone(&mut self) {
        self.workflow = None;
        self.members
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
    }
}

impl ForOlderPhone for CrewStanding {
    fn for_older_phone(&mut self) {
        self.problem = self.problem.map(CrewProblem::for_older_phone);
        self.holds_new_starts = false;
    }
}

impl ForOlderPhone for CrewWorker {
    fn for_older_phone(&mut self) {
        self.standing.for_older_phone();
        if let Some(desktop) = &mut self.desktop {
            desktop.for_older_phone();
        }
    }
}

impl ForOlderPhone for CrewMerge {
    fn for_older_phone(&mut self) {
        self.task.for_older_phone();
        self.result = self.result.for_older_phone();
    }
}

impl ForOlderPhone for CrewMerges {
    fn for_older_phone(&mut self) {
        self.merges
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
    }
}

impl ForOlderPhone for CrewSent {
    fn for_older_phone(&mut self) {
        self.task.for_older_phone();
    }
}

impl ForOlderPhone for CrewTaskPage {
    fn for_older_phone(&mut self) {
        self.tasks
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
    }
}

impl ForOlderPhone for CrewGoalPage {
    fn for_older_phone(&mut self) {
        self.goals
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
    }
}

impl ForOlderPhone for CrewOverview {
    fn for_older_phone(&mut self) {
        self.projects
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
        self.workers
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
        self.goals
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
        self.tasks
            .iter_mut()
            .for_each(ForOlderPhone::for_older_phone);
    }
}

/// [`CrewChange::is_crew2_only`] events stay as they are: they are not sent at all.
impl ForOlderPhone for CrewChange {
    fn for_older_phone(&mut self) {
        match self {
            Self::Project { project } => project.for_older_phone(),
            Self::Goal { goal } => goal.for_older_phone(),
            Self::Task { task } => task.for_older_phone(),
            Self::Worker { worker } => worker.for_older_phone(),
            Self::ProjectRemoved { .. }
            | Self::GoalRemoved { .. }
            | Self::WorkerRemoved { .. }
            | Self::Lineup { .. }
            | Self::Pause { .. }
            | Self::Handbook { .. }
            | Self::Inbox { .. }
            | Self::Watch { .. }
            | Self::Job { .. }
            | Self::Board { .. }
            | Self::Reload
            | Self::Unknown => {}
        }
    }
}

/// Of the methods older phones call, only refusals: a `crew2` reason becomes what the computer
/// said before it had the word, and a missing kind they cannot know `unknown`.
impl ForOlderPhone for ApiError {
    fn for_older_phone(&mut self) {
        match self {
            Self::Crew { reason, field, .. } if reason.is_crew2() => {
                *self = if *reason == CrewRefusal::Ended {
                    Self::NotFound {
                        what: Missing::Conversation,
                    }
                } else {
                    Self::Invalid {
                        field: field.take().unwrap_or_else(|| "request".to_owned()),
                    }
                };
            }
            Self::NotFound { what } => {
                if matches!(
                    what,
                    Missing::Ask
                        | Missing::Watch
                        | Missing::Job
                        | Missing::Worktree
                        | Missing::Agent
                        | Missing::File
                ) {
                    *what = Missing::Unknown;
                }
            }
            _ => {}
        }
    }
}
