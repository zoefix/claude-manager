//! Engines, git and leads the test plays.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewActivityKind, CrewBranches, CrewChanges, TeamChangedFile, TeamMemberRef,
};
use futures::future::BoxFuture;
use tokio::sync::{Semaphore, mpsc, oneshot};

use crate::crew::engine::{End, Engine, Input, Output, RunSpec};
use crate::crew::git::{
    Cleaned, Committed, GoalGit, GoalPlaced, Keeping, Landed, Merged, Placed, Repos, Standing,
    Still, Swept, TaskGit, Urgency,
};
use crate::crew::lead_port::LeadSteps;
use crate::team::live::images::Image;

/// Runs the test takes one by one and plays.
pub(in crate::crew) struct Engines {
    started: mpsc::UnboundedSender<Played>,
    runs: tokio::sync::Mutex<mpsc::UnboundedReceiver<Played>>,
    /// How many more conversations of accounts it says could start.
    pub(in crate::crew) room: AtomicUsize,
}

impl Default for Engines {
    fn default() -> Self {
        let (started, runs) = mpsc::unbounded_channel();
        Self {
            started,
            runs: tokio::sync::Mutex::new(runs),
            room: AtomicUsize::new(usize::MAX),
        }
    }
}

impl Engines {
    /// The next run that started.
    pub(in crate::crew) async fn next(&self) -> Played {
        let mut runs = self.runs.lock().await;
        tokio::time::timeout(Duration::from_secs(3600), runs.recv())
            .await
            .expect("a run starts")
            .expect("the engine is there")
    }

    /// Whether no run started that the test did not take.
    pub(in crate::crew) async fn is_idle(&self) -> bool {
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.runs.lock().await.is_empty()
    }
}

impl Engine for Engines {
    /// Accounts read while they work.
    fn is_live(&self, worker: &TeamMemberRef) -> bool {
        worker.account().is_some()
    }

    fn chat_room(&self) -> usize {
        self.room.load(Ordering::SeqCst)
    }

    fn run<'a>(
        &'a self,
        spec: RunSpec,
        input: mpsc::Receiver<Input>,
        output: mpsc::Sender<Output>,
    ) -> BoxFuture<'a, End> {
        Box::pin(async move {
            let (end, ended) = oneshot::channel();
            let played = Played {
                spec,
                input,
                output,
                end: Some(end),
            };
            if self.started.send(played).is_err() {
                return End::Stopped;
            }
            ended.await.unwrap_or(End::Exited {
                detail: "the test dropped the run".into(),
            })
        })
    }
}

/// One run, for the test to play.
pub(in crate::crew) struct Played {
    pub(in crate::crew) spec: RunSpec,
    pub(in crate::crew) input: mpsc::Receiver<Input>,
    pub(in crate::crew) output: mpsc::Sender<Output>,
    end: Option<oneshot::Sender<End>>,
}

impl Played {
    pub(in crate::crew) async fn say(&self, output: Output) {
        self.output.send(output).await.expect("the crew listens");
    }

    pub(in crate::crew) async fn started(&self, session: &str) {
        self.say(Output::Started {
            session: Some(session.into()),
            chat: None,
            host: None,
            model: None,
        })
        .await;
        self.say(Output::Activity {
            kind: CrewActivityKind::Thinking,
            text: None,
        })
        .await;
    }

    pub(in crate::crew) async fn turn_ended(&self, text: &str) {
        self.say(Output::TurnEnded {
            text: Some(text.into()),
        })
        .await;
    }

    pub(in crate::crew) async fn delivered(&self, id: &str) {
        self.say(Output::Delivered { id: id.into() }).await;
    }

    /// The next input, within a while.
    pub(in crate::crew) async fn heard(&mut self) -> Input {
        tokio::time::timeout(Duration::from_secs(3600), self.input.recv())
            .await
            .expect("the crew says something")
            .expect("the crew still holds the run")
    }

    /// The next message, and whether it interrupts.
    pub(in crate::crew) async fn message(&mut self) -> (String, String, bool) {
        match self.heard().await {
            Input::Message { message, interrupt } => (message.id, message.text, interrupt),
            other => panic!("not a message: {other:?}"),
        }
    }

    pub(in crate::crew) fn is_quiet(&mut self) -> bool {
        self.input.try_recv().is_err()
    }

    pub(in crate::crew) fn end(mut self, end: End) {
        let _ = self.end.take().unwrap().send(end);
    }
}

