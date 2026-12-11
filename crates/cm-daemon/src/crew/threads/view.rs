//! The board as the app, the tools and the task rows see it, and what is told when it changes.

use std::collections::BTreeSet;

use cm_proto::{
    ApiError, CrewBoard, CrewBoardChange, CrewBoardFilter, CrewPost, CrewTaskBoard, CrewThread,
    CrewThreadState, Event, MAX_CREW_BOARD_PAGE,
};
use cm_store::{CrewPostRecord, CrewThreadRecord};
use jiff::Timestamp;

use super::record::{kind_of, post_view, state_of, thread_view};
use super::{PersonThread, ReadPage, ReadQuery, Reader};
use crate::crew::directory::validate::invalid;
use crate::crew::goals::{Goal, goal_not_found};
use crate::crew::{Crew, State};

/// Threads read for one page at most, to find a page's worth that the filter keeps.
const MAX_SCANNED: u32 = 2000;
const MAX_PERSON_TEXT_CHARS: usize = 500;

/// A thread that waits for 駕駛員 or the person, as the inbox needs it.
#[derive(Debug, Clone)]
pub(super) struct Waiting {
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

    fn is_for_you(&self, thread: &CrewThreadRecord) -> bool {
        thread.is_for_you
            || (state_of(thread) == CrewThreadState::WithLead
                && self
                    .goals
                    .get(&thread.goal)
                    .is_some_and(|goal| self.lead_cannot_run(goal)))
    }
}

impl Crew {
    /// A thread whole, as the app shows it.
    pub(super) async fn view_thread(&self, thread: &str) -> Result<CrewThread, ApiError> {
        let wanted = thread.to_owned();
        let found = self
            .store
            .call(move |store| match store.crew_thread(&wanted)? {
                Some(thread) => Ok(Some((
                    store.crew_thread_posts(&thread.id)?,
                    store.crew_thread_deliveries(&thread.id)?,
                    thread,
                ))),
                None => Ok(None),
            })
            .await?;
        let Some((posts, deliveries, thread)) = found else {
            return Err(invalid("thread", "unknown", "the board has no such thread"));
        };
        let state = self.state();
        let project = state
            .goals
            .get(&thread.goal)
            .map(|goal| goal.project.clone())
            .ok_or_else(|| goal_not_found(&thread.goal))?;
        let is_for_you = state.is_for_you(&thread);
        Ok(thread_view(
            &project,
            &thread,
            &posts,
            &deliveries,
            is_for_you,
        ))
    }

    pub(super) async fn thread_of(
        &self,
        _project: &str,
        thread: &str,
    ) -> Result<CrewThread, ApiError> {
        self.view_thread(thread).await
    }

    /// A page of the goal's board: threads by their latest change, the pinned decisions and the
    /// budget.
    pub(super) async fn view_board(
        &self,
        goal: &str,
        filter: CrewBoardFilter,
        after: Option<&str>,
    ) -> Result<CrewBoard, ApiError> {
        let project = self
            .state()
            .goals
            .get(goal)
            .map(|found| found.project.clone())
            .ok_or_else(|| goal_not_found(goal))?;
        let before = after.map(cursor).transpose()?;
        let wanted = goal.to_owned();
        let page = MAX_CREW_BOARD_PAGE;
        let member = filter.member.clone();
        let kind = filter.kind;
        let found = self
            .store
            .call(move |store| {
                let mut kept = Vec::new();
                let mut before = before;
                let mut scanned = 0;
                let mut has_more = false;
                loop {
                    let batch = store.crew_goal_threads(
                        &wanted,
                        before.as_ref().map(|(at, id)| (*at, id.as_str())),
                        100,
                    )?;
                    let is_last = batch.len() < 100;
                    for thread in batch {
                        scanned += 1;
                        before = Some((thread.updated_at, thread.id.clone()));
                        if kept.len() == page {
                            has_more = true;
                            break;
                        }
                        let posts = store.crew_thread_posts(&thread.id)?;
                        let deliveries = store.crew_thread_deliveries(&thread.id)?;
                        let is_kind = kind.is_none_or(|kind| {
                            posts.first().is_some_and(|post| kind_of(post) == kind)
                        });
                        let is_member = member.as_ref().is_none_or(|member| {
                            posts
                                .iter()
                                .any(|post| post.author_member.as_ref() == Some(member))
                        });
                        if is_kind && is_member {
                            kept.push((thread, posts, deliveries));
                        }
                    }
                    if has_more || is_last || scanned >= MAX_SCANNED {
                        break;
                    }
                }
                let decisions = store.crew_goal_decisions(&wanted)?;
                Ok((kept, decisions, has_more))
            })
            .await?;
        let (kept, decisions, has_more) = found;
        let next = has_more
            .then(|| kept.last().map(|(thread, ..)| cursor_of(thread)))
            .flatten();
        let state = self.state();
        let threads = kept
            .iter()
            .map(|(thread, posts, deliveries)| {
                thread_view(
                    &project,
                    thread,
                    posts,
                    deliveries,
                    state.is_for_you(thread),
                )
            })
            .collect();
        drop(state);
        Ok(CrewBoard {
            project,
            goal: goal.to_owned(),
            threads,
            decisions: decisions.iter().map(|post| post_view(post, &[])).collect(),
            budget: self.budget_of(goal)?,
            next,
        })
    }

