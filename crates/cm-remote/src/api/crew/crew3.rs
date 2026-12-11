//! What a phone that asked for [`PhoneFeature::Crew2`](crate::api::PhoneFeature) but not
//! `Crew3` is sent: everything of 協作 as the computer said it to such a phone before its third
//! phone version, byte for byte. The computer builds each answer and event whole, as for a phone
//! with `crew3`, and calls [`ForCrew2Phone::for_crew2_phone`] on it for any other phone, then
//! [`ForOlderPhone::for_older_phone`](super::ForOlderPhone) for one without `crew2`: each field
//! marked `crew3` goes, and each word marked `crew3` becomes the one the computer sent before.

use super::digest::CrewDigest;
use super::goal::{CrewCounts, CrewGoal, CrewGoalPage};
use super::inbox::{CrewAsk, CrewAskKind, CrewInbox, CrewInboxItem, CrewInboxKind};
use super::jobs::{CrewJob, CrewJobs, CrewMachines};
use super::overview::{CrewChange, CrewOverview};
use super::project::CrewProject;
use super::task::{CrewQuestion, CrewTask, CrewTaskDetail, CrewTaskPage};
use super::task_act::{CrewMerge, CrewMerges, CrewSent};
use super::waits::{CrewCondition, CrewWatch, CrewWatches};
use super::words::CrewHandoverCause;
use super::worker::{CrewQuota, CrewStanding, CrewWorker};
use crate::api::limits::CREW_PATH_BYTES;

/// A value of 協作 as a phone with `crew2` alone is sent it.
pub trait ForCrew2Phone {
    /// Takes out what is `crew3`'s, and makes each `crew3` word the one sent before.
    fn for_crew2_phone(&mut self);
}

impl CrewHandoverCause {
    pub fn for_crew2_phone(self) -> Self {
        match self {
            Self::NearlyFull => Self::Unknown,
            word => word,
        }
    }
}

impl CrewAskKind {
    pub fn for_crew2_phone(self) -> Self {
        match self {
            Self::NewGoal => Self::Unknown,
            word => word,
        }
    }
}

impl CrewInboxKind {
    pub fn for_crew2_phone(self) -> Self {
        match self {
            Self::NewGoal | Self::Thread => Self::Unknown,
            word => word,
        }
    }

    /// A phone given `crew3` but not `crew4` knows no board thread: it reads one as a kind it
    /// does not know.
    pub fn for_crew3_phone(self) -> Self {
        match self {
            Self::Thread => Self::Unknown,
            word => word,
        }
    }
}

/// Several files read as one, named together and cut as one path is.
impl ForCrew2Phone for CrewCondition {
    fn for_crew2_phone(&mut self) {
        match self {
            Self::Files { paths } => {
                let joined = paths.join(", ");
                *self = Self::File {
                    path: cm_chat_proto::limits::cut_bytes(&joined, CREW_PATH_BYTES).to_owned(),
                };
            }
            Self::Answer { .. } => *self = Self::Unknown,
            _ => {}
        }
    }
}

impl ForCrew2Phone for CrewWatch {
    fn for_crew2_phone(&mut self) {
        self.condition.for_crew2_phone();
    }
}