/// Places in a folder of the test, and merges it says.
#[derive(Default)]
pub(in crate::crew) struct Places {
    folder: Mutex<PathBuf>,
    /// Merging, cleaning and landing take a permit of it, when there is one.
    gate: Mutex<Option<Arc<Semaphore>>>,
    /// Whose Linux runs git.
    pub(in crate::crew) account: Mutex<Option<InstanceId>>,
    pub(in crate::crew) fails: Mutex<Option<String>>,
    pub(in crate::crew) merges: Mutex<Vec<Result<Merged, String>>>,
    pub(in crate::crew) landed: Mutex<Option<Landed>>,
    /// How far a goal's branch is ahead of the work branch, when not 1.
    pub(in crate::crew) ahead: Mutex<Option<u32>>,
    /// The commit a goal's branch is at, when not `b…`.
    pub(in crate::crew) at: Mutex<Option<String>>,
    /// How long git takes to say how a goal's branch stands.
    pub(in crate::crew) slow: Mutex<Duration>,
    /// Git does not say how a goal's branch stands.
    pub(in crate::crew) is_unclear: Mutex<bool>,
    pub(in crate::crew) cleaned: Mutex<Vec<(String, Keeping)>>,
    pub(in crate::crew) shared: Mutex<Vec<(String, TeamMemberRef)>>,
    /// How cleaning and sweeping end, when not well.
    pub(in crate::crew) cleans: Mutex<Option<Result<Cleaned, String>>>,
    pub(in crate::crew) sweeps: Mutex<Option<Result<Swept, String>>>,
    /// The tasks and goals that were swept.
    pub(in crate::crew) swept: Mutex<Vec<String>>,
    pub(in crate::crew) commits: Mutex<Committed>,
    pub(in crate::crew) committed: Mutex<Vec<String>>,
    /// The files every task is said to have changed.
    pub(in crate::crew) changed: Mutex<Vec<TeamChangedFile>>,
    /// The files some tasks are said to have changed, instead of `changed`.
    pub(in crate::crew) changed_by: Mutex<HashMap<String, Vec<TeamChangedFile>>>,
    /// Git never comes to say which files a task changed.
    pub(in crate::crew) is_looking: Mutex<bool>,
    /// The files every goal's branch is said to have changed that its tasks have not taken in.
    pub(in crate::crew) behind: Mutex<Vec<String>>,
    /// Where tasks' worktrees are said to stand, by task; the same mark for any other.
    pub(in crate::crew) marks: Mutex<HashMap<String, String>>,
    pub(in crate::crew) trees: super::trees::Script,
    /// The tasks whose branches hold work of their goal's that has not landed.
    pub(in crate::crew) unlanded: Mutex<Vec<String>>,
    /// Each task placed, with the commit its branch was to be made at, if any.
    pub(in crate::crew) placed: Mutex<Vec<(String, Option<String>)>>,
    /// Each worktree put at a commit.
    pub(in crate::crew) pinned: Mutex<Vec<(String, String)>>,
    /// The repository's branches besides `main`, which it is on.
    pub(in crate::crew) branches: Mutex<Vec<String>>,
}

impl Places {
    /// From now on merging, cleaning and landing wait for a permit of the answer.
    pub(in crate::crew) fn close_gate(&self) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(0));
        *self.gate.lock().unwrap() = Some(Arc::clone(&gate));
        gate
    }

    async fn pass_gate(&self) {
        let gate = self.gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.acquire().await.unwrap().forget();
        }
    }

    pub(in crate::crew) fn use_folder(&self, folder: &Path) {
        *self.folder.lock().unwrap() = folder.to_owned();
    }
}

