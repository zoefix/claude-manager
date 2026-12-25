//! One run of an engine on a task (`docs/crew.md`〈執行〉): getting its place ready, starting or
//! resuming its conversation, and following it until it ends.

mod agents;
#[cfg(test)]
mod agents_tests;
mod busy;
mod end;
pub(in crate::crew) mod held;
mod output;
mod posts;
#[cfg(test)]
mod posts_tests;
mod remind;
pub(super) mod report;
mod signs;
mod turn;

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    CrewActivity, CrewActivityKind, CrewEventKind, CrewSpeaker, CrewTaskState, TeamMemberRef,
};
use jiff::Timestamp;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub(in crate::crew) use self::agents::{Agents, of_panel};
pub(in crate::crew) use self::end::BACKOFF;
use super::Crew;
use super::board::{Run, Stage, Task};
use super::engine::{End, Engine, Input, Message, RunSpec, Start, ToolsGrant};
use super::git::Placed;
use super::prompt;

/// How long a run whose task is settled goes on, and while someone watches it.
pub(super) const GRACE: Duration = Duration::from_secs(60);
pub(super) const WATCHED_GRACE: Duration = Duration::from_secs(30 * 60);
/// How long a run told to end may take before its handle is dropped.
/// The longest an engine takes: a turn and a program of an account's that end in good order,
/// and its host going.
const ENDING: Duration = Duration::from_secs(45);
const INPUTS: usize = 64;
const OUTPUTS: usize = 256;

/// What a resumed conversation is told when nobody said anything to it.
pub(super) const CONTINUE: &str = "Continue where you left off.";

impl Crew {
    /// Lets an admitted task go on: in the run that still goes, else in a new one.
    pub(super) async fn launch(self: &Arc<Self>, id: &str) {
        let has_run = self
            .state()
            .tasks
            .get(id)
            .is_some_and(|task| task.usable_run().is_some());
        self.edit(id, |task| {
            if !std::mem::take(&mut task.live.is_retry) {
                task.live.is_nudged = false;
                task.live.reported = None;
            }
        });
        if has_run {
            self.edit(id, |task| {
                if let Some(run) = &mut task.live.run {
                    run.settled = None;
                }
            });
            self.set_activity(id, CrewActivityKind::Thinking, None);
            self.keep(id).await;
            self.note(id, CrewEventKind::Resumed, None, None).await;
            self.deliver_held(id, false).await;
            return;
        }
        self.set_activity(id, CrewActivityKind::Starting, None);
        self.keep(id).await;
        self.start_run(id);
    }

    /// Starts a run on a working task that has none.
    pub(super) fn start_run(self: &Arc<Self>, id: &str) {
        let Some(engine) = self.engine() else {
            return;
        };
        let (input, inputs) = mpsc::channel(INPUTS);
        let run = {
            let mut state = self.state();
            state.next_run += 1;
            let run = state.next_run;
            let Some(sign_in) = state.tasks.get(id).map(|task| state.sign_in(task)) else {
                return;
            };
            let Some(task) = state.tasks.get_mut(id) else {
                return;
            };
            if task.state != CrewTaskState::Working || task.live.run.is_some() {
                return;
            }
            task.live.retry_at = None;
            task.live.run = Some(Run {
                id: run,
                input,
                began: Instant::now(),
                sign_in,
                is_started: false,
                is_accepted: false,
                session: None,
                is_in_turn: true,
                is_ending: false,
                is_replaced: false,
                is_watched: false,
                settled: None,
                chat: None,
                host: None,
                poke: Arc::default(),
            });
            run
        };
        self.agents_of_run(id);
        let crew = Arc::clone(self);
        let id = id.to_owned();
        self.spawn(async move { crew.follow_run(&id, run, engine, inputs).await });
    }

