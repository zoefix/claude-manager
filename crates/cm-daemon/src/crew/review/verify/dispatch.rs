//! A task reported done and its run ended, its leftovers committed: its verifier gets a review of
//! it, which waits for the verifier card's seat and never goes to another card. A review that
//! could not be given is tried again a few times, then left to 駕駛員.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    CrewEventKind, CrewOutcome, CrewSpeaker, CrewStanding, CrewTaskState, CrewVerifySkip,
    CrewVerifyState,
};

use super::Verify;
use crate::crew::board::Task;
use crate::crew::git::TaskGit;
use crate::crew::news::{News, VerifyStep};
use crate::crew::{Crew, State};

/// Tries of giving a task to its verifier before 駕駛員 is left to judge it.
const MAX_TRIES: u32 = 3;
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(60);

/// What a done task's verification waits for.
pub(super) enum Due {
    /// A new review of it.
    Review,
    /// Its review looks again, at its work as it is now.
    Again { review: String },
}

impl Crew {
    /// Called from inside async chains: the work goes on by itself.
    pub(in crate::crew) fn verify_later(&self, task: &str) {
        let Some(crew) = self.arc() else { return };
        let (task, work) = (task.to_owned(), Arc::clone(&crew));
        crew.spawn(async move { work.verify_due(&task).await });
    }

    /// As the daemon starts: what was due when it stopped, and verdicts it did not get to.
    pub(in crate::crew) fn start_verifying(&self) {
        let (due, verdicts, gone) = {
            let state = self.state();
            let mut due = Vec::new();
            let mut verdicts = Vec::new();
            let mut gone = Vec::new();
            for task in state.tasks.values() {
                if due_of(task).is_some() {
                    due.push(task.id.clone());
                }
                let Some(verify) = &task.verification else {
                    continue;
                };
                if !matches!(
                    verify.state,
                    CrewVerifyState::Waiting | CrewVerifyState::Verifying
                ) {
                    continue;
                }
                match verify.review.as_deref().map(|id| state.tasks.get(id)) {
                    Some(Some(review)) if review.state == CrewTaskState::Done => {
                        verdicts.push(review.id.clone());
                    }
                    Some(Some(_)) => {}
                    _ => gone.push(task.id.clone()),
                }
            }
            (due, verdicts, gone)
        };
        for task in due {
            self.verify_later(&task);
        }
        let Some(crew) = self.arc() else { return };
        for review in verdicts {
            let work = Arc::clone(&crew);
            crew.spawn(async move {
                let _turn = work.reviews.turn.lock().await;
                work.verify_verdict(&review).await;
            });
        }
        for author in gone {
            let work = Arc::clone(&crew);
            crew.spawn(async move {
                work.set_verify(&author, |verify| {
                    verify.state = CrewVerifyState::Skipped;
                    verify.skip = Some(CrewVerifySkip::Declined);
                })
                .await;
            });
        }
    }

    pub(in crate::crew) async fn verify_due(self: &Arc<Self>, id: &str) {
        let _turn = self.reviews.turn.lock().await;
        let due = self.state().tasks.get(id).and_then(due_of);
        match due {
            Some(Due::Review) => self.dispatch_review(id).await,
            Some(Due::Again { review }) => self.verify_again(id, &review).await,
            None => {}
        }
    }

    pub(super) async fn dispatch_review(self: &Arc<Self>, id: &str) {
        let found = {
            let state = self.state();
            state.tasks.get(id).cloned().filter(|task| {
                state
                    .goals
                    .get(&task.goal)
                    .is_some_and(|goal| !goal.is_archived)
            })
        };
        let Some(author) = found else { return };
        let Some(verify) = author.verification.clone() else {
            return;
        };
        let card = verifier_card(&self.state(), &author, &verify);
        let Some(card) = card else {
            self.not_verified(
                id,
                CrewVerifySkip::NoVerifier,
                "its verifier card is no verifier any more",
            )
            .await;
            return;
        };
        let commit = match self.tip_of(&author).await {
            Ok(Some(commit)) => commit,
            Ok(None) => {
                self.not_verified(
                    id,
                    CrewVerifySkip::NoBranch,
                    "it committed nothing of its own",
                )
                .await;
                return;
            }
            Err(problem) => {
                self.dispatch_failed(id, &problem).await;
                return;
            }
        };
        // Merged, closed or at work again meanwhile: nothing to give.
        let is_due = matches!(
            self.state().tasks.get(id).and_then(due_of),
            Some(Due::Review)
        );
        if !is_due {
            return;
        }
        let review = match self.review_draft(&author, &card, &commit).await {
            Ok(draft) => draft,
            Err(error) => {
                self.dispatch_failed(id, &error.message).await;
                return;
            }
        };
        let review_id = review.task.id.clone();
        let given = Verify {
            state: CrewVerifyState::Waiting,
            review: Some(review_id.clone()),
            round: 1,
            commit: Some(commit),
            since: None,
            ..verify
        };
        let saving = Some((id.to_owned(), given));
        if let Err(error) = self
            .add_saving(vec![review], CrewSpeaker::Lead, saving)
            .await
        {
            self.dispatch_failed(id, &error.message).await;
            return;
        }
        self.reviews.forget_tries(id);
        let text = format!("its verifier {} reviews it: {review_id}", card.name);
        self.note(id, CrewEventKind::Note, None, Some(text)).await;
        if !self.state().has_free_seat(&card) {
            self.tell_verify(id, VerifyStep::Waiting).await;
        }
        // It may have started at once, before its author said it waits.
        self.verify_follows(&review_id).await;
    }

