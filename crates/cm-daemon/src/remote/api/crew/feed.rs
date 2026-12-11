//! 協作's streams for one session: its changes while the phone watches, and the transcripts of
//! the tasks it follows. Changes are kept by what they are of, each the latest, so that a phone
//! that does not keep up loses none: one of each thing goes at most once a second, and while too
//! much waits in the channel they stay here. What was said while the pages of an overview were
//! read, which show things as they were when the first was asked for, is said again after the
//! last.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_proto::{Event, TeamTranscriptQuery};
use cm_remote::api::limits::{CREW_EVENT_INTERVAL, MAX_LAG_BYTES};
use cm_remote::api::{CrewChange, CrewTaskEvents, CrewWorker, CrewWorkerRef};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::fit;
use crate::remote::api::session::Given;
use crate::remote::api::work::Work;
use crate::remote::crew::Crews;
use crate::remote::crew::view::{Titles, View};
use crate::remote::service::Wake;

/// Things that wait to be said; past it the phone reads the overview again instead.
const MAX_HELD: usize = 4000;
/// Batches of transcripts that wait; past it they go out as one to fetch.
const MAX_BATCHES: usize = 64;
/// How often a crew that cannot be read yet is looked at again.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);
/// What is said again after an overview is not kept longer than this: its pages were given up.
const OVERVIEW_READ: std::time::Duration = std::time::Duration::from_secs(60);

pub(super) enum Sayings {
    Change(CrewChange),
    Task(CrewTaskEvents),
}

/// What a change is of; in the order they are said.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key {
    Reload,
    Pause,
    Project(String),
    Worker(CrewWorkerRef),
    Goal(String),
    Task(String),
    Lineup(String),
    Handbook(String),
    Inbox(String),
    Watch(String),
    Job(String),
    /// A thread of a goal's board.
    Thread(String),
    /// Only a goal's board budget.
    Budget(String),
}

type Changes = BTreeMap<Key, CrewChange>;

#[derive(Default)]
struct State {
    is_watching: bool,
    followed: HashSet<String>,
    /// Since the last second.
    pending: Changes,
    ready: Changes,
    batches: VecDeque<CrewTaskEvents>,
    /// Said since an overview was asked for whose pages are still read.
    said: Option<(Instant, Changes)>,
    workers: Option<HashMap<CrewWorkerRef, CrewWorker>>,
    /// As the crew last told them.
    told_workers: Vec<cm_proto::CrewWorker>,
}

pub(super) struct Feed {
    state: Arc<Mutex<State>>,
    task: AbortHandle,
}

fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
    // Plain values; whole after any panic.
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Feed {
    pub(super) fn start(crews: &Arc<dyn Crews>, work: &mut Work, wake: Wake, given: Given) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let events = crews.events();
        let following = follow(Arc::clone(crews), events, Arc::clone(&state), wake, given);
        let task = work.spawn(following);
        Self { state, task }
    }

    pub(super) fn stop(self) {
        self.task.abort();
    }

    pub(super) fn is_idle(&self) -> bool {
        let state = locked(&self.state);
        !state.is_watching && state.followed.is_empty()
    }

    pub(super) fn watch(&mut self) {
        locked(&self.state).is_watching = true;
    }

    pub(super) fn unwatch(&mut self) {
        let mut state = locked(&self.state);
        if state.is_watching {
            *state = State {
                followed: std::mem::take(&mut state.followed),
                batches: std::mem::take(&mut state.batches),
                ..State::default()
            };
        }
    }

    pub(super) fn follow(&mut self, task: &str) {
        locked(&self.state).followed.insert(task.to_owned());
    }

    pub(super) fn unfollow(&mut self, task: &str) {
        let mut state = locked(&self.state);
        state.followed.remove(task);
        state.batches.retain(|batch| batch.task != task);
    }

    /// Only the tasks the dispatcher still has a stream for.
    pub(super) fn keep_following(&mut self, is_followed: impl Fn(&str) -> bool) {
        let mut state = locked(&self.state);
        state.followed.retain(|task| is_followed(task));
        let State {
            followed, batches, ..
        } = &mut *state;
        batches.retain(|batch| followed.contains(&batch.task));
    }

    pub(super) fn begin_overview(&mut self) {
        let mut state = locked(&self.state);
        if state.is_watching {
            state.said = Some((Instant::now(), Changes::new()));
        }
    }

    /// Its last page goes out: what was said meanwhile follows, each as it last was.
    pub(super) fn end_overview(&mut self) {
        let mut state = locked(&self.state);
        if let Some((_, said)) = state.said.take() {
            for (key, change) in said {
                if !state.pending.contains_key(&key) {
                    state.ready.entry(key).or_insert(change);
                }
            }
        }
    }

    /// What to say now, with `queued` bytes already waiting in the channel.
    pub(super) fn take(&mut self, queued: usize) -> Vec<Sayings> {
        let mut state = locked(&self.state);
        let mut sayings: Vec<Sayings> = state.batches.drain(..).map(Sayings::Task).collect();
        let mut queued = queued;
        while queued < MAX_LAG_BYTES {
            let Some((key, change)) = state.ready.pop_first() else {
                break;
            };
            queued = queued.saturating_add(fit::len(&change));
            let is_read = state
                .said
                .as_ref()
                .is_some_and(|(since, _)| since.elapsed() > OVERVIEW_READ);
            if is_read {
                state.said = None;
            }
            if let Some((_, said)) = &mut state.said {
                said.insert(key, change.clone());
            }
            sayings.push(Sayings::Change(change));
        }
        sayings
    }
}

impl State {
    fn hold(&mut self, key: Key, change: CrewChange) {
        if self.pending.len() + self.ready.len() >= MAX_HELD && !self.pending.contains_key(&key) {
            self.reload();
            return;
        }
        self.pending.insert(key, change);
    }

    /// Too much to say: the phone reads all of it again.
    fn reload(&mut self) {
        self.pending.clear();
        self.ready.clear();
        self.pending.insert(Key::Reload, CrewChange::Reload);
        self.workers = None;
    }

    /// What is of a project that went is not said any more.
    fn forget_project(&mut self, project: &str) {
        let is_other = |change: &CrewChange| match change {
            CrewChange::Goal { goal } => goal.project != project,
            CrewChange::Task { task } => task.project != project,
            CrewChange::Lineup { lineup } => lineup.project != project,
            CrewChange::Handbook { project: of, .. }
            | CrewChange::Inbox { project: of }
            | CrewChange::Watch { project: of }
            | CrewChange::Job { project: of } => of != project,
            CrewChange::Board { board } => board.project != project,
            _ => true,
        };
        self.pending.retain(|_, change| is_other(change));
        self.ready.retain(|_, change| is_other(change));
        if let Some((_, said)) = &mut self.said {
            said.retain(|_, change| is_other(change));
        }
    }

    /// The workers that differ from what was last said of them; the first time, each.
    fn say_workers(&mut self, view: &View) {
        let now: HashMap<CrewWorkerRef, CrewWorker> = self
            .told_workers
            .iter()
            .map(|worker| {
                let worker = view.worker(worker);
                (worker.worker.clone(), worker)
            })
            .collect();
        let before = self.workers.replace(now.clone()).unwrap_or_default();
        for (key, worker) in &now {
            if before.get(key) != Some(worker) {
                let worker = Box::new(worker.clone());
                self.hold(Key::Worker(key.clone()), CrewChange::Worker { worker });
            }
        }
        for key in before.into_keys() {
            if !now.contains_key(&key) {
                let change = CrewChange::WorkerRemoved {
                    worker: key.clone(),
                };
                self.hold(Key::Worker(key), change);
            }
        }
    }