    async fn follow_run(
        self: &Arc<Self>,
        id: &str,
        run: u64,
        engine: Arc<dyn Engine>,
        inputs: mpsc::Receiver<Input>,
    ) {
        let end = match self.spec_for(id, run).await {
            Ok(spec) => self.supervise(id, run, engine, spec, inputs).await,
            Err(detail) => End::CannotStart { detail },
        };
        self.run_ended(id, run, end).await;
    }

    /// Everything the run needs, with its place made ready.
    async fn spec_for(self: &Arc<Self>, id: &str, run: u64) -> Result<RunSpec, String> {
        self.scratch.until_cleared(id).await;
        let task = self
            .state()
            .tasks
            .get(id)
            .cloned()
            .ok_or("the task is gone")?;
        let is_again = task.worktree.is_some();
        self.notice_handoffs(id).await;
        let placed = self.place(&task).await?;
        // Where its turns start from, now that its worktree is there.
        self.notice_start(id);
        self.share_with(&task, &placed.repository).await?;
        let token = self.grants.grant_task(id, &task.worker).ok_or(
            "this computer gave Claude Manager no randomness to secure the task's tools with",
        )?;
        let texts = {
            let wanted = id.to_owned();
            self.store
                .call(move |store| store.crew_task_texts(&wanted))
                .await
                .map_err(|error| error.message)?
        };
        let (spec, report) = texts.unwrap_or_default();
        // What a conversation that takes the task over reads, else its latest report.
        let report = self.takeover_text(id).await.or(report);
        let language = self.persons_language();
        let board = self.board_brief(id).await;
        let (instructions, start, carried) = {
            let mut state = self.state();
            if let Some(task) = state
                .tasks
                .get_mut(id)
                .filter(|task| task.session.is_none())
            {
                for message in task
                    .live
                    .unread
                    .iter_mut()
                    .filter(|message| !message.has_images)
                {
                    message.stage = Stage::InPrompt;
                }
            }
            let task = state.tasks.get(id).ok_or("the task is gone")?;
            if task.usable_run().map(|run| run.id) != Some(run) {
                return Err("the run was ended before it began".into());
            }
            let about = prompt::About {
                task,
                card: state.card(task),
                placed: &placed,
                is_agent: matches!(task.worker, TeamMemberRef::Agent(_)),
                program: match &task.worker {
                    TeamMemberRef::Agent(agent) => {
                        state.agents.get(agent).and_then(|reading| reading.kind)
                    }
                    TeamMemberRef::Account(_)
                    | TeamMemberRef::Codex(_)
                    | TeamMemberRef::Unknown => None,
                },
                is_again,
                member_commands: state
                    .project(&task.project)
                    .map_or(&[], |project| &project.view.member_commands),
                member_read_folders: state
                    .project(&task.project)
                    .map_or(&[], |project| &project.view.member_read_folders),
                language,
                board: state
                    .project(&task.project)
                    .map_or(cm_proto::CrewBoardMode::Off, |project| project.view.board),
            };
            let instructions = prompt::instructions(&about);
            let start = match &task.session {
                Some(session) => Start::Resume {
                    session: session.clone(),
                    message: None,
                },
                None => Start::Fresh {
                    prompt: prompt::with_board(
                        prompt::first(&about, &spec, report.as_deref()),
                        board.as_deref(),
                    ),
                },
            };
            let carried: Vec<String> = task
                .live
                .unread
                .iter()
                .filter(|message| message.stage == Stage::InPrompt)
                .map(|message| message.id.clone())
                .collect();
            (instructions, start, carried)
        };
        let start = match start {
            Start::Resume { session, .. } => {
                let mut message = self.resume_message(id).await;
                message.text = prompt::with_board(message.text, board.as_deref());
                Start::Resume {
                    session,
                    message: Some(message),
                }
            }
            fresh @ Start::Fresh { .. } => fresh,
        };
        let tier = self.tier_for(&task).await;
        let engine = {
            let state = self.state();
            state.engine_of(&task)
        };
        let goal = self.goal_git(&task.goal).map_err(|error| error.message)?;
        let env = self
            .repos
            .identity(
                goal,
                placed.worktree.clone(),
                task.worker.clone(),
                task.member_name.clone(),
            )
            .await;
        let is_resumed = matches!(start, Start::Resume { .. });
        let what = if is_resumed {
            CrewEventKind::Resumed
        } else {
            CrewEventKind::Started
        };
        self.note(id, what, None, Some(task.worker_name.clone()))
            .await;
        Ok(RunSpec {
            task: task.id,
            goal: task.goal,
            project: task.project,
            title: task.title,
            worker: task.worker,
            worktree: placed.worktree,
            model: task.model,
            effort: task.effort,
            tier,
            engine,
            instructions,
            start,
            carried,
            tools: ToolsGrant { token },
            env,
        })
    }

