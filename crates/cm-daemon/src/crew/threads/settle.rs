//! 駕駛員 and the person settle threads: decide (a pinned decision), close, open again, or
//! (the person) pass up to 駕駛員; and the person may wake a done or stopped task to answer the
//! question it could not.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewPassUp, CrewPostKind, CrewPostStage, CrewSettleTo, CrewTaskState, CrewThread,
    CrewThreadState,
};
use cm_store::{CrewDeliveryRecord, CrewThreadRecord};
use jiff::Timestamp;

use super::record::{LEAD, Party, kind_of, set_passed_up, set_state, stage_word, state_of};
use super::{BoardNews, NewPost, Poster, Settler};
use crate::crew::Crew;
use crate::crew::board::state::{Event, Refused};
use crate::crew::directory::validate::invalid;
use crate::crew::news::News;
use crate::crew::persist::refused;

impl Crew {
    pub(super) async fn settle_thread(
        self: &Arc<Self>,
        goal: Option<&str>,
        thread: &str,
        to: CrewSettleTo,
        text: Option<String>,
        by: Settler,
    ) -> Result<CrewThread, ApiError> {
        self.check()?;
        let found = self.thread_record(thread).await?;
        if goal.is_some_and(|goal| goal != found.goal) {
            return Err(unknown_thread());
        }
        let text = text.filter(|text| !text.trim().is_empty());
        let poster = match by {
            Settler::Lead => Poster::Lead,
            Settler::Person => Poster::Person,
        };
        match to {
            CrewSettleTo::Decided => {
                let Some(text) = text else {
                    return Err(invalid("text", "empty", "a decision says what was decided"));
                };
                let (people, is_to_all) = self.people_of(&found).await?;
                if state_of(&found) == CrewThreadState::Decided {
                    // A new decision replaces it: the thread is open for it a moment.
                    self.set_thread(&found, |thread| set_state(thread, CrewThreadState::Open))
                        .await?;
                }
                let post = NewPost {
                    kind: CrewPostKind::Decision,
                    text,
                    to: people,
                    is_to_lead: false,
                    is_to_all,
                    paths: Vec::new(),
                    thread: Some(found.id.clone()),
                };
                let posted = self.post_as(&found.goal, poster, post).await?;
                self.refresh_decisions(&found.goal).await;
                Ok(posted.thread)
            }
            CrewSettleTo::Closed | CrewSettleTo::Open => {
                let state = if to == CrewSettleTo::Closed {
                    CrewThreadState::Closed
                } else {
                    CrewThreadState::Open
                };
                self.set_thread(&found, |thread| {
                    set_state(thread, state);
                    set_passed_up(thread, None);
                    thread.is_for_you = false;
                    thread.can_wake = None;
                    thread.member_posts = 0;
                })
                .await?;
                self.end_dues(&found.id).await;
                if to == CrewSettleTo::Closed {
                    self.end_answer_waits(&found.id, by == Settler::Lead).await;
                }
                if let Some(text) = text {
                    self.add_line(&found, by, &text).await?;
                }
                self.after_settle(&found.goal).await;
                self.thread_view_of(&found.id).await
            }
            CrewSettleTo::Lead => {
                if by != Settler::Person {
                    return Err(invalid("to", "yours", "the thread is yours already"));
                }
                if matches!(
                    state_of(&found),
                    CrewThreadState::Decided | CrewThreadState::Closed
                ) {
                    return Err(refused(&Refused(
                        "the thread is settled: open it again first",
                    )));
                }
                self.set_thread(&found, |thread| {
                    set_state(thread, CrewThreadState::WithLead);
                    set_passed_up(thread, Some(CrewPassUp::ByYou));
                    thread.is_for_you = false;
                })
                .await?;
                self.end_dues(&found.id).await;
                let posts = self.posts_of(&found.id).await?;
                if let Some(first) = posts.first() {
                    if let Some(line) = &text {
                        self.add_line(&found, by, line).await?;
                    }
                    let news = BoardNews::PassedUp {
                        thread: found.id.clone(),
                        post: first.id.clone(),
                        why: CrewPassUp::ByYou,
                        from: first.author_task.clone(),
                        from_name: super::text::author_name(first),
                        meant_for: None,
                        meant_for_name: None,
                        text: first.text.clone(),
                        paths: super::record::paths_of(first),
                    };
                    self.tell(&found.goal, News::Board { board: news }, true)
                        .await;
                    self.board_turn(&found.goal).await;
                }
                self.answer_waits_go_up(&found.id).await;
                self.after_settle(&found.goal).await;
                self.thread_view_of(&found.id).await
            }
        }
    }

