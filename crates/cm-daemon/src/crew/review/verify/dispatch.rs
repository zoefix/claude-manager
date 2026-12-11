//! A task reported done and its run ended, its leftovers committed: its verifier gets a review of
//! it, which waits for the verifier card's seat and never goes to another card; or the author's
//! fix goes back to the review it answers.

use std::sync::Arc;

use cm_proto::{
    CrewEventKind, CrewOutcome, CrewReview, CrewSpeaker, CrewStanding, CrewTaskState,
    CrewVerifySkip, CrewVerifyState, CrewWorkspace, MAX_CREW_REVIEW_ROUNDS,
};
use jiff::Timestamp;

use super::Verify;
use super::words::{self, Work};
use crate::crew::actions::{Draft, rank_of};
use crate::crew::board::{Live, Task};
use crate::crew::git::TaskGit;
use crate::crew::news::text::boundary;
use crate::crew::news::{News, VerifyStep};
use crate::crew::{Crew, State};

/// What is due for a done task's verification.
enum Due {
    /// Its verifier is to review it.
    Review,
    /// Its fix is to go back to the review that sent comments.
    FixBack { review: String },
}

impl Crew {
    /// Called from inside async chains: the work goes on by itself.
    pub(in crate::crew) fn verify_later(&self, task: &str) {
        let Some(crew) = self.arc() else { return };
        let (task, work) = (task.to_owned(), Arc::clone(&crew));
        crew.spawn(async move { work.verify_due(&task).await });
    }

    /// After a restart: what was due when the daemon stopped.
    pub(in crate::crew) fn start_verifying(&self) {
        let due: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| due_of(task).is_some())
                .map(|task| task.id.clone())
                .collect()
        };
        for task in due {
            self.verify_later(&task);
        }
    }

    pub(in crate::crew) async fn verify_due(self: &Arc<Self>, id: &str) {
        let _turn = self.reviews.turn.lock().await;
        let due = self.state().tasks.get(id).and_then(due_of);
        match due {
            Some(Due::Review) => self.dispatch_review(id).await,
            Some(Due::FixBack { review }) => self.verify_fix(id, &review).await,
            None => {}
        }
    }

    async fn dispatch_review(self: &Arc<Self>, id: &str) {
        let Some(author) = self.state().tasks.get(id).cloned() else {
            return;
        };
        let Some(verify) = author.verification.clone() else {
            return;
        };
        let card = {
            let state = self.state();
            verifier_card(&state, &author, &verify)
        };
        let Some(card) = card else {
            self.set_verify(id, |verify| {
                *verify = Verify::skipped(CrewVerifySkip::NoVerifier)
            })
            .await;
            self.note(
                id,
                CrewEventKind::Note,
                None,
                Some("not verified: its verifier card is no verifier any more".to_owned()),
            )
            .await;
            return;
        };
        let commit = match self.goal_git(&author.goal) {
            Ok(goal) => self.repos.work_to_fork(goal, TaskGit::of(&author)).await,
            Err(error) => Err(error.message),
        };
        let commit = match commit {
            Ok(Some(commit)) => commit,
            Ok(None) => {
                self.set_verify(id, |verify| {
                    *verify = Verify::skipped(CrewVerifySkip::NoBranch)
                })
                .await;
                self.note(
                    id,
                    CrewEventKind::Note,
                    None,
                    Some("not verified: it committed nothing of its own".to_owned()),
                )
                .await;
                return;
            }
            Err(problem) => {
                // It stays pending: the next report, or the next start, tries again.
                tracing::info!(
                    task = id,
                    "a done task's work could not be read for its verifier"
                );
                let text = format!("its verifier could not be given its work: {problem}");
                self.note(id, CrewEventKind::Note, None, Some(text)).await;
                return;
            }
        };
        let review = match self.review_draft(&author, &card, &commit).await {
            Ok(draft) => draft,
            Err(error) => {
                tracing::warn!(task = id, code = %error.code, "could not draft a verification");
                return;
            }
        };
        let review_id = review.task.id.clone();
        if let Err(error) = self.add(vec![review], CrewSpeaker::Lead).await {
            tracing::warn!(task = id, code = %error.code, "could not add a verification");
            return;
        }
        self.set_verify(id, |verify| {
            verify.state = CrewVerifyState::Waiting;
            verify.review = Some(review_id.clone());
            verify.round = 1;
            verify.commit = Some(commit.clone());
            verify.since = None;
        })
        .await;
        let text = format!("its verifier {} reviews it: {review_id}", card.name);
        self.note(id, CrewEventKind::Note, None, Some(text)).await;
        let has_seat = self.state().has_free_seat(&card);
        if !has_seat {
            self.tell_verify(id, VerifyStep::Waiting).await;
        }
        // It may have started at once, before its author said it waits.
        self.verify_follows(&review_id).await;
    }

    /// The review task of `author` for `card`, at `commit`, nothing kept yet.
    async fn review_draft(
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

    /// The author's fix goes back to its verifier for one more round; past the last, 駕駛員
    /// judges it.
    async fn verify_fix(self: &Arc<Self>, id: &str, review: &str) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(review)
                .filter(|task| task.state != CrewTaskState::Closed)
                .and_then(|task| task.review.clone())
                .filter(|review| review.is_sent_back)
        };
        let Some(sent) = found else {
            // Its review went: nothing comes back to it.
            self.set_verify(id, |verify| verify.state = CrewVerifyState::WithLead)
                .await;
            self.tell_verify(id, VerifyStep::ToLead).await;
            return;
        };
        let Some(fix) = self.fix_of(id) else { return };
        if sent.round >= MAX_CREW_REVIEW_ROUNDS {
            self.edit(review, |task| {
                if let Some(found) = &mut task.review {
                    found.is_sent_back = false;
                }
            });
            self.keep(review).await;
            self.mirror_review(review, crate::crew::notices::ReviewStep::RoundsUsed)
                .await;
            self.set_verify(id, |verify| {
                verify.state = CrewVerifyState::WithLead;
                verify.since = Some(Timestamp::now());
            })
            .await;
            self.tell_verify(id, VerifyStep::ToLead).await;
            return;
        }
        let branch = self
            .state()
            .tasks
            .get(id)
            .and_then(|task| task.branch.clone())
            .unwrap_or_default();
        let round = sent.round + 1;
        self.set_verify(id, |verify| {
            verify.state = CrewVerifyState::Waiting;
            verify.round = round;
        })
        .await;
        let extra = words::fix_came(&branch);
        self.ask_again(&fix, review, sent, Some(extra.as_str()))
            .await;
        self.verify_follows(review).await;
    }

    /// Changes the task's verification, keeps it and tells of it.
    pub(super) async fn set_verify(&self, id: &str, change: impl FnOnce(&mut Verify)) {
        let changed = self.edit(id, |task| match &mut task.verification {
            Some(verify) => {
                change(verify);
                true
            }
            None => false,
        });
        if changed == Some(true) {
            self.keep(id).await;
        }
    }

    /// 駕駛員 hears how its verification goes; it wakes for a pass and for what it judges.
    pub(super) async fn tell_verify(&self, id: &str, step: VerifyStep) {
        let news = {
            let state = self.state();
            let Some(task) = state.tasks.get(id) else {
                return;
            };
            let Some(verify) = &task.verification else {
                return;
            };
            let news = News::Verify {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                verifier: verify.member_name.clone().unwrap_or_default(),
                step,
                round: verify.round,
                review: verify.review.clone(),
            };
            (task.goal.clone(), news)
        };
        let (goal, news) = news;
        let wakes = matches!(step, VerifyStep::Passed | VerifyStep::ToLead);
        self.tell(&goal, news, wakes).await;
    }
}

