//! What each end of a run means (`docs/crew.md`〈失敗〉).

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    CrewActivityKind, CrewEventKind, CrewProblem, CrewStopReason, CrewTaskState, CrewWorkspace,
};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use crate::crew::Crew;
use crate::crew::board::state::Event;
use crate::crew::board::{Live, Stage, Task};
use crate::crew::engine::{End, NOT_READY_DETAIL};
use crate::crew::git::{Still, TaskGit};
use crate::crew::workers::SignIn;

/// Waits before a transient error is tried again in the same conversation.
const BACKOFF: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
/// Tries at a start.
const STARTS: u32 = 3;
/// A reset this close counts as passed.
const SOON: SignedDuration = SignedDuration::from_secs(30);
const MAX_DETAIL_CHARS: usize = 400;
const GOES_ON_ANEW: &str = "it goes on in a new conversation, from what was done";

/// For the log: no words of a program's.
fn name(end: &End) -> &'static str {
    match end {
        End::Stopped => "stopped",
        End::Paused => "paused",
        End::Limit { .. } => "limit",
        End::Unavailable { .. } => "unavailable",
        End::Refused { .. } => "refused",
        End::ChatsFull => "chats full",
        End::Transient { .. } => "transient",
        End::CannotStart { .. } => "cannot start",
        End::ConversationGone { .. } => "conversation gone",
        End::Anew { .. } => "anew",
        End::Exited { .. } => "exited",
    }
}

impl Crew {
    /// A turn got somewhere: earlier failures no longer count.
    pub(super) fn worked(&self, id: &str) {
        self.edit(id, |task| {
            task.live.transients = 0;
            task.live.failed_starts = 0;
            task.live.not_ready = 0;
        });
        if let Some(sign_in) = self.task_sign_in(id) {
            self.worker_worked(&sign_in);
        }
    }

    pub(super) async fn run_ended(self: &Arc<Self>, id: &str, run: u64, end: End) {
        let found = {
            let mut state = self.state();
            let Some(task) = state.tasks.get_mut(id) else {
                return;
            };
            if task.live.run.as_ref().map(|found| found.id) != Some(run) {
                return;
            }
            let (was_ending, sign_in) = match task.live.run.take() {
                Some(run) => {
                    if run.is_accepted && !run.is_replaced {
                        task.live.last = Some(run.sign_in.clone());
                    }
                    (run.is_ending, run.sign_in)
                }
                None => (false, SignIn::from(&task.worker)),
            };
            // What it was given and did not read waits for the next run.
            for message in &mut task.live.unread {
                if message.stage != Stage::Later {
                    message.stage = Stage::Held;
                }
            }
            // The board's digest of one that does not work waits until it goes on.
            if !matches!(task.state, CrewTaskState::Working | CrewTaskState::Waiting) {
                task.shelve_board();
            }
            // A question it held open went with it: the answer says what it answers.
            task.live.is_held_open = false;
            if let Some((answer, framed)) = task.live.held_answer.take()
                && let Some(found) = task
                    .live
                    .unread
                    .iter_mut()
                    .find(|unread| unread.id == answer)
            {
                found.text = framed;
            }
            (task.state, sign_in, was_ending)
        };
        let (state, sign_in, was_ending) = found;
        self.grants.revoke_task(id);
        self.flush_transcript(id).await;
        tracing::debug!(task = id, end = name(&end), "a run of the crew ended");
        self.ended_agents(id);
        if self.is_closing() {
            // It goes on when the next daemon starts.
            self.keep(id).await;
            return;
        }
        // Whoever goes on begins a new conversation, whatever became of the task.
        if matches!(end, End::Anew { .. }) {
            self.edit(id, |task| task.session = None);
        }
        // What an end says of its worker holds whatever became of the task.
        match &end {
            End::Limit { until, detail } if !was_ending => {
                self.limited(id, &sign_in, *until, detail).await;
            }
            End::Unavailable { problem, detail } if !was_ending => {
                self.unavailable(id, &sign_in, *problem, detail).await;
            }
            _ if state == CrewTaskState::Working => self.working_ended(id, end.clone()).await,
            _ => {}
        }
        self.keep(id).await;
        if !self.commit_reported(id) {
            self.count_changes(id);
            self.record_paths(id).await;
            // Its verifier takes its branch as it is (`review::verify`).
            self.verify_later(id);
        }
        // One this run's end freed lets a task waiting for it start; not one that just was
        // refused one.
        if end != End::ChatsFull {
            self.check_chats().await;
        }
        self.kick();
    }