    /// What a resumed conversation reads first: the oldest message it has not read, else to go
    /// on.
    async fn resume_message(&self, id: &str) -> Message {
        let first = self
            .edit(id, |task| {
                // 駕駛員's and the person's words before the board's digest.
                let at = task
                    .live
                    .unread
                    .iter()
                    .position(|message| message.stage != Stage::Sent && message.board.is_none())
                    .or_else(|| {
                        task.live
                            .unread
                            .iter()
                            .position(|message| message.stage != Stage::Sent)
                    });
                at.and_then(|at| task.live.unread.get_mut(at))
                    .map(|message| {
                        message.stage = Stage::Sent;
                        message.clone()
                    })
            })
            .flatten();
        match first {
            Some(unread) => self.message_of(&unread).await,
            None => Message {
                id: super::messages::message_id(),
                from: CrewSpeaker::Lead,
                text: CONTINUE.to_owned(),
                images: Vec::new(),
            },
        }
    }

    /// The task's worktree (or its goal's), made when it is not there.
    async fn place(&self, task: &Task) -> Result<Placed, String> {
        let goal = self.goal_git(&task.goal).map_err(|error| error.message)?;
        let placed = self
            .repos
            .place(goal, super::git::TaskGit::of(task))
            .await?;
        self.goal_placed(&task.goal, &placed.goal).await;
        let (branch, base, worktree) = (
            placed.branch.clone(),
            placed.base.clone(),
            placed.worktree.display().to_string(),
        );
        self.edit(&task.id, |task| {
            task.branch = branch;
            task.base = base;
            task.worktree = Some(worktree);
        });
        self.keep(&task.id).await;
        // Its first start may have brought the work branch into the goal's.
        if task.branch.is_none() && placed.branch.is_some() {
            self.count_ahead(&task.goal).await;
        }
        Ok(placed)
    }

    /// Counts again how far the goal is ahead, when that changed: the work branch brought into a
    /// goal's branch with work of its own adds a merge.
    async fn count_ahead(&self, goal: &str) {
        let landing = self
            .state()
            .goals
            .get(goal)
            .and_then(|found| found.landing.clone());
        let Some(landing) = landing.filter(|landing| landing.ahead > 0) else {
            return;
        };
        let Ok(git) = self.goal_git(goal) else {
            return;
        };
        if let Ok(Some(standing)) = self.repos.standing(git).await
            && (standing.into != landing.into || standing.ahead != landing.ahead)
        {
            self.goal_changed(goal).await;
        }
    }

