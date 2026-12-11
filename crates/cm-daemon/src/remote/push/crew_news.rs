//! What a notification of 協作 is about, and the crew's news it goes by ([`super::crew`]).

use std::collections::BTreeMap;

use cm_proto::{CrewGoal, CrewInbox, CrewLineup, CrewTask, CrewWorker, TeamMemberRef};
use cm_remote::api::CrewGoalNeed;
use jiff::Timestamp;
use sha2::{Digest, Sha256};

use super::crew_alerts::Alert;

/// What a notification of 協作 is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Subject {
    Task(String),
    Goal(String),
    /// What 駕駛員 of the goal answered.
    Reply(String),
    Worker(TeamMemberRef),
    /// What the goal asks, beside what it waits for: questions, a card in its lead's chat,
    /// lineups.
    Decision(String),
    /// Threads of the goal's board handed to the person.
    Thread(String),
    Alert(Alert),
}

impl Subject {
    /// The UUID-sized subject its collapse tag is keyed by.
    pub(crate) fn id(&self) -> [u8; 16] {
        let (kind, id) = match self {
            Self::Task(id) => ("task", id.clone()),
            Self::Goal(id) => ("goal", id.clone()),
            Self::Reply(id) => ("reply", id.clone()),
            Self::Worker(worker) => ("worker", worker.key()),
            Self::Decision(id) => ("decision", id.clone()),
            Self::Thread(id) => ("thread", id.clone()),
            Self::Alert(alert) => ("alert", alert.key()),
        };
        let mut hash = Sha256::new();
        hash.update(b"cm crew\0");
        hash.update(kind.as_bytes());
        hash.update([0]);
        hash.update(id.as_bytes());
        let digest = hash.finalize();
        let mut subject = [0u8; 16];
        subject.copy_from_slice(&digest[..16]);
        subject
    }
}

/// What each goal was told to wait for.
pub(crate) type Told = BTreeMap<String, CrewGoalNeed>;

/// What of the crew's events the notifications go by.
#[derive(Debug)]
pub(crate) enum News {
    /// What goals waited for that an earlier daemon told, before any other.
    Told(Told),
    Task(Box<CrewTask>),
    Goal(Box<CrewGoal>),
    Workers(Vec<CrewWorker>),
    ProjectRemoved(String),
    /// 駕駛員 of the goal finished a turn that read the person's words.
    Answered(String),
    Lineup(Box<CrewLineup>),
    /// What waits for the person in a project, whole.
    Inbox(Box<CrewInbox>),
    Alert(Alert),
    /// Some were missed.
    Lagged,
}

/// Since when the task needs the person: a command 駕駛員 had first, since it became theirs too.
pub(super) fn need_since(task: &CrewTask) -> Timestamp {
    task.question.as_ref().map_or(task.since, |asked| {
        asked
            .passed_on
            .as_ref()
            .map_or(asked.at, |passed| passed.at)
    })
}

/// One need of the person's: another question of the same task is another need.
pub(crate) fn need_key(task: &CrewTask) -> String {
    match &task.question {
        Some(question) => format!("{}:{}", task.id, question.id),
        None => format!("{}:{:?}:{}", task.id, task.state, task.since),
    }
}