impl Repos for Places {
    fn account(&self, _goal: GoalGit) -> BoxFuture<'_, Option<InstanceId>> {
        let account = *self.account.lock().unwrap();
        Box::pin(async move { account })
    }

    fn place(&self, goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Placed, String>> {
        Box::pin(async move {
            if let Some(problem) = self.fails.lock().unwrap().clone() {
                return Err(problem);
            }
            let root = self.folder.lock().unwrap().clone();
            self.placed
                .lock()
                .unwrap()
                .push((task.id.clone(), task.from.clone()));
            let is_own = task.workspace == cm_proto::CrewWorkspace::Own;
            let branch = format!("cm/{}", task.id);
            Ok(Placed {
                goal: GoalPlaced {
                    repository: Some(goal.folder.clone()),
                    branch: Some(format!("cm/goal/{}", goal.id)),
                    base: Some("a".repeat(40)),
                    work_branch: goal.placed.work_branch.clone().or(Some("main".into())),
                    worktree: None,
                },
                repository: PathBuf::from(&goal.folder),
                worktree: root.join(&task.id),
                branch: is_own.then_some(branch),
                base: is_own.then(|| "a".repeat(40)),
            })
        })
    }

    fn merge(&self, _goal: GoalGit, _task: TaskGit) -> BoxFuture<'_, Result<Merged, String>> {
        let next = self.merges.lock().unwrap().pop();
        Box::pin(async move {
            self.pass_gate().await;
            next.unwrap_or(Ok(Merged::Done {
                commit: "c".repeat(40),
                cleaned: Cleaned::GONE,
            }))
        })
    }

    fn clean(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        keeping: Keeping,
    ) -> BoxFuture<'_, Result<Cleaned, String>> {
        self.cleaned.lock().unwrap().push((task.id, keeping));
        let cleans = self.cleans.lock().unwrap().clone();
        Box::pin(async {
            self.pass_gate().await;
            cleans.unwrap_or(Ok(Cleaned::GONE))
        })
    }

    fn sweep(
        &self,
        goal: GoalGit,
        task: Option<(TaskGit, bool)>,
        still: Still,
    ) -> BoxFuture<'_, Result<Swept, String>> {
        let id = task.map_or(goal.id, |(task, _)| task.id);
        Box::pin(async move {
            self.pass_gate().await;
            if !still() {
                return Ok(Swept::NotNow);
            }
            self.swept.lock().unwrap().push(id);
            let sweeps = self.sweeps.lock().unwrap().clone();
            sweeps.unwrap_or(Ok(Swept::Cleaned(Cleaned::GONE)))
        })
    }

    fn commit(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        still: Still,
    ) -> BoxFuture<'_, Result<Committed, String>> {
        if still() {
            self.committed.lock().unwrap().push(task.id);
        }
        let committed = self.commits.lock().unwrap().clone();
        Box::pin(async move { Ok(committed) })
    }

    fn changes(
        &self,
        _goal: GoalGit,
        _task: TaskGit,
    ) -> BoxFuture<'_, Result<CrewChanges, String>> {
        Box::pin(async {
            Ok(CrewChanges {
                files: 1,
                insertions: 2,
                deletions: 3,
            })
        })
    }

    fn files(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        _urgency: Urgency,
    ) -> BoxFuture<'_, Result<Vec<TeamChangedFile>, String>> {
        let changed = match self.changed_by.lock().unwrap().get(&task.id) {
            Some(changed) => changed.clone(),
            None => self.changed.lock().unwrap().clone(),
        };
        let is_looking = *self.is_looking.lock().unwrap();
        Box::pin(async move {
            if is_looking {
                std::future::pending::<()>().await;
            }
            Ok(changed)
        })
    }

    fn behind(&self, _goal: GoalGit, _task: TaskGit) -> BoxFuture<'_, Result<Vec<String>, String>> {
        let behind = self.behind.lock().unwrap().clone();
        Box::pin(async move { Ok(behind) })
    }

    fn pin(
        &self,
        _goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> BoxFuture<'_, Result<(), String>> {
        self.pinned.lock().unwrap().push((task.id, commit));
        Box::pin(async { Ok(()) })
    }

    fn mark(&self, _goal: GoalGit, task: TaskGit) -> BoxFuture<'_, Result<Option<String>, String>> {
        let mark = self.marks.lock().unwrap().get(&task.id).cloned();
        // A mark starting `!` says git could not read the worktree.
        Box::pin(async move {
            match mark {
                Some(mark) if mark.starts_with('!') => Err(mark),
                mark => Ok(Some(mark.unwrap_or_default())),
            }
        })
    }

    fn standing(&self, _goal: GoalGit) -> BoxFuture<'_, Result<Option<Standing>, String>> {
        let ahead = self.ahead.lock().unwrap().unwrap_or(1);
        let at = self.at.lock().unwrap().clone();
        let slow = *self.slow.lock().unwrap();
        let is_unclear = *self.is_unclear.lock().unwrap();
        Box::pin(async move {
            if !slow.is_zero() {
                tokio::time::sleep(slow).await;
            }
            if is_unclear {
                return Ok(None);
            }
            Ok(Some(Standing {
                into: "main".into(),
                ahead,
                commit: at.unwrap_or_else(|| "b".repeat(40)),
            }))
        })
    }

    fn land(&self, _goal: GoalGit) -> BoxFuture<'_, Result<Landed, String>> {
        let landed = self.landed.lock().unwrap().clone();
        Box::pin(async move {
            self.pass_gate().await;
            landed.ok_or_else(|| "nothing said how it lands".to_owned())
        })
    }

    fn identity(
        &self,
        _goal: GoalGit,
        _worktree: PathBuf,
        _worker: TeamMemberRef,
        member: String,
    ) -> BoxFuture<'_, Vec<(String, String)>> {
        Box::pin(async move { vec![("GIT_AUTHOR_NAME".into(), member)] })
    }

    fn share(
        &self,
        _goal: GoalGit,
        _repository: PathBuf,
        worker: TeamMemberRef,
        _leader: Option<InstanceId>,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<(), String>> {
        self.shared.lock().unwrap().push((task.id, worker));
        Box::pin(async { Ok(()) })
    }

    fn holds_unlanded(
        &self,
        _from: GoalGit,
        _to: GoalGit,
        task: TaskGit,
    ) -> BoxFuture<'_, Result<bool, String>> {
        let holds = self.unlanded.lock().unwrap().contains(&task.id);
        Box::pin(async move { Ok(holds) })
    }

    fn branches(
        &self,
        _folder: String,
        _folders: Vec<String>,
    ) -> BoxFuture<'_, Result<Option<CrewBranches>, String>> {
        let mut branches = vec!["main".to_owned()];
        branches.extend(self.branches.lock().unwrap().iter().cloned());
        Box::pin(async move {
            Ok(Some(CrewBranches {
                current: Some("main".into()),
                branches,
            }))
        })
    }
}