    /// Follows the run until it ends, ending it once its task needs it no more.
    async fn supervise(
        self: &Arc<Self>,
        id: &str,
        run: u64,
        engine: Arc<dyn Engine>,
        spec: RunSpec,
        inputs: mpsc::Receiver<Input>,
    ) -> End {
        let (outputs, mut output) = mpsc::channel(OUTPUTS);
        let Some(poke) = self.poke_of(id, run) else {
            return End::Stopped;
        };
        let mut work = tokio::spawn(async move { engine.run(spec, inputs, outputs).await });
        let mut is_open = true;
        // The task went from under the run (its project, everything): it ends soon.
        let mut gone: Option<Instant> = None;
        loop {
            let deadline = if self.poke_of(id, run).is_some() {
                self.deadline(id, run)
            } else {
                Some(*gone.get_or_insert_with(|| Instant::now() + ENDING))
            };
            tokio::select! {
                biased;
                said = output.recv(), if is_open => match said {
                    Some(said) => self.heard(id, run, said).await,
                    None => is_open = false,
                },
                ended = &mut work => {
                    while let Ok(said) = output.try_recv() {
                        self.heard(id, run, said).await;
                    }
                    return ended.unwrap_or_else(|error| {
                        tracing::error!(task = id, %error, "a run of the crew failed inside Claude Manager");
                        End::Exited { detail: "its run failed inside Claude Manager".into() }
                    });
                }
                () = poke.notified() => {}
                () = at(deadline) => {
                    if gone.is_some() {
                        work.abort();
                    } else {
                        self.deadline_passed(id, run, &work);
                    }
                }
            }
        }
    }

    fn poke_of(&self, id: &str, run: u64) -> Option<Arc<tokio::sync::Notify>> {
        let state = self.state();
        let found = state.tasks.get(id)?.live.run.as_ref()?;
        (found.id == run).then(|| Arc::clone(&found.poke))
    }

    /// When the run is told to end (or, told already, is let go of).
    fn deadline(&self, id: &str, run: u64) -> Option<Instant> {
        let state = self.state();
        let task = state.tasks.get(id)?;
        let run = task.live.run.as_ref().filter(|found| found.id == run)?;
        let settled = run.settled?;
        if run.is_ending {
            return Some(settled + ENDING);
        }
        // A question its program holds open is lost with the program.
        let grace = if run.is_watched || task.live.is_held_open {
            WATCHED_GRACE
        } else {
            GRACE
        };
        Some(settled + grace)
    }

    fn deadline_passed(&self, id: &str, run: u64, work: &tokio::task::JoinHandle<End>) {
        let is_ending = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .and_then(|task| task.live.run.as_ref())
                .filter(|found| found.id == run)
                .is_some_and(|run| run.is_ending)
        };
        if is_ending {
            tracing::warn!(task = id, "a run did not end when told to; it is let go of");
            work.abort();
        } else {
            self.tell_to_end(id);
        }
    }

    /// Tells the task's run to end now; its conversation stays.
    pub(super) fn tell_to_end(&self, id: &str) {
        let input = self
            .edit(id, |task| {
                let run = task.live.run.as_mut().filter(|run| !run.is_ending)?;
                run.is_ending = true;
                run.settled = Some(Instant::now());
                run.poke.notify_one();
                Some(run.input.clone())
            })
            .flatten();
        if let Some(input) = input {
            // A run that has not begun reads it first; one whose inbox is full is let go of
            // once its time is up.
            let _ = input.try_send(Input::Stop);
        }
    }

    /// Ends the task's run and waits for it, at most a little longer than a run may take;
    /// whether it ended.
    pub(super) async fn end_run(&self, id: &str) -> bool {
        self.tell_to_end(id);
        let deadline = Instant::now() + ENDING + Duration::from_secs(5);
        while Instant::now() < deadline {
            let is_running = self
                .state()
                .tasks
                .get(id)
                .is_some_and(|task| task.live.run.is_some());
            if !is_running {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    pub(super) fn set_activity(&self, id: &str, kind: CrewActivityKind, text: Option<String>) {
        let has_changed = self.edit(id, |task| {
            let is_same = task
                .live
                .activity
                .as_ref()
                .is_some_and(|now| now.kind == kind && now.text == text);
            if is_same || task.state != CrewTaskState::Working {
                return false;
            }
            task.live.activity = Some(CrewActivity {
                kind,
                text,
                since: Timestamp::now(),
            });
            true
        });
        if has_changed == Some(true) {
            self.publish_activity(id);
        }
    }
}

async fn at(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