impl ForCrew2Phone for CrewWatches {
    fn for_crew2_phone(&mut self) {
        self.watches
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewAsk {
    fn for_crew2_phone(&mut self) {
        self.kind = self.kind.for_crew2_phone();
        self.urgency = None;
        self.due = None;
        self.reminded = None;
    }
}

impl ForCrew2Phone for CrewInboxItem {
    fn for_crew2_phone(&mut self) {
        self.kind = self.kind.for_crew2_phone();
        self.urgency = None;
        self.due = None;
        self.summary = None;
        self.passed_on = None;
    }
}

impl ForCrew2Phone for CrewInbox {
    fn for_crew2_phone(&mut self) {
        self.items
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewQuestion {
    fn for_crew2_phone(&mut self) {
        self.summary = None;
        self.passed_on = None;
    }
}

impl ForCrew2Phone for CrewTask {
    fn for_crew2_phone(&mut self) {
        self.result = None;
        self.board = None;
        self.verification = None;
        if let Some(question) = &mut self.question {
            question.for_crew2_phone();
        }
        if let Some(closed) = &mut self.closed {
            closed.landed_at = None;
        }
        if let Some(condition) = self.wait.as_mut().and_then(|wait| wait.condition.as_mut()) {
            condition.for_crew2_phone();
        }
    }
}

impl ForCrew2Phone for CrewTaskDetail {
    fn for_crew2_phone(&mut self) {
        self.task.for_crew2_phone();
        self.watches
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewTaskPage {
    fn for_crew2_phone(&mut self) {
        self.tasks
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewCounts {
    fn for_crew2_phone(&mut self) {
        self.landed = None;
        self.unlanded = None;
        self.unmerged = None;
    }
}

impl ForCrew2Phone for CrewGoal {
    fn for_crew2_phone(&mut self) {
        if let Some(delay) = &mut self.delay {
            delay.actual_cause = delay.actual_cause.map(CrewHandoverCause::for_crew2_phone);
        }
        for change in &mut self.lead_changes {
            change.actual_cause = change.actual_cause.map(CrewHandoverCause::for_crew2_phone);
        }
        self.asks
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
        self.counts.for_crew2_phone();
    }
}

impl ForCrew2Phone for CrewGoalPage {
    fn for_crew2_phone(&mut self) {
        self.goals
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewProject {
    fn for_crew2_phone(&mut self) {
        self.leads_open_goals = None;
        self.max_open_goals = None;
        self.read_folders.clear();
        if let Some(workflow) = &mut self.workflow {
            workflow.dashboard = None;
        }
    }
}

impl ForCrew2Phone for CrewQuota {
    fn for_crew2_phone(&mut self) {
        self.runs_out_at = None;
    }
}

impl ForCrew2Phone for CrewStanding {
    fn for_crew2_phone(&mut self) {
        self.windows
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewWorker {
    fn for_crew2_phone(&mut self) {
        self.standing.for_crew2_phone();
        if let Some(desktop) = &mut self.desktop {
            desktop.for_crew2_phone();
        }
        self.family_rests.clear();
    }
}

impl ForCrew2Phone for CrewJob {
    fn for_crew2_phone(&mut self) {
        self.pid = None;
    }
}

impl ForCrew2Phone for CrewJobs {
    fn for_crew2_phone(&mut self) {
        self.jobs
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewMachines {
    fn for_crew2_phone(&mut self) {
        self.chats = None;
        self.disks.clear();
        for machine in &mut self.machines {
            machine.disks.clear();
        }
    }
}

impl ForCrew2Phone for CrewDigest {
    fn for_crew2_phone(&mut self) {
        self.boss
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
        for quota in &mut self.quota {
            quota
                .windows
                .iter_mut()
                .for_each(ForCrew2Phone::for_crew2_phone);
        }
    }
}

impl ForCrew2Phone for CrewMerge {
    fn for_crew2_phone(&mut self) {
        self.task.for_crew2_phone();
    }
}

impl ForCrew2Phone for CrewMerges {
    fn for_crew2_phone(&mut self) {
        self.merges
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewSent {
    fn for_crew2_phone(&mut self) {
        self.task.for_crew2_phone();
    }
}

impl ForCrew2Phone for CrewOverview {
    fn for_crew2_phone(&mut self) {
        self.projects
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
        self.workers
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
        self.goals
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
        self.tasks
            .iter_mut()
            .for_each(ForCrew2Phone::for_crew2_phone);
    }
}

impl ForCrew2Phone for CrewChange {
    fn for_crew2_phone(&mut self) {
        match self {
            Self::Project { project } => project.for_crew2_phone(),
            Self::Goal { goal } => goal.for_crew2_phone(),
            Self::Task { task } => task.for_crew2_phone(),
            Self::Worker { worker } => worker.for_crew2_phone(),
            Self::ProjectRemoved { .. }
            | Self::GoalRemoved { .. }
            | Self::WorkerRemoved { .. }
            | Self::Lineup { .. }
            | Self::Pause { .. }
            | Self::Handbook { .. }
            | Self::Inbox { .. }
            | Self::Watch { .. }
            | Self::Job { .. }
            // Sent only to a phone given `crew4`.
            | Self::Board { .. }
            | Self::Reload
            | Self::Unknown => {}
        }
    }
}
