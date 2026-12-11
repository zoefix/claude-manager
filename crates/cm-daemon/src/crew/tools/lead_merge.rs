//! A lead's `merge`, task by task in the order asked, each told to the client as it is done.
//! Past [`BUDGET`] the call answers with those done and the rest goes on in the background; what
//! of it the lead did not hear in an answer that reached it comes as news once all are done
//! (`docs/crew.md`〈規則〉 7).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::{ApiError, CrewMerge, CrewMergeResult};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::lead::Lead;
use super::lead_answers as answers;
use super::lead_args::Merge;
use crate::crew::Crew;
use crate::crew::actions::By;
use crate::crew::directory::validate::invalid;
use crate::crew::news::{MergedTask, News};
use crate::crew::stops::Call;
use crate::mcp::builtin_rpc::Progress;

const MAX_MERGES: usize = 50;
/// How long a merge answers within. Claude Code gives up on a call that says nothing for 30
/// minutes, and not every client hears progress: half of that answers in time even when one
/// task's merge alone takes long (a shared folder of Windows can be that slow), while a batch of
/// usual merges, seconds each, answers whole.
pub(in crate::crew) const BUDGET: Duration = Duration::from_secs(15 * 60);
const GOES_ON: &str = "The tasks in pending still merge in the background, one by one: a crew update tells how each went once all are done. Do not merge them again, and land only after that.";
const FAILED: &str = "The merge failed inside Claude Manager before the tasks in unfinished: look how each stands (read) before merging it again.";

/// One call's merges as they are done, shared by the call and the work that does them.
struct Run {
    tasks: Vec<String>,
    done: Mutex<Done>,
}

#[derive(Default)]
struct Done {
    merged: Vec<Merged>,
    /// How many of them the call answered with, when it answered before all were done.
    answered: Option<usize>,
}

/// How one task went: as the call answers it, and as news tells it.
struct Merged {
    row: Value,
    told: MergedTask,
    /// Handed in to a queue that no status command reads.
    is_by_hand: bool,
}

impl Run {
    fn done(&self) -> MutexGuard<'_, Done> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Lead<'_> {
    pub(super) async fn merge(&self, merge: Merge) -> Result<Value, ApiError> {
        if merge.tasks.is_empty() || merge.tasks.len() > MAX_MERGES {
            return Err(invalid(
                "tasks",
                "count",
                format!("merge 1 to {MAX_MERGES} tasks at once"),
            ));
        }
        let run = Arc::new(Run {
            tasks: merge.tasks,
            done: Mutex::default(),
        });
        let (over, ended) = oneshot::channel();
        let work = Work {
            crew: Arc::clone(self.crew),
            goal: self.goal.to_owned(),
            token: self.token.to_owned(),
            call: self.call.clone(),
            progress: self.progress.clone(),
            run: Arc::clone(&run),
        };
        self.crew.spawn(work.merge_all(over));
        let has_failed = tokio::select! {
            ended = ended => ended.is_err(),
            () = tokio::time::sleep(BUDGET) => false,
        };
        let (rows, worst, is_by_hand, left) = {
            let mut done = run.done();
            let count = done.merged.len();
            if count < run.tasks.len() && !has_failed {
                done.answered = Some(count);
            }
            let (worst, is_by_hand) = outcome(&done.merged);
            let rows: Vec<Value> = done
                .merged
                .iter()
                .map(|merged| merged.row.clone())
                .collect();
            let left: Vec<String> = run.tasks[count..].iter().map(|id| cleaned(id)).collect();
            (rows, worst, is_by_hand, left)
        };
        // The results stand whatever became of the goal meanwhile.
        let ahead = self
            .crew
            .goal_view(self.goal)
            .ok()
            .and_then(|goal| goal.landing)
            .map(|landing| landing.ahead);
        let mut answer = json!({"results": rows, "ahead": ahead});
        if left.is_empty() {
            answer["next"] = json!(answers::after_merge(worst, is_by_hand));
        } else if has_failed {
            answer["unfinished"] = json!(left);
            answer["next"] = json!(FAILED);
        } else {
            answer["pending"] = json!(left);
            answer["next"] = json!(match worst {
                CrewMergeResult::Merged | CrewMergeResult::Nothing => GOES_ON.to_owned(),
                CrewMergeResult::Refused =>
                    format!("See the reason of what was refused. {GOES_ON}"),
                _ => format!("{} {GOES_ON}", answers::after_merge(worst, is_by_hand)),
            });
        }
        Ok(answer)
    }

    async fn merge_one(&self, task: &str) -> Result<CrewMerge, ApiError> {
        self.own(task).await?;
        let _begun = self.call.begin().await?;
        let merged = self
            .crew
            .merge_tasks_by(&[task.to_owned()], By::Lead)
            .await?;
        merged
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::internal("a merge said nothing of its task"))
    }
}