    /// 「叫醒它回答」: the task the question was meant for goes on, with the question to read.
    pub(super) async fn wake_to_answer(
        self: &Arc<Self>,
        thread: &str,
    ) -> Result<CrewThread, ApiError> {
        self.check()?;
        let found = self.thread_record(thread).await?;
        let Some(task) = found.can_wake.clone() else {
            return Err(refused(&Refused(
                "no task of this thread waits to be woken to answer",
            )));
        };
        let posts = self.posts_of(&found.id).await?;
        let Some(question) = posts
            .iter()
            .rev()
            .find(|post| kind_of(post) == CrewPostKind::Question)
            .cloned()
        else {
            return Err(refused(&Refused("the thread has no question")));
        };
        let can_go_on = self.edit(&task, |task| {
            matches!(task.state, CrewTaskState::Done | CrewTaskState::Stopped)
                && !task.live.is_closing
                && !task.is_read_only
        });
        if can_go_on != Some(true) {
            return Err(refused(&Refused(
                "that task cannot be woken now: it works, is being merged or is closed",
            )));
        }
        let now = Timestamp::now();
        let name = self
            .state()
            .tasks
            .get(&task)
            .map(|task| task.member_name.clone());
        let (post, recipient) = (question.id.clone(), task.clone());
        let mut thread_record = found.clone();
        set_state(&mut thread_record, CrewThreadState::Open);
        set_passed_up(&mut thread_record, None);
        thread_record.can_wake = None;
        thread_record.is_for_you = false;
        thread_record.updated_at = now;
        self.store
            .call(move |store| {
                store.save_crew_thread(&thread_record)?;
                store.put_crew_delivery(&CrewDeliveryRecord {
                    post: post.clone(),
                    recipient,
                    name,
                    stage: stage_word(CrewPostStage::Pending),
                    changed_at: now,
                })?;
                store.move_crew_deliveries(
                    LEAD,
                    std::slice::from_ref(&post),
                    &["pending", "delivered", "later"],
                    &stage_word(CrewPostStage::Read),
                    now,
                )?;
                store.set_crew_post_due(&post, None, Some(super::answer::UNANSWERED_MS))
            })
            .await?;
        // The one time the board lets a task go on: the person asked for it.
        self.edit(&task, |task| {
            super::deliver::join_digest(task, &question, &super::text::author_name(&question));
        });
        let _ = self.apply(&task, Event::Wait).await;
        self.board_turn(&found.goal).await;
        self.kick();
        self.after_settle(&found.goal).await;
        self.refresh_marks(&[task]).await;
        self.thread_view_of(&found.id).await
    }

    async fn thread_record(&self, thread: &str) -> Result<CrewThreadRecord, ApiError> {
        let wanted = thread.to_owned();
        let found = self
            .store
            .call(move |store| store.crew_thread(&wanted))
            .await?;
        let found = found.filter(|thread| self.state().goals.contains_key(&thread.goal));
        found.ok_or_else(unknown_thread)
    }

    async fn posts_of(&self, thread: &str) -> Result<Vec<cm_store::CrewPostRecord>, ApiError> {
        let wanted = thread.to_owned();
        self.store
            .call(move |store| store.crew_thread_posts(&wanted))
            .await
    }

    /// The thread's tasks that are still open: who wrote in it or was sent it.
    async fn people_of(&self, thread: &CrewThreadRecord) -> Result<(Vec<String>, bool), ApiError> {
        let wanted = thread.id.clone();
        let (posts, deliveries) = self
            .store
            .call(move |store| {
                Ok((
                    store.crew_thread_posts(&wanted)?,
                    store.crew_thread_deliveries(&wanted)?,
                ))
            })
            .await?;
        if posts.iter().any(|post| post.is_to_all) {
            return Ok((Vec::new(), true));
        }
        let mut people: Vec<String> = Vec::new();
        let tasks = posts
            .iter()
            .filter_map(|post| post.author_task.clone())
            .chain(deliveries.iter().filter_map(|delivery| {
                Party::from_key(&delivery.recipient)
                    .task()
                    .map(str::to_owned)
            }));
        let state = self.state();
        for task in tasks {
            let is_open = state
                .tasks
                .get(&task)
                .is_some_and(|found| found.state != CrewTaskState::Closed);
            if is_open && !people.contains(&task) {
                people.push(task);
            }
        }
        Ok((people, false))
    }

    async fn set_thread(
        &self,
        thread: &CrewThreadRecord,
        change: impl FnOnce(&mut CrewThreadRecord),
    ) -> Result<(), ApiError> {
        let mut changed = thread.clone();
        change(&mut changed);
        changed.updated_at = Timestamp::now();
        self.store
            .call(move |store| store.save_crew_thread(&changed))
            .await?;
        Ok(())
    }

    /// A line 駕駛員 or the person adds as they settle a thread: on the board only.
    async fn add_line(
        &self,
        thread: &CrewThreadRecord,
        by: Settler,
        text: &str,
    ) -> Result<(), ApiError> {
        let text = crate::crew::directory::validate::text("text", text, 8 * 1024)?;
        crate::crew::directory::validate::no_secret("text", &text)?;
        let text: String = text
            .trim()
            .chars()
            .take(cm_proto::MAX_CREW_POST_CHARS)
            .collect();
        let now = Timestamp::now();
        let (author, name) = match by {
            Settler::Lead => ("lead", self.lead_name_of(&thread.goal)),
            Settler::Person => ("you", None),
        };
        let post = cm_store::CrewPostRecord {
            seq: 0,
            id: crate::team::live::token("p"),
            thread: thread.id.clone(),
            goal: thread.goal.clone(),
            kind: crate::crew::board::record::word(&CrewPostKind::Answer),
            author: author.to_owned(),
            author_task: None,
            author_member: None,
            author_name: name,
            is_to_all: false,
            paths: "[]".to_owned(),
            text,
            fact: None,
            due_at: None,
            due_left: None,
            created_at: now,
        };
        let current = self
            .store
            .call({
                let id = thread.id.clone();
                move |store| store.crew_thread(&id)
            })
            .await?
            .unwrap_or_else(|| thread.clone());
        self.store
            .call(move |store| store.add_crew_post(&current, &post, &[]))
            .await?;
        Ok(())
    }

    async fn after_settle(&self, goal: &str) {
        self.refresh_decisions(goal).await;
        self.refresh_waiting(goal).await;
    }

    async fn thread_view_of(&self, thread: &str) -> Result<CrewThread, ApiError> {
        let view = self.view_thread(thread).await?;
        self.publish_threads(&view.goal, vec![view.clone()]);
        Ok(view)
    }
}

fn unknown_thread() -> ApiError {
    invalid(
        "thread",
        "unknown",
        "no goal's board has that thread: it was removed, or its goal was",
    )
}
