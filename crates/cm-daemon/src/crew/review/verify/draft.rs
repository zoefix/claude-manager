//! The review task a verifier is given: its card, the author's commit to start at, and what it
//! is to do.

use cm_proto::{CrewReview, CrewTaskState, CrewVerifySkip, CrewWorkspace};
use jiff::Timestamp;

use super::Verify;
use super::words::{self, Work};
use crate::crew::Crew;
use crate::crew::actions::{Draft, rank_of};
use crate::crew::board::{Live, Task};
use crate::crew::news::text::boundary;

impl Crew {
    /// The review task of `author` for `card`, at `commit`, nothing kept yet.
    pub(super) async fn review_draft(
        &self,
        author: &Task,
        card: &cm_proto::CrewMember,
        commit: &str,
    ) -> Result<Draft, cm_proto::ApiError> {
        let id = self.new_task_id().await?;
        let wanted = author.id.clone();
        let spec = self
            .store
            .call(move |store| store.crew_task_texts(&wanted))
            .await?
            .map(|(spec, _)| spec)
            .unwrap_or_default();
        let branch = author.branch.clone().unwrap_or_default();
        let base = author.base.clone().unwrap_or_default();
        let work = Work {
            id: &author.id,
            title: &author.title,
            member: &author.member_name,
            branch: &branch,
            base: &base,
            commit,
            worktree: author.worktree.as_deref(),
            spec: &spec,
        };
        let spec = words::spec(&work, &boundary());
        let title = words::title(self.persons_language(), &author.title);
        let now = Timestamp::now();
        let rank = rank_of(&self.state(), false);
        let task = Task {
            seq: 0,
            id,
            goal: author.goal.clone(),
            project: author.project.clone(),
            title,
            reference: author.reference.clone(),
            member: Some(card.id.clone()),
            member_name: card.name.clone(),
            worker: card.worker.clone(),
            worker_name: card.worker_name.clone(),
            model: card.model.clone(),
            effort: card.effort.clone(),
            tier: card.tier.clone(),
            state: CrewTaskState::Waiting,
            rank,
            question: None,
            stop: None,
            outcome: None,
            summary: None,
            closed: None,
            changes: None,
            depends_on: Vec::new(),
            // Its builds take the slots the author's took.
            uses: author.uses.clone(),
            workspace: CrewWorkspace::Own,
            branch: None,
            // Its branch is made at the author's commit (`git::fork`).
            base: Some(commit.to_owned()),
            worktree: None,
            session: None,
            has_transcript: false,
            is_read_only: false,
            created_at: now,
            started_at: None,
            settled_at: None,
            since: now,
            scope: Vec::new(),
            variant: None,
            forked_from: None,
            review: Some(CrewReview {
                of: author.id.clone(),
                round: 1,
                verdict: None,
                is_sent_back: false,
            }),
            standing: None,
            hand_in: None,
            verification: Some(Verify::skipped(CrewVerifySkip::Review)),
            live: Live::default(),
        };
        Ok(Draft {
            task,
            spec,
            warnings: Vec::new(),
        })
    }
}