/// The merges of one call, done to their end whoever still waits for them.
struct Work {
    crew: Arc<Crew>,
    goal: String,
    token: String,
    call: Call,
    progress: Progress,
    run: Arc<Run>,
}

impl Work {
    async fn merge_all(self, over: oneshot::Sender<()>) {
        let lead = Lead {
            crew: &self.crew,
            goal: &self.goal,
            token: &self.token,
            call: self.call.clone(),
            progress: self.progress.clone(),
        };
        let count = self.run.tasks.len();
        let mut is_stopped = false;
        for (at, id) in self.run.tasks.iter().enumerate() {
            let merged = match lead.merge_one(id).await {
                Ok(merge) => Merged::of(&merge),
                Err(error) => {
                    is_stopped |= error.param("reason") == Some("stopped");
                    Merged::refused(id, error.message)
                }
            };
            let said = format!(
                "{}/{count}: {} {}",
                at + 1,
                merged.told.task,
                word(merged.told.result)
            );
            self.progress.tell(&said);
            self.run.done().merged.push(merged);
        }
        let _ = over.send(());
        // The person stopped the goal: its 駕駛員 hears of it when it goes on.
        self.tell_the_rest(!is_stopped).await;
    }

    /// What the lead did not hear in an answer that reached it, as news.
    async fn tell_the_rest(&self, wakes: bool) {
        let answered = self.run.done().answered;
        let is_out = self.progress.answered().await;
        let heard = match (answered, is_out) {
            (_, false) => 0,
            (None, true) => return,
            (Some(count), true) => count,
        };
        let (tasks, worst, is_by_hand) = {
            let done = self.run.done();
            let rest = done.merged.get(heard..).unwrap_or_default();
            let (worst, is_by_hand) = outcome(rest);
            let tasks: Vec<MergedTask> = rest.iter().map(|merged| merged.told.clone()).collect();
            (tasks, worst, is_by_hand)
        };
        if tasks.is_empty() {
            return;
        }
        let news = News::Merges {
            tasks,
            is_rest: answered.is_some() && is_out,
            next: answers::after_merge(worst, is_by_hand).to_owned(),
        };
        self.crew.tell(&self.goal, news, wakes).await;
    }
}

impl Merged {
    fn of(merge: &CrewMerge) -> Self {
        Self {
            row: answers::merged(merge),
            told: MergedTask {
                task: merge.task.id.clone(),
                title: Some(merge.task.title.clone()),
                result: merge.result,
                files: merge.files.clone(),
                reason: merge.reason.clone(),
                commit: merge
                    .task
                    .closed
                    .as_ref()
                    .and_then(|closed| closed.commit.clone()),
            },
            is_by_hand: merge.result == CrewMergeResult::HandedIn
                && merge
                    .task
                    .hand_in
                    .as_ref()
                    .is_some_and(|hand_in| hand_in.by_hand),
        }
    }

    fn refused(id: &str, reason: String) -> Self {
        let id = cleaned(id);
        Self {
            row: json!({
                "task": {"id": id},
                "result": CrewMergeResult::Refused,
                "reason": reason,
            }),
            told: MergedTask {
                task: id,
                title: None,
                result: CrewMergeResult::Refused,
                files: Vec::new(),
                reason: Some(reason),
                commit: None,
            },
            is_by_hand: false,
        }
    }
}

/// The worst of the results, as what to do next goes by, and whether a hand-in waits for a word.
fn outcome(merged: &[Merged]) -> (CrewMergeResult, bool) {
    let mut worst = CrewMergeResult::Merged;
    for one in merged {
        match one.told.result {
            CrewMergeResult::Conflict | CrewMergeResult::Refused => worst = one.told.result,
            CrewMergeResult::HandedIn if worst == CrewMergeResult::Merged => {
                worst = one.told.result;
            }
            _ => {}
        }
    }
    (worst, merged.iter().any(|one| one.is_by_hand))
}

/// A task as the lead named it, which may be no task at all.
fn cleaned(id: &str) -> String {
    crate::team::stream::clean(id, 20)
}

fn word(result: CrewMergeResult) -> &'static str {
    match result {
        CrewMergeResult::Merged => "merged",
        CrewMergeResult::Nothing => "nothing to merge",
        CrewMergeResult::Conflict => "conflict",
        CrewMergeResult::Refused => "not merged",
        CrewMergeResult::HandedIn => "handed in",
    }
}