    /// In the background, what a done task left uncommitted is committed to its branch, so that
    /// the branch is what it reported, and what a review of it reads; whether it is one.
    fn commit_reported(self: &Arc<Self>, id: &str) -> bool {
        let is_done = |task: &Task| {
            task.state == CrewTaskState::Done && task.live.run.is_none() && !task.live.is_closing
        };
        // A verifier changes nothing of what it verifies: its worktree is put at the author's
        // work each round (`review::verify`), nothing of it committed.
        let is_verifying = self.verified_by(id).is_some();
        let found = self.state().tasks.get(id).cloned();
        let Some(task) = found.filter(|task| {
            is_done(task)
                && task.workspace == CrewWorkspace::Own
                && task.branch.is_some()
                && task.worktree.is_some()
                && !is_verifying
        }) else {
            return false;
        };
        let crew = Arc::clone(self);
        self.spawn(async move {
            let Ok(goal) = crew.goal_git(&task.goal) else {
                return;
            };
            let still: Still = {
                let (crew, id) = (Arc::clone(&crew), task.id.clone());
                Arc::new(move || crew.state().tasks.get(&id).is_some_and(is_done))
            };
            match crew.repos.commit(goal, TaskGit::of(&task), still).await {
                Ok(committed) => {
                    if let Some(left_out) = committed.left_out {
                        crew.note(&task.id, CrewEventKind::Note, None, Some(left_out))
                            .await;
                    }
                }
                Err(problem) => {
                    // Merging says so, where it matters.
                    tracing::info!(task = task.id, "a done task's work could not be committed");
                    let text = format!("its leftovers were not committed: {problem}");
                    crew.note(&task.id, CrewEventKind::Note, None, Some(text))
                        .await;
                }
            }
            crew.count_changes(&task.id);
            crew.record_paths(&task.id).await;
            // Its verifier takes what it committed (`review::verify`).
            crew.verify_later(&task.id);
        });
        true
    }

    /// A run of a task that still works ended.
    async fn working_ended(self: &Arc<Self>, id: &str, end: End) {
        match end {
            End::Paused | End::Limit { .. } | End::Unavailable { .. } => {
                let _ = self.apply(id, Event::Wait).await;
            }
            // Nobody is at fault and no start failed: it waits for a conversation to end.
            End::ChatsFull => {
                self.edit(id, |task| {
                    task.live.is_chat_busy = true;
                    if task.session.is_none() {
                        task.started_at = None;
                    }
                });
                let _ = self.apply(id, Event::Wait).await;
            }
            End::Stopped => {
                // Told to end with a report made: it settles with it.
                let reported = self.edit(id, |task| task.live.reported).flatten();
                match reported {
                    Some(reported) => self.settle(id, reported.outcome, reported.is_news).await,
                    None => self.stopped(id, CrewStopReason::Exited, None).await,
                }
            }
            End::Refused { detail } => {
                self.stopped(id, CrewStopReason::Refused, Some(shown(&detail)))
                    .await;
            }
            End::ConversationGone { detail } => {
                // Whoever goes on begins a new one, from the branch.
                self.edit(id, |task| task.session = None);
                self.stopped(id, CrewStopReason::Exited, Some(shown(&detail)))
                    .await;
            }
            End::Exited { detail } => {
                self.stopped(id, CrewStopReason::Exited, Some(shown(&detail)))
                    .await;
            }
            End::Transient { detail } => {
                let failed = self.count(id, |live| &mut live.transients);
                match BACKOFF.get(failed as usize - 1) {
                    Some(wait) => self.retry(id, *wait, &detail).await,
                    None => {
                        self.stopped(id, CrewStopReason::Error, Some(shown(&detail)))
                            .await;
                    }
                }
            }
            // From what was done, as the next try's first message.
            End::Anew { detail } => self.retry(id, Duration::ZERO, &detail).await,
            End::CannotStart { detail } => {
                let failed = self.count(id, |live| &mut live.failed_starts);
                // Not ready twice: it goes on in a new conversation, from what was done.
                if detail == NOT_READY_DETAIL && self.count(id, |live| &mut live.not_ready) > 1 {
                    self.edit(id, |task| task.session = None);
                    if failed < STARTS {
                        let text = Some(GOES_ON_ANEW.to_owned());
                        self.note(id, CrewEventKind::Note, None, text).await;
                    }
                }
                if failed < STARTS {
                    self.retry(id, BACKOFF[failed as usize - 1], &detail).await;
                } else {
                    self.stopped(id, CrewStopReason::CannotStart, Some(shown(&detail)))
                        .await;
                }
            }
        }
    }