    /// The tip of what the task committed that the goal's branch lacks.
    pub(super) async fn tip_of(&self, task: &Task) -> Result<Option<String>, String> {
        let goal = self.goal_git(&task.goal).map_err(|error| error.message)?;
        self.repos.work_to_fork(goal, TaskGit::of(task)).await
    }

    /// Nobody verifies it after all: 駕駛員 judges it.
    async fn not_verified(&self, id: &str, skip: CrewVerifySkip, why: &str) {
        self.set_verify(id, |verify| {
            verify.state = CrewVerifyState::Skipped;
            verify.skip = Some(skip);
        })
        .await;
        let text = format!("not verified: {why}");
        self.note(id, CrewEventKind::Note, None, Some(text)).await;
        self.tell_verify(id, VerifyStep::ToLead).await;
    }

    /// Tried again in a while, a few times; then 駕駛員 judges it.
    pub(super) async fn dispatch_failed(self: &Arc<Self>, id: &str, problem: &str) {
        tracing::info!(task = id, "a task could not be given to its verifier");
        let text = format!("its verifier could not be given it: {problem}");
        self.note(id, CrewEventKind::Note, None, Some(text)).await;
        if self.reviews.tried(id) < MAX_TRIES {
            let (crew, id) = (Arc::clone(self), id.to_owned());
            self.spawn(async move {
                tokio::time::sleep(TRY_AGAIN_AFTER).await;
                crew.verify_later(&id);
            });
            return;
        }
        self.reviews.forget_tries(id);
        self.verify_to_lead(id).await;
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

impl super::super::Reviews {
    /// One more failed try; how many there were.
    fn tried(&self, id: &str) -> u32 {
        let mut tries = self
            .tries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = tries.entry(id.to_owned()).or_default();
        *count += 1;
        *count
    }

    fn forget_tries(&self, id: &str) {
        self.tries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(id);
    }
}

/// It reported done (or done unverified): its work is there to verify, though its run may
/// still be ending.
fn is_reported(task: &Task) -> bool {
    task.state == CrewTaskState::Done
        && task.outcome == Some(CrewOutcome::Succeeded)
        && matches!(
            task.standing,
            None | Some(CrewStanding::Done | CrewStanding::Unverified)
        )
        && task.review.is_none()
}

/// What its verification waits for, now that it reported; none while it did not.
pub(super) fn wanted(task: &Task) -> Option<Due> {
    if !is_reported(task) {
        return None;
    }
    let verify = task.verification.as_ref()?;
    let is_new = verify
        .since
        .is_none_or(|since| task.settled_at.is_some_and(|settled| settled > since));
    match verify.state {
        CrewVerifyState::Pending => Some(match verify.review.clone() {
            // Its verdict was on work it changed since: the same review looks again.
            Some(review) => Due::Again { review },
            None => Due::Review,
        }),
        // More work after it passed is verified again.
        CrewVerifyState::Passed if is_new && verify.since.is_some() => Some(Due::Review),
        CrewVerifyState::SentBack if is_new => Some(Due::Again {
            review: verify.review.clone()?,
        }),
        _ => None,
    }
}

/// Due now: its run ended and what it left is committed.
fn due_of(task: &Task) -> Option<Due> {
    if task.live.run.is_some() || task.live.is_closing {
        return None;
    }
    wanted(task)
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
