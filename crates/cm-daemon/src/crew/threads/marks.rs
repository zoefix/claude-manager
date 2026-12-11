//! What the board keeps at hand and tells: task marks, the threads that wait for 駕駛員 or the
//! person (the inbox, the handover page), the pinned decisions, and the `crew.board` event.

use std::collections::BTreeSet;

use cm_proto::{CrewBoardChange, CrewPost, CrewTaskBoard, CrewThread, CrewThreadState, Event};
use cm_store::CrewThreadRecord;
use jiff::Timestamp;

use super::PersonThread;
use super::record::{post_view, state_of, thread_view};
use crate::crew::goals::Goal;
use crate::crew::{Crew, State};

const MAX_PERSON_TEXT_CHARS: usize = 500;
/// Threads passed up that the handover page and the open list get, the latest first.
const MAX_PASSED: u32 = 50;

/// A thread that waits for 駕駛員 or the person, as the inbox needs it.
#[derive(Debug, Clone)]
pub(in crate::crew) struct Waiting {
    thread: String,
    task: Option<String>,
    text: String,
    at: Timestamp,
    is_for_you: bool,
}

impl State {
    /// Whether the goal's 駕駛員 cannot take up what is passed to it now: it waits for a lead,
    /// the person stopped it, or everything is paused.
    fn lead_cannot_run(&self, goal: &Goal) -> bool {
        goal.waiting.is_some() || goal.news_waits || self.paused.is_some()
    }

    /// The goal's threads that wait for the person, oldest first.
    pub(crate) fn threads_for_person(&self, goal: &Goal) -> Vec<PersonThread> {
        let lead_cannot_run = self.lead_cannot_run(goal);
        self.board
            .waiting
            .get(&goal.id)
            .into_iter()
            .flatten()
            .filter(|waiting| waiting.is_for_you || lead_cannot_run)
            .map(|waiting| PersonThread {
                thread: waiting.thread.clone(),
                goal: goal.id.clone(),
                task: waiting.task.clone(),
                text: waiting.text.clone(),
                at: waiting.at,
            })
            .collect()
    }

    pub(super) fn is_for_you(&self, thread: &CrewThreadRecord) -> bool {
        thread.is_for_you
            || (state_of(thread) == CrewThreadState::WithLead
                && self
                    .goals
                    .get(&thread.goal)
                    .is_some_and(|goal| self.lead_cannot_run(goal)))
    }
}

