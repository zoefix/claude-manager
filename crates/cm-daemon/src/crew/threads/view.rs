//! The board as the app and the tools see it: one thread, a page of a goal's board, and what a
//! member or 駕駛員 reads.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewBoard, CrewBoardFilter, CrewPostStage, CrewThread, MAX_CREW_BOARD_PAGE,
};
use cm_store::{CrewDeliveryRecord, CrewPostRecord, CrewThreadRecord};
use jiff::Timestamp;

use super::record::{LEAD, Party, YOU, kind_of, post_view, thread_view};
use super::{ReadPage, ReadQuery, Reader};
use crate::crew::Crew;
use crate::crew::directory::validate::invalid;
use crate::crew::goals::goal_not_found;

/// Threads read for one page at most, to find a page's worth that the filter keeps.
const MAX_SCANNED: u32 = 2000;
/// Stages a reader's post is still on its way in.
const ON_ITS_WAY: &[&str] = &["pending", "delivered", "later"];

type Kept = Vec<(
    CrewThreadRecord,
    Vec<CrewPostRecord>,
    Vec<CrewDeliveryRecord>,
)>;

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

    /// A thread as the person opens it (`crew.thread`): what was on its way to them in it is
    /// read.
    pub(super) async fn open_thread(&self, thread: &str) -> Result<CrewThread, ApiError> {
        let moved = self.mark_thread_read(thread, YOU).await;
        let view = self.view_thread(thread).await?;
        if moved {
            self.publish_threads(&view.goal, vec![view.clone()]);
        }
        Ok(view)
    }

    /// What was on its way to `recipient` (`:lead`, `:you`) in the thread is read: it read the
    /// thread, or acted in it. Whether anything changed.
    pub(super) async fn mark_thread_read(&self, thread: &str, recipient: &str) -> bool {
        let (wanted, key) = (thread.to_owned(), recipient.to_owned());
        let read = super::record::stage_word(CrewPostStage::Read);
        let moved = self
            .store
            .call(move |store| {
                store.move_crew_thread_deliveries(
                    &wanted,
                    &key,
                    ON_ITS_WAY,
                    &read,
                    Timestamp::now(),
                )
            })
            .await;
        matches!(moved, Ok(count) if count > 0)
    }

    /// A page of the goal's board: threads by their latest change, the pinned decisions and the
    /// budget. The member filter keeps threads a card's tasks wrote in or were sent.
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
        let found = self
            .store
            .call(move |store| {
                let tasks = match &filter.member {
                    Some(member) => Some(store.crew_tasks_of_member(member)?),
                    None => None,
                };
                let is_kept = |posts: &[CrewPostRecord], deliveries: &[CrewDeliveryRecord]| {
                    let is_kind = filter
                        .kind
                        .is_none_or(|kind| posts.first().is_some_and(|post| kind_of(post) == kind));
                    let is_member = tasks.as_ref().is_none_or(|tasks| {
                        posts.iter().any(|post| {
                            post.author_task
                                .as_ref()
                                .is_some_and(|task| tasks.contains(task))
                        }) || deliveries.iter().any(|delivery| {
                            Party::from_key(&delivery.recipient)
                                .task()
                                .is_some_and(|task| tasks.iter().any(|one| one == task))
                        })
                    });
                    is_kind && is_member
                };
                let mut kept: Kept = Vec::new();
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
                        if kept.len() == MAX_CREW_BOARD_PAGE {
                            has_more = true;
                            break;
                        }
                        let posts = store.crew_thread_posts(&thread.id)?;
                        let deliveries = store.crew_thread_deliveries(&thread.id)?;
                        if is_kept(&posts, &deliveries) {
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
        let threads = {
            let state = self.state();
            kept.iter()
                .map(|(thread, posts, deliveries)| {
                    thread_view(
                        &project,
                        thread,
                        posts,
                        deliveries,
                        state.is_for_you(thread),
                    )
                })
                .collect()
        };
        Ok(CrewBoard {
            project,
            goal: goal.to_owned(),
            threads,
            decisions: decisions.iter().map(|post| post_view(post, &[])).collect(),
            budget: self.budget_of(goal)?,
            next,
        })
    }

    /// What a member or 駕駛員 reads (`board{op: read}`), at most 10 posts or 8 KiB; what it is
    /// given counts as read.
    pub(super) async fn read_as(
        self: &Arc<Self>,
        reader: Reader,
        query: ReadQuery,
    ) -> Result<ReadPage, ApiError> {
        self.check()?;
        let (goal, key) = match &reader {
            Reader::Task(task) => {
                self.board_is_on_for(task)?;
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
                (goal.clone(), LEAD.to_owned())
            }
        };
        let posts = self.posts_for(&goal, &key, query.clone()).await?;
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
        let ids: Vec<String> = given.iter().map(|(id, _)| id.clone()).collect();
        if let Reader::Task(task) = &reader
            && !ids.is_empty()
        {
            self.edit(task, |task| super::deliver::leave_digest(task, &ids));
        }
        self.move_stages(&key, ids, ON_ITS_WAY, CrewPostStage::Read)
            .await;
        Ok(ReadPage {
            posts: given.into_iter().map(|(_, view)| view).collect(),
            more,
        })
    }

    async fn posts_for(
        &self,
        goal: &str,
        key: &str,
        query: ReadQuery,
    ) -> Result<Vec<(CrewPostRecord, Vec<CrewDeliveryRecord>)>, ApiError> {
        let (goal, key) = (goal.to_owned(), key.to_owned());
        let found = self
            .store
            .call(move |store| {
                let posts = match query {
                    ReadQuery::Unread => store
                        .crew_waiting_deliveries(&key)?
                        .into_iter()
                        .map(|(_, post)| post)
                        .filter(|post| post.goal == goal)
                        .collect(),
                    ReadQuery::Thread(thread) => match store.crew_thread(&thread)? {
                        Some(found) if found.goal == goal => store.crew_thread_posts(&found.id)?,
                        _ => Vec::new(),
                    },
                    // The newest first: what a search wants most.
                    ReadQuery::Search(words) => store.search_crew_posts(&goal, words.trim(), 50)?,
                    ReadQuery::Passed => {
                        let mut found = Vec::new();
                        for thread in store.crew_threads_in(&goal, "with_lead")? {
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
        Ok(found)
    }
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