    fn batch(&mut self, batch: CrewTaskEvents) {
        if self.batches.len() >= MAX_BATCHES {
            // One to fetch stands for those that wait.
            self.batches.retain(|waiting| waiting.task != batch.task);
            self.batches.push_back(to_fetch(&batch.task, batch.to));
        } else {
            self.batches.push_back(batch);
        }
    }

    /// Takes in what an event tells; whether something is to go out at once.
    fn heard(&mut self, event: Event, view: &View, titles: &Titles) -> bool {
        if let Event::CrewTaskEvents(events) = &event {
            if !self.followed.contains(&events.job) {
                return false;
            }
            match view.crew.open_view(&events.job) {
                Some(task) => self.batch(view.task_events(events, &view.places_of(&task))),
                // Closed meanwhile: the phone fetches it, with the places it names.
                None => self.batch(to_fetch(&events.job, events.next)),
            }
            return true;
        }
        if !self.is_watching {
            return false;
        }
        match event {
            Event::CrewProject(project) => self.hold(
                Key::Project(project.id.clone()),
                CrewChange::Project {
                    project: Box::new(view.project(&project)),
                },
            ),
            Event::CrewProjectRemoved(removed) => {
                self.forget_project(&removed.id);
                self.hold(
                    Key::Project(removed.id.clone()),
                    CrewChange::ProjectRemoved {
                        project: removed.id,
                    },
                );
            }
            Event::CrewGoal(goal) => self.hold(
                Key::Goal(goal.id.clone()),
                CrewChange::Goal {
                    goal: Box::new(view.goal(&goal)),
                },
            ),
            Event::CrewTask(task) => self.hold(
                Key::Task(task.id.clone()),
                CrewChange::Task {
                    task: Box::new(view.task(&task)),
                },
            ),
            Event::CrewLineup(lineup) => self.hold(
                Key::Lineup(lineup.id.clone()),
                CrewChange::Lineup {
                    lineup: Box::new(view.lineup(&lineup)),
                },
            ),
            Event::CrewPauseState(state) => self.hold(
                Key::Pause,
                CrewChange::Pause {
                    pause: crate::remote::crew::view::pause(state),
                },
            ),
            Event::CrewHandbook(handbook) => {
                // The project says when it changed too.
                let projects = view.crew.projects();
                if let Some(project) = projects.iter().find(|one| one.id == handbook.project) {
                    let project = Box::new(view.project(project));
                    self.hold(
                        Key::Project(handbook.project.clone()),
                        CrewChange::Project { project },
                    );
                }
                self.hold(
                    Key::Handbook(handbook.project.clone()),
                    CrewChange::Handbook {
                        project: handbook.project,
                        updated_at: handbook.updated_at,
                        by: handbook.by.map(crate::remote::crew::view::words::actor),
                    },
                );
            }
            Event::CrewWorkers(workers) => {
                self.told_workers = workers;
                self.say_workers(view);
            }
            // Only that they changed: a phone with `crew2` reads them again.
            Event::CrewInbox(inbox) if view.crew2 => self.hold(
                Key::Inbox(inbox.project.clone()),
                CrewChange::Inbox {
                    project: inbox.project,
                },
            ),
            Event::CrewWatch(watch) if view.crew2 => self.hold(
                Key::Watch(watch.project.clone()),
                CrewChange::Watch {
                    project: watch.project,
                },
            ),
            Event::CrewJob(job) if view.crew2 => self.hold(
                Key::Job(job.project.clone()),
                CrewChange::Job {
                    project: job.project,
                },
            ),
            // `crew4`: each thread that changed on its own, as `crew.thread` gives it.
            Event::CrewBoard(change) if view.crew4 => {
                for mut said in view.board_changes(&change, titles) {
                    let key = match said.threads.pop() {
                        Some(thread) => {
                            let thread = super::fourth::fit_thread(thread);
                            let key = Key::Thread(thread.id.clone());
                            said.threads.push(thread);
                            key
                        }
                        None => Key::Budget(said.goal.clone()),
                    };
                    self.hold(
                        key,
                        CrewChange::Board {
                            board: Box::new(said),
                        },
                    );
                }
            }
            // Which sign-in an account works with may have changed.
            Event::InstanceChanged(_) | Event::InstanceStatus(_) if self.workers.is_some() => {
                self.say_workers(view);
            }
            _ => {}
        }
        false
    }
}