/// What is due for the task now, if anything: it reported done (or done unverified), its run
/// ended, and its verification waits for that.
fn due_of(task: &Task) -> Option<Due> {
    let is_done = task.state == CrewTaskState::Done
        && task.outcome == Some(CrewOutcome::Succeeded)
        && matches!(
            task.standing,
            None | Some(CrewStanding::Done | CrewStanding::Unverified)
        )
        && task.live.run.is_none()
        && !task.live.is_closing;
    if !is_done || task.review.is_some() {
        return None;
    }
    let verify = task.verification.as_ref()?;
    let is_new = |since: Option<Timestamp>| {
        since.is_none_or(|since| task.settled_at.is_some_and(|settled| settled > since))
    };
    match verify.state {
        CrewVerifyState::Pending => Some(Due::Review),
        // More work after it passed is verified again.
        CrewVerifyState::Passed if is_new(verify.since) && verify.since.is_some() => {
            Some(Due::Review)
        }
        CrewVerifyState::SentBack if is_new(verify.since) => Some(Due::FixBack {
            review: verify.review.clone()?,
        }),
        _ => None,
    }
}

/// The task's verifier card, while it is one.
fn verifier_card(state: &State, task: &Task, verify: &Verify) -> Option<cm_proto::CrewMember> {
    let id = verify.member.as_deref()?;
    let project = state.project(&task.project)?;
    project
        .view
        .members
        .iter()
        .find(|member| member.id == id && member.is_verifier && !member.is_lead)
        .cloned()
}

impl State {
    /// Whether the card may start one more task now, as far as its seats go.
    fn has_free_seat(&self, card: &cm_proto::CrewMember) -> bool {
        let busy = self
            .tasks
            .values()
            .filter(|task| {
                task.member.as_deref() == Some(card.id.as_str())
                    && matches!(task.state, CrewTaskState::Working | CrewTaskState::Asking)
            })
            .count();
        !card.is_held && u32::try_from(busy).unwrap_or(u32::MAX) < card.seats
    }
}