/// What the lead step was asked.
#[derive(Default)]
pub(in crate::crew) struct Leads {
    pub(in crate::crew) woken: Mutex<Vec<String>>,
    pub(in crate::crew) asked: Mutex<Vec<String>>,
    pub(in crate::crew) pictures: Mutex<Vec<Image>>,
    /// The first message of each goal it started.
    pub(in crate::crew) firsts: Mutex<Vec<(String, String)>>,
    /// Starting a goal fails.
    pub(in crate::crew) refuses_start: AtomicBool,
    /// Who leads which goal now.
    pub(in crate::crew) led: Mutex<Vec<(TeamMemberRef, String)>>,
}

impl Leads {
    fn ask(&self, what: &str, goal: &str) {
        self.asked.lock().unwrap().push(format!("{what} {goal}"));
    }
}

impl LeadSteps for Leads {
    fn news(&self, goal: &str) {
        self.woken.lock().unwrap().push(goal.to_owned());
    }

    fn start<'a>(
        &'a self,
        goal: &'a str,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        self.ask("start", goal);
        self.firsts.lock().unwrap().push((goal.to_owned(), text));
        self.pictures.lock().unwrap().extend(pictures);
        if self.refuses_start.load(Ordering::SeqCst) {
            return Box::pin(async { Err(ApiError::internal("the first message was not kept")) });
        }
        Box::pin(async { Ok(()) })
    }

    fn open<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        self.ask("open", goal);
        Box::pin(async { Ok(()) })
    }

    fn open_for_plugin<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        self.ask("open_for_plugin", goal);
        Box::pin(async { Ok(()) })
    }

    fn say<'a>(
        &'a self,
        goal: &'a str,
        _key: String,
        text: String,
        pictures: Vec<Image>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        self.ask(&format!("say {text}"), goal);
        self.pictures.lock().unwrap().extend(pictures);
        Box::pin(async { Ok(()) })
    }

    fn interrupt<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()> {
        self.ask("interrupt", goal);
        Box::pin(async {})
    }

    fn archive(&self, goal: &str) {
        self.ask("archive", goal);
    }

    fn end<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, ()> {
        self.ask("end", goal);
        Box::pin(async {})
    }

    fn recheck(&self) {}

    fn try_again(&self, worker: &TeamMemberRef) {
        let name = match worker {
            TeamMemberRef::Account(account) => account.to_string(),
            worker => worker.key(),
        };
        self.ask("try_again", &name);
    }

    fn leading(&self, worker: &TeamMemberRef) -> Vec<String> {
        let led = self.led.lock().unwrap();
        let own = led.iter().filter(|(lead, _)| lead == worker);
        own.map(|(_, goal)| goal.clone()).collect()
    }
}
