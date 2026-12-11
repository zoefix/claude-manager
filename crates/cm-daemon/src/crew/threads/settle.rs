//! 駕駛員 and the person settle threads: decide (a pinned decision, which replaces the one that
//! stood), close, open again, or (the person) pass up to 駕駛員; and the person may wake a done
//! or stopped task to answer the question it could not. Every change is made to the thread as
//! it is then, in one step: nothing is changed first and undone later.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewPassUp, CrewPostKind, CrewPostStage, CrewSettleTo, CrewTaskState, CrewThread,
    CrewThreadState,
};
use cm_store::{
    CrewDeliveryRecord, CrewMemberPosts, CrewPostRecord, CrewThreadChange, CrewThreadRecord,
};
use jiff::Timestamp;

use super::checks::words;
use super::dues::UNANSWERED_MS;
use super::record::{LEAD, Party, kind_of, stage_word, state_of};
use super::{BoardNews, NewPost, Poster, Settler};
use crate::crew::Crew;
use crate::crew::board::record::word;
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
        let author = match by {
            Settler::Lead => Party::Lead,
            Settler::Person => Party::You,
        };
        // Checked before anything changes.
        let text = text.filter(|text| !text.trim().is_empty());
        let text = match &text {
            Some(text) => Some(words(&author, CrewPostKind::Decision, text)?),
            None => None,
        };
        match to {
            CrewSettleTo::Decided => {
                let Some(text) = text else {
                    return Err(invalid("text", "empty", "a decision says what was decided"));
                };
                let poster = match by {
                    Settler::Lead => Poster::Lead,
                    Settler::Person => Poster::Person,
                };
                // It goes to the thread's people, or to all when the thread was; the post
                // decides the thread as it stands then, and a repeat changes nothing.
                let post = NewPost {
                    kind: CrewPostKind::Decision,
                    text,
                    to: Vec::new(),
                    is_to_lead: false,
                    is_to_all: false,
                    paths: Vec::new(),
                    thread: Some(found.id.clone()),
                };
                let posted = self.post_as(&found.goal, poster, post).await?;
                Ok(posted.thread)
            }
            CrewSettleTo::Closed | CrewSettleTo::Open => {
                let change = if to == CrewSettleTo::Closed {
                    CrewThreadChange {
                        state: Some(word(&CrewThreadState::Closed)),
                        ..settled()
                    }
                } else {
                    CrewThreadChange {
                        state: Some(word(&CrewThreadState::Open)),
                        member_posts: CrewMemberPosts::Reset,
                        ..settled()
                    }
                };
                self.change_thread(&found.id, change).await?;
                self.end_dues(&found.id).await;
                if to == CrewSettleTo::Closed {
                    self.end_answer_waits(&found.id, by == Settler::Lead).await;
                }
                if let Some(text) = text {
                    self.add_line(&found, &author, &text).await?;
                }
                self.after_settle(&found.goal, &found.id, &author).await
            }
            CrewSettleTo::Lead => {
                if by != Settler::Person {
                    return Err(invalid("to", "yours", "the thread is yours already"));
                }
                let change = CrewThreadChange {
                    state: Some(word(&CrewThreadState::WithLead)),
                    only_from: waiting_states(),
                    passed_up: Some(Some(word(&CrewPassUp::ByYou))),
                    is_for_you: Some(false),
                    ..CrewThreadChange::default()
                };
                let changed = self.change_thread(&found.id, change).await?;
                if state_of(&changed) != CrewThreadState::WithLead {
                    return Err(refused(&Refused(
                        "the thread is settled: open it again first",
                    )));
                }
                self.end_dues(&found.id).await;
                let posts = self.posts_of(&found.id).await?;
                if let Some(first) = posts.first() {
                    if let Some(line) = &text {
                        self.add_line(&found, &author, line).await?;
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
                        from_text: first.from_text,
                    };
                    self.tell(&found.goal, News::Board { board: news }, true)
                        .await;
                    self.board_turn(&found.goal).await;
                }
                self.answer_waits_go_up(&found.id).await;
                self.after_settle(&found.goal, &found.id, &author).await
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
        let name = self
            .state()
            .tasks
            .get(&task)
            .map(|task| task.member_name.clone());
        let (thread_id, post, recipient) = (found.id.clone(), question.id.clone(), task.clone());
        let is_woken = self
            .store
            .call(move |store| {
                let now = Timestamp::now();
                // Only while it is still 駕駛員's and still this task's to wake.
                let is_still = store.crew_thread(&thread_id)?.is_some_and(|thread| {
                    state_of(&thread) == CrewThreadState::WithLead
                        && thread.can_wake.as_deref() == Some(recipient.as_str())
                });
                if !is_still {
                    return Ok(false);
                }
                let change = CrewThreadChange {
                    state: Some(word(&CrewThreadState::Open)),
                    ..settled()
                };
                store.change_crew_thread(&thread_id, &change, now)?;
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
                store.set_crew_post_due(&post, Some(UNANSWERED_MS))?;
                Ok(true)
            })
            .await?;
        if !is_woken {
            return Err(refused(&Refused(
                "the thread changed meanwhile: look at it again",
            )));
        }
        // The one time the board lets a task go on: the person asked for it.
        self.edit(&task, |task| {
            super::deliver::join_digest(task, &question, &super::text::author_name(&question));
        });
        let _ = self.apply(&task, Event::Wait).await;
        self.board_turn(&found.goal).await;
        self.kick();
        self.refresh_marks(&[task]).await;
        self.after_settle(&found.goal, &found.id, &Party::You).await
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

    async fn posts_of(&self, thread: &str) -> Result<Vec<CrewPostRecord>, ApiError> {
        let wanted = thread.to_owned();
        self.store
            .call(move |store| store.crew_thread_posts(&wanted))
            .await
    }

    /// Changes the thread as it is now.
    async fn change_thread(
        &self,
        thread: &str,
        change: CrewThreadChange,
    ) -> Result<CrewThreadRecord, ApiError> {
        let wanted = thread.to_owned();
        let changed = self
            .store
            .call(move |store| store.change_crew_thread(&wanted, &change, Timestamp::now()))
            .await?;
        changed.ok_or_else(unknown_thread)
    }

    /// A line 駕駛員 or the person adds as they settle a thread: on the board only.
    async fn add_line(
        &self,
        thread: &CrewThreadRecord,
        author: &Party,
        text: &str,
    ) -> Result<(), ApiError> {
        let now = Timestamp::now();
        let name = match author {
            Party::Lead => self.lead_name_of(&thread.goal),
            _ => None,
        };
        let post = CrewPostRecord {
            seq: 0,
            id: crate::team::live::token("p"),
            thread: thread.id.clone(),
            goal: thread.goal.clone(),
            kind: word(&CrewPostKind::Answer),
            author: author.author_word().to_owned(),
            author_task: None,
            author_member: None,
            author_name: name,
            is_to_all: false,
            paths: "[]".to_owned(),
            text: text.to_owned(),
            fact: None,
            due_at: None,
            due_left: None,
            created_at: now,
            from_text: false,
        };
        let opened = thread.clone();
        // Without a key to say once, it is always kept.
        let _kept = self
            .store
            .call(move |store| {
                store.add_crew_post(&opened, &CrewThreadChange::default(), &post, &[], None)
            })
            .await?;
        Ok(())
    }

    async fn after_settle(
        &self,
        goal: &str,
        thread: &str,
        author: &Party,
    ) -> Result<CrewThread, ApiError> {
        let key = if *author == Party::Lead {
            LEAD
        } else {
            super::record::YOU
        };
        self.mark_thread_read(thread, key).await;
        self.refresh_decisions(goal).await;
        self.refresh_waiting(goal).await;
        let view = self.view_thread(thread).await?;
        self.publish_threads(&view.goal, vec![view.clone()]);
        Ok(view)
    }
}

/// The states in which a thread still waits for someone.
fn waiting_states() -> Vec<String> {
    [
        CrewThreadState::Open,
        CrewThreadState::Answered,
        CrewThreadState::WithLead,
    ]
    .iter()
    .map(word)
    .collect()
}

/// What settling a thread clears: it is nobody's to pass up, decide for the person or wake.
fn settled() -> CrewThreadChange {
    CrewThreadChange {
        passed_up: Some(None),
        is_for_you: Some(false),
        can_wake: Some(None),
        ..CrewThreadChange::default()
    }
}

fn unknown_thread() -> ApiError {
    invalid(
        "thread",
        "unknown",
        "no goal's board has that thread: it was removed, or its goal was",
    )
}
