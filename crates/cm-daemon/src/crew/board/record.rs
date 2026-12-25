//! A task as the store keeps it, and back.

use cm_proto::{CrewStop, TeamMemberRef};
use cm_store::{CrewTaskRecord, TeamWorkerRecord};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{Live, Task};
use crate::crew::review::Verify;

/// A value's name on the wire (`"working"`), for a column of its own.
pub(in crate::crew) fn word<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(word)) => word,
        _ => String::new(),
    }
}

pub(in crate::crew) fn from_word<T: DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_owned())).ok()
}

pub(in crate::crew) fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

pub(in crate::crew) fn from_json<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text).ok()
}

pub(in crate::crew) fn worker_of(key: &str) -> Option<TeamMemberRef> {
    TeamWorkerRecord::from_key(key).map(kept_worker)
}

pub(in crate::crew) fn kept_worker(worker: TeamWorkerRecord) -> TeamMemberRef {
    match worker {
        TeamWorkerRecord::Account(id) => TeamMemberRef::Account(id),
        TeamWorkerRecord::Codex(id) => TeamMemberRef::Codex(id),
        TeamWorkerRecord::Agent(id) => TeamMemberRef::Agent(id),
    }
}

impl Task {
    /// `None` for a row this version cannot read.
    pub(in crate::crew) fn from_record(record: CrewTaskRecord) -> Option<Self> {
        let verification = record
            .verification
            .as_deref()
            .map(|text| Verify::read(&record.id, text));
        let stop: Option<CrewStop> = record.stop.as_deref().and_then(from_json);
        let live = Live {
            stop_as_kept: record
                .stop
                .filter(|kept| stop.as_ref().map(json).as_ref() != Some(kept)),
            ..Live::default()
        };
        Some(Self {
            worker: worker_of(&record.worker)?,
            state: from_word(&record.state)?,
            workspace: from_word(&record.workspace)?,
            question: record.question.as_deref().and_then(from_json),
            stop,
            outcome: record.outcome.as_deref().and_then(from_word),
            closed: record.closed.as_deref().and_then(from_json),
            changes: record.changes.as_deref().and_then(from_json),
            depends_on: from_json(&record.depends_on).unwrap_or_default(),
            uses: from_json(&record.uses).unwrap_or_default(),
            seq: record.seq,
            id: record.id,
            goal: record.goal,
            project: record.project,
            title: record.title,
            reference: record.reference,
            member: record.member,
            member_name: record.member_name,
            worker_name: record.worker_name,
            model: record.model,
            effort: record.effort,
            tier: record.tier,
            rank: record.rank,
            summary: record.summary,
            branch: record.branch,
            base: record.base,
            worktree: record.worktree,
            session: record.session,
            has_transcript: record.has_transcript,
            is_read_only: record.is_read_only,
            created_at: record.created_at,
            started_at: record.started_at,
            settled_at: record.settled_at,
            since: record.since,
            scope: from_json(&record.scope).unwrap_or_default(),
            variant: record.variant.as_deref().and_then(from_json),
            forked_from: record.forked_from,
            review: record.review.as_deref().and_then(from_json),
            standing: record.standing.as_deref().and_then(from_word),
            hand_in: record.hand_in.as_deref().and_then(from_json),
            verification,
            live,
        })
    }