impl Crew {
    /// Counts again what the tasks owe, asked and have not read.
    pub(super) async fn refresh_marks(&self, tasks: &[String]) {
        let wanted: Vec<String> = {
            let state = self.state();
            tasks
                .iter()
                .filter(|task| state.tasks.contains_key(*task))
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        if wanted.is_empty() {
            return;
        }
        let counted = self
            .store
            .call(move |store| {
                wanted
                    .into_iter()
                    .map(|task| {
                        let mark = CrewTaskBoard {
                            owed: count(store.crew_owed_questions(&task)?.len()),
                            warnings: count(store.crew_unread_warnings(&task)?.len()),
                            asked: count(store.crew_asked_questions(&task)?.len()),
                        };
                        Ok((task, mark))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await;
        let counted = match counted {
            Ok(counted) => counted,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not count the board's marks");
                return;
            }
        };
        let mut changed = Vec::new();
        {
            let mut state = self.state();
            for (task, mark) in counted {
                if state.board.marks.get(&task) != Some(&mark) {
                    state.board.marks.insert(task.clone(), mark);
                    changed.push(task);
                }
            }
        }
        for task in changed {
            self.publish_task(&task);
        }
    }

    /// Reads again which of the goal's threads wait for 駕駛員 or the person.
    pub(super) async fn refresh_waiting(&self, goal: &str) {
        let wanted = goal.to_owned();
        let found = self
            .store
            .call(move |store| {
                let waiting = store
                    .crew_threads_waiting(&wanted)?
                    .into_iter()
                    .map(|thread| {
                        let first = store.crew_thread_posts(&thread.id)?.into_iter().next();
                        Ok((thread, first))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()?;
                let passed = store
                    .crew_passed_threads(&wanted, MAX_PASSED)?
                    .into_iter()
                    .map(|thread| {
                        Ok((
                            store.crew_thread_posts(&thread.id)?,
                            store.crew_thread_deliveries(&thread.id)?,
                            thread,
                        ))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()?;
                Ok((waiting, passed))
            })
            .await;
        let (found, passed) = match found {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the board's waiting threads");
                return;
            }
        };
        let waiting: Vec<Waiting> = found
            .into_iter()
            .map(|(thread, first)| Waiting {
                task: first.as_ref().and_then(|post| post.author_task.clone()),
                text: first
                    .map(|post| crate::team::stream::clean(&post.text, MAX_PERSON_TEXT_CHARS))
                    .unwrap_or_default(),
                at: thread.updated_at,
                is_for_you: thread.is_for_you,
                thread: thread.id,
            })
            .collect();
        let project = {
            let mut state = self.state();
            let project = state.goals.get(goal).map(|found| found.project.clone());
            let views: Vec<CrewThread> = passed
                .iter()
                .map(|(posts, deliveries, thread)| {
                    let is_for_you = state.is_for_you(thread);
                    thread_view(
                        project.as_deref().unwrap_or_default(),
                        thread,
                        posts,
                        deliveries,
                        is_for_you,
                    )
                })
                .collect();
            if waiting.is_empty() {
                state.board.waiting.remove(goal);
                state.board.passed.remove(goal);
            } else {
                state.board.waiting.insert(goal.to_owned(), waiting);
                state.board.passed.insert(goal.to_owned(), views);
            }
            project
        };
        self.inbox_changed(project.as_deref());
    }

    /// The goal's threads passed up, as last read.
    pub(super) fn passed_up(&self, goal: &str) -> Vec<CrewThread> {
        self.state()
            .board
            .passed
            .get(goal)
            .cloned()
            .unwrap_or_default()
    }

    /// Tells the app of threads that changed.
    pub(in crate::crew) async fn board_changed(&self, threads: &[String]) {
        let mut views: Vec<CrewThread> = Vec::new();
        for thread in threads.iter().collect::<BTreeSet<_>>() {
            if let Ok(view) = self.view_thread(thread).await {
                views.push(view);
            }
        }
        let goals: BTreeSet<String> = views.iter().map(|view| view.goal.clone()).collect();
        for goal in goals {
            let of_goal: Vec<CrewThread> = views
                .iter()
                .filter(|view| view.goal == goal)
                .cloned()
                .collect();
            self.publish_threads(&goal, of_goal);
        }
    }

    pub(super) fn publish_threads(&self, goal: &str, threads: Vec<CrewThread>) {
        let project = self
            .state()
            .goals
            .get(goal)
            .map(|found| found.project.clone());
        let (Some(project), Ok(budget)) = (project, self.budget_of(goal)) else {
            return;
        };
        self.events
            .publish(Event::CrewBoard(Box::new(CrewBoardChange {
                project,
                goal: goal.to_owned(),
                threads,
                budget,
            })));
    }

    pub(super) fn publish_budget(&self, goal: &str) {
        self.publish_threads(goal, Vec::new());
    }

    /// The goal's pinned decisions, newest first, as kept at hand.
    pub(super) fn pinned(&self, goal: &str) -> Vec<CrewPost> {
        self.state()
            .board
            .decisions
            .get(goal)
            .map(|posts| posts.iter().map(|post| post_view(post, &[])).collect())
            .unwrap_or_default()
    }

    pub(super) async fn refresh_decisions(&self, goal: &str) {
        let wanted = goal.to_owned();
        match self
            .store
            .call(move |store| store.crew_goal_decisions(&wanted))
            .await
        {
            Ok(decisions) => {
                self.state()
                    .board
                    .decisions
                    .insert(goal.to_owned(), decisions);
            }
            Err(error) => tracing::warn!(code = %error.code, "could not read a goal's decisions"),
        }
    }
}

fn count(found: usize) -> u32 {
    u32::try_from(found).unwrap_or(u32::MAX)
}