    /// Counts one more failure, from 1.
    fn count(&self, id: &str, which: fn(&mut Live) -> &mut u32) -> u32 {
        self.edit(id, |task| {
            let count = which(&mut task.live);
            *count += 1;
            *count
        })
        .unwrap_or(1)
    }

    /// Tries the task again after `wait`, in the same conversation: it waits for its start like
    /// any other then, for room on this computer too.
    async fn retry(self: &Arc<Self>, id: &str, wait: Duration, detail: &str) {
        if self.state().paused.is_some() {
            let _ = self.apply(id, Event::Wait).await;
            return;
        }
        let at = Instant::now() + wait;
        self.edit(id, |task| task.live.retry_at = Some(at));
        self.set_activity(id, CrewActivityKind::Retrying, Some(shown(detail)));
        self.note(id, CrewEventKind::Retried, None, Some(detail.to_owned()))
            .await;
        let (crew, id) = (Arc::clone(self), id.to_owned());
        self.spawn(async move {
            tokio::select! {
                () = crew.closing.cancelled() => return,
                () = tokio::time::sleep_until(at) => {}
            }
            let is_due = crew.edit(&id, |task| {
                task.state == CrewTaskState::Working && task.live.retry_at == Some(at)
            });
            if is_due == Some(true) {
                crew.edit(&id, |task| task.live.is_retry = true);
                let _ = crew.apply(&id, Event::Wait).await;
                crew.kick();
            }
        });
    }

    /// The task's worker is at a usage limit: it waits for the reset, once for each reset.
    async fn limited(
        self: &Arc<Self>,
        id: &str,
        sign_in: &SignIn,
        until: Option<Timestamp>,
        detail: &str,
    ) {
        let detail = shown(detail);
        // A reset that passed is none to wait for: what it resumed would only be limited again.
        let until = until.filter(|until| *until > Timestamp::now() + SOON);
        self.worker_limited(sign_in, until, &detail).await;
        if self.is_working(id) {
            let _ = self.apply(id, Event::Wait).await;
            self.note(id, CrewEventKind::Rested, None, Some(detail))
                .await;
        }
        self.tell_resting(sign_in).await;
    }

    async fn unavailable(
        self: &Arc<Self>,
        id: &str,
        sign_in: &SignIn,
        problem: CrewProblem,
        detail: &str,
    ) {
        let detail = shown(detail);
        self.worker_unavailable(sign_in, problem, &detail).await;
        if self.is_working(id) {
            let _ = self.apply(id, Event::Wait).await;
            self.note(id, CrewEventKind::Rested, None, Some(detail))
                .await;
        }
        self.tell_resting(sign_in).await;
    }

    fn is_working(&self, id: &str) -> bool {
        self.edit(id, |task| task.state == CrewTaskState::Working) == Some(true)
    }
}

fn shown(detail: &str) -> String {
    crate::team::stream::clean(detail, MAX_DETAIL_CHARS)
}