    pub(in crate::crew) fn record(&self) -> CrewTaskRecord {
        CrewTaskRecord {
            seq: self.seq,
            id: self.id.clone(),
            goal: self.goal.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            reference: self.reference.clone(),
            member: self.member.clone(),
            member_name: self.member_name.clone(),
            worker: self.worker.key(),
            worker_name: self.worker_name.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            tier: self.tier.clone(),
            state: word(&self.state),
            rank: self.rank,
            question: self.question.as_ref().map(json),
            stop: self
                .live
                .stop_as_kept
                .clone()
                .or_else(|| self.stop.as_ref().map(json)),
            outcome: self.outcome.as_ref().map(word),
            summary: self.summary.clone(),
            closed: self.closed.as_ref().map(json),
            changes: self.changes.as_ref().map(json),
            depends_on: json(&self.depends_on),
            uses: json(&self.uses),
            workspace: word(&self.workspace),
            branch: self.branch.clone(),
            base: self.base.clone(),
            worktree: self.worktree.clone(),
            session: self.session.clone(),
            has_transcript: self.has_transcript,
            is_read_only: self.is_read_only,
            created_at: self.created_at,
            started_at: self.started_at,
            settled_at: self.settled_at,
            since: self.since,
            scope: json(&self.scope),
            variant: self.variant.as_ref().map(json),
            forked_from: self.forked_from.clone(),
            review: self.review.as_ref().map(json),
            standing: self.standing.as_ref().map(word),
            hand_in: self.hand_in.as_ref().map(json),
            verification: self.verification.as_ref().map(json),
        }
    }
}

#[cfg(test)]
pub(in crate::crew) mod tests {
    use cm_proto::{CrewStopReason, CrewTaskState, CrewWorkspace};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::super::state::Event;
    use super::*;

    pub(in crate::crew) fn task(id: &str) -> Task {
        Task {
            seq: 1,
            id: id.into(),
            goal: "oaaaaa".into(),
            project: "gaaaaa".into(),
            title: "Do it".into(),
            reference: None,
            member: Some("maaaaa".into()),
            member_name: "Front".into(),
            worker: TeamMemberRef::Agent("a0001".into()),
            worker_name: "Codex".into(),
            model: None,
            effort: None,
            tier: None,
            state: CrewTaskState::Waiting,
            rank: 1,
            question: None,
            stop: None,
            outcome: None,
            summary: None,
            closed: None,
            changes: None,
            depends_on: Vec::new(),
            uses: Vec::new(),
            workspace: CrewWorkspace::Own,
            branch: None,
            base: None,
            worktree: None,
            session: None,
            has_transcript: false,
            is_read_only: false,
            created_at: Timestamp::UNIX_EPOCH,
            started_at: None,
            settled_at: None,
            since: Timestamp::UNIX_EPOCH,
            scope: Vec::new(),
            variant: None,
            forked_from: None,
            review: None,
            standing: None,
            hand_in: None,
            verification: None,
            live: Live::default(),
        }
    }

    #[test]
    fn a_task_reads_back_as_it_was_kept() {
        let mut kept = task("taaaaa");
        kept.uses = vec!["build".into()];
        kept.changes = Some(cm_proto::CrewChanges {
            files: 1,
            insertions: 2,
            deletions: 3,
        });
        kept.outcome = Some(cm_proto::CrewOutcome::Failed);
        kept.scope = vec!["src/auth".into()];
        kept.standing = Some(cm_proto::CrewStanding::Unverified);
        kept.forked_from = Some("tbbbbb".into());
        kept.verification = Some(crate::crew::review::Verify::skipped(
            cm_proto::CrewVerifySkip::Declined,
        ));
        let back = Task::from_record(kept.record()).unwrap();
        assert_eq!(back.record(), kept.record());
        let mut broken = kept.record();
        broken.worker = "nobody".into();
        assert!(Task::from_record(broken).is_none());
    }

    #[test]
    fn what_a_later_version_noted_of_a_stop_stays_until_the_task_goes_on() {
        for (noted, reason) in [
            (
                r#"{"reason":"error","detail":"Wet","cause":"flooded"}"#,
                Some(CrewStopReason::Error),
            ),
            (r#"{"reason":"by_the_tide","detail":"Wet"}"#, None),
        ] {
            let mut kept = task("taaaaa").record();
            kept.state = word(&CrewTaskState::Stopped);
            kept.stop = Some(noted.into());
            let mut back = Task::from_record(kept.clone()).unwrap();
            assert_eq!(back.stop.as_ref().map(|stop| stop.reason), reason);
            assert_eq!(back.record(), kept);
            back.apply(Event::Wait, Timestamp::UNIX_EPOCH).unwrap();
            assert_eq!(back.record().stop, None);
        }
    }
}