/// Nothing but where a task's transcript stands: a phone that is not there fetches what it lacks.
fn to_fetch(task: &str, next: u64) -> CrewTaskEvents {
    CrewTaskEvents {
        task: task.to_owned(),
        events: Vec::new(),
        from: next,
        to: next,
    }
}

/// Where the transcripts of `tasks` stand, for a phone that may have missed some of them.
async fn stand(view: &View, tasks: Vec<String>) -> Vec<CrewTaskEvents> {
    let mut standing = Vec::with_capacity(tasks.len());
    for job in tasks {
        let latest = TeamTranscriptQuery {
            job,
            after: None,
            before: None,
            limit: Some(1),
        };
        // One that is gone has none.
        if let Ok(transcript) = view.crew.transcript(latest).await {
            standing.push(to_fetch(&transcript.job, transcript.next));
        }
    }
    standing
}

async fn follow(
    crews: Arc<dyn Crews>,
    mut events: broadcast::Receiver<Event>,
    state: Arc<Mutex<State>>,
    wake: Wake,
    given: Given,
) {
    let mut last = None::<Instant>;
    let mut flush_at = None::<Instant>;
    let mut view = crews.view().ok();
    loop {
        let look_at = view.is_none().then(|| Instant::now() + LOOK_AGAIN);
        let mut missed = Vec::new();
        tokio::select! {
            event = events.recv() => {
                // What `computer.get` gave may change while the phone watches.
                if let Some(view) = &mut view {
                    view.see(super::sight_of(&given));
                }
                // The titles of the tasks a board change names, closed ones too, are read first.
                let titles = match (&event, &view) {
                    (Ok(Event::CrewBoard(change)), Some(view)) if view.crew4 => {
                        view.titles(change.threads.iter().flat_map(|thread| &thread.posts)).await
                    }
                    _ => Titles::new(),
                };
                let mut state = locked(&state);
                let is_due = match (event, &view) {
                    (Ok(event), Some(view)) => state.heard(event, view, &titles),
                    // All of it is read again once it can be.
                    (Ok(_), None) => false,
                    (Err(broadcast::error::RecvError::Lagged(_)), _) => {
                        if state.is_watching {
                            state.reload();
                        }
                        missed.extend(state.followed.iter().cloned());
                        false
                    }
                    (Err(broadcast::error::RecvError::Closed), _) => return,
                };
                if is_due {
                    wake.wake();
                }
            }
            () = sleep_until(flush_at) => {
                flush_at = None;
                last = Some(Instant::now());
                let mut state = locked(&state);
                let pending = std::mem::take(&mut state.pending);
                state.ready.extend(pending);
                wake.wake();
            }
            () = sleep_until(look_at) => {}
        }
        if let Some(view) = view.as_ref().filter(|_| !missed.is_empty()) {
            let standing = stand(view, missed).await;
            let mut state = locked(&state);
            for batch in standing {
                if state.followed.contains(&batch.task) {
                    state.batch(batch);
                }
            }
            wake.wake();
        }
        if view.is_none() {
            view = crews.view().ok();
            let mut state = locked(&state);
            if view.is_some() && state.is_watching {
                state.reload();
            }
        }
        if flush_at.is_none() && !locked(&state).pending.is_empty() {
            let now = Instant::now();
            let soonest = last.map_or(now, |last| last + CREW_EVENT_INTERVAL);
            flush_at = Some(soonest.max(now));
        }
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