    /// What a member or 駕駛員 reads (`board{op: read}`), at most 10 posts or 8 KiB.
    pub(super) async fn read_as(
        self: &std::sync::Arc<Self>,
        reader: Reader,
        query: ReadQuery,
    ) -> Result<ReadPage, ApiError> {
        self.check()?;
        let (goal, key) = match &reader {
            Reader::Task(task) => {
                let found = self.state().tasks.get(task).map(|task| task.goal.clone());
                (
                    found.ok_or_else(|| crate::crew::persist::task_not_found(task))?,
                    task.clone(),
                )
            }
            Reader::Lead(goal) => {
                if !self.state().goals.contains_key(goal) {
                    return Err(goal_not_found(goal));
                }
                (goal.clone(), super::record::LEAD.to_owned())
            }
        };
        let (wanted_goal, wanted_key) = (goal.clone(), key.clone());
        let query_kept = query.clone();
        let posts: Vec<(CrewPostRecord, Vec<cm_store::CrewDeliveryRecord>)> = self
            .store
            .call(move |store| {
                let posts = match query_kept {
                    ReadQuery::Unread => store
                        .crew_waiting_deliveries(&wanted_key)?
                        .into_iter()
                        .map(|(_, post)| post)
                        .filter(|post| post.goal == wanted_goal)
                        .collect(),
                    ReadQuery::Thread(thread) => match store.crew_thread(&thread)? {
                        Some(found) if found.goal == wanted_goal => {
                            store.crew_thread_posts(&found.id)?
                        }
                        _ => Vec::new(),
                    },
                    // The newest first: what a search wants most.
                    ReadQuery::Search(words) => {
                        store.search_crew_posts(&wanted_goal, words.trim(), 50)?
                    }
                    ReadQuery::Passed => {
                        let mut found = Vec::new();
                        for thread in store.crew_threads_in(&wanted_goal, "with_lead")? {
                            found.extend(store.crew_thread_posts(&thread.id)?);
                        }
                        found
                    }
                };
                posts
                    .into_iter()
                    .map(|post| {
                        let deliveries: Vec<_> = store
                            .crew_thread_deliveries(&post.thread)?
                            .into_iter()
                            .filter(|delivery| delivery.post == post.id)
                            .collect();
                        Ok((post, deliveries))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        if let ReadQuery::Thread(thread) = &query
            && posts.is_empty()
        {
            return Err(invalid(
                "thread",
                "unknown",
                format!(
                    "the goal's board has no thread {}",
                    crate::team::stream::clean(thread, 40)
                ),
            ));
        }
        let mut given = Vec::new();
        let mut bytes = 0;
        for (post, deliveries) in &posts {
            if given.len() == super::MAX_READ_POSTS
                || (!given.is_empty() && bytes + post.text.len() > super::MAX_READ_BYTES)
            {
                break;
            }
            bytes += post.text.len();
            let mut view = post_view(post, deliveries);
            view.text = super::text::neutral(&view.text);
            given.push((post.id.clone(), view));
        }
        let more = posts.len() - given.len();
        if query == ReadQuery::Unread && !given.is_empty() {
            let ids: Vec<String> = given.iter().map(|(id, _)| id.clone()).collect();
            if let Reader::Task(task) = &reader {
                self.edit(task, |task| super::deliver::leave_digest(task, &ids));
            }
            self.move_stages(
                &key,
                ids,
                &["pending", "delivered", "later"],
                cm_proto::CrewPostStage::Read,
            )
            .await;
        }
        Ok(ReadPage {
            posts: given.into_iter().map(|(_, view)| view).collect(),
            more,
        })
    }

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
                let is_new = state.board.marks.get(&task) != Some(&mark);
                if is_new {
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
                let threads: Vec<CrewThreadRecord> = store
                    .crew_threads_waiting()?
                    .into_iter()
                    .filter(|thread| thread.goal == wanted)
                    .collect();
                threads
                    .into_iter()
                    .map(|thread| {
                        let first = store.crew_thread_posts(&thread.id)?.into_iter().next();
                        Ok((thread, first))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await;
        let found = match found {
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
            if waiting.is_empty() {
                state.board.waiting.remove(goal);
            } else {
                state.board.waiting.insert(goal.to_owned(), waiting);
            }
            state.goals.get(goal).map(|found| found.project.clone())
        };
        self.inbox_changed(project.as_deref());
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

/// `<milliseconds>:<id>` of the last thread of a page.
fn cursor_of(thread: &CrewThreadRecord) -> String {
    format!("{}:{}", thread.updated_at.as_millisecond(), thread.id)
}

fn cursor(said: &str) -> Result<(Timestamp, String), ApiError> {
    let bad = || invalid("after", "cursor", "give the next of an earlier page");
    let (at, id) = said.split_once(':').ok_or_else(bad)?;
    let at = at.parse::<i64>().map_err(|_| bad())?;
    let at = Timestamp::from_millisecond(at).map_err(|_| bad())?;
    if id.is_empty() || id.len() > 64 {
        return Err(bad());
    }
    Ok((at, id.to_owned()))
}
