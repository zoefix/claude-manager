//! A planned post kept and delivered: the thread changed from how it is then, the post and its
//! recipients in one step, then the digests, the answer a task waits for and 駕駛員's news.

use std::sync::Arc;

use cm_proto::{ApiError, CrewPostKind, CrewThreadState};
use cm_store::{
    CrewDeliveryRecord, CrewMemberPosts, CrewPathKind, CrewPostRecord, CrewThreadChange,
    CrewThreadRecord,
};
use jiff::Timestamp;

use super::deliver::Placement;
use super::dues::UNANSWERED_MS;
use super::plan::{Plan, ToLead};
use super::post::{Context, Extra};
use super::record::{LEAD, Party, YOU, paths_json};
use super::route::Paths;
use super::{BoardNews, NewPost, Posted, Reached, ReadWhen};
use crate::crew::Crew;
use crate::crew::board::Stage;
use crate::crew::board::record::{json, word};
use crate::crew::news::News;

impl Crew {
    /// Keeps and delivers the post; `None` when its `once` key was said before.
    #[expect(clippy::too_many_arguments, reason = "one step of one post")]
    pub(super) async fn carry_out(
        self: &Arc<Self>,
        context: Context,
        author: Party,
        post: NewPost,
        text: String,
        paths: Paths,
        thread: Option<CrewThreadRecord>,
        plan: Plan,
        extra: Extra,
        now: Timestamp,
    ) -> Result<Option<Posted>, ApiError> {
        let post_id = crate::team::live::token("p");
        let opened = thread.unwrap_or_else(|| CrewThreadRecord {
            id: crate::team::live::token("h"),
            goal: context.goal.clone(),
            kind: word(&post.kind),
            state: word(&plan.thread_state.unwrap_or(CrewThreadState::Open)),
            passed_up: None,
            is_for_you: false,
            can_wake: None,
            member_posts: 0,
            created_at: now,
            updated_at: now,
        });
        let change = change_of(&plan, &author, post.kind);
        let (author_member, author_name) = match &context.author {
            Some(task) => (task.member.clone(), Some(task.member_name.clone())),
            None if author == Party::Lead => (None, context.lead_name.clone()),
            None => (None, None),
        };
        let record = CrewPostRecord {
            seq: 0,
            id: post_id.clone(),
            thread: opened.id.clone(),
            goal: context.goal.clone(),
            kind: word(&post.kind),
            author: author.author_word().to_owned(),
            author_task: author.task().map(str::to_owned),
            author_member,
            author_name,
            is_to_all: post.is_to_all,
            paths: paths_json(&paths.kept),
            text,
            fact: extra.fact.as_ref().map(json),
            due_at: None,
            due_left: plan.is_timed.then_some(UNANSWERED_MS),
            created_at: now,
            from_text: extra.from_text,
        };
        let deliveries = deliveries_of(&plan, &post_id, context.lead_name.clone(), now);
        let kept = (opened.clone(), record.clone(), extra.once.clone());
        let saved = self
            .store
            .call(move |store| {
                store.add_crew_post(&kept.0, &change, &kept.1, &deliveries, kept.2.as_deref())
            })
            .await?;
        let Ok(saved) = saved else {
            return Ok(None);
        };
        if post.kind == CrewPostKind::Claim
            && let Some(task) = author.task()
        {
            self.keep_claims(task, &paths.kept).await;
        }
        if saved.state != word(&CrewThreadState::Open) {
            self.end_dues(&saved.id).await;
        }
        // Who acts in a thread has read what was on its way to it there.
        let reader = match &author {
            Party::Lead => Some(LEAD),
            Party::You => Some(YOU),
            _ => None,
        };
        if let Some(reader) = reader {
            self.mark_thread_read(&saved.id, reader).await;
        }
        let reached = self
            .deliver_plan(&context, &author, &record, &plan, &extra)
            .await;
        if post.kind == CrewPostKind::Decision {
            self.refresh_decisions(&context.goal).await;
        }
        let mut touched: Vec<String> = plan.tasks.iter().map(|(task, ..)| task.clone()).collect();
        touched.extend(author.task().map(str::to_owned));
        self.refresh_marks(&touched).await;
        self.refresh_waiting(&context.goal).await;
        let view = self.view_thread(&saved.id).await?;
        self.publish_threads(&context.goal, vec![view.clone()]);
        Ok(Some(Posted {
            post: post_id,
            thread: view,
            reached,
            notes: plan.notes,
            is_duplicate: false,
        }))
    }

    async fn keep_claims(&self, task: &str, paths: &[String]) {
        let (wanted, claimed) = (task.to_owned(), paths.to_vec());
        let added = self
            .store
            .call(move |store| store.add_crew_task_paths(&wanted, CrewPathKind::Claimed, &claimed))
            .await;
        match added {
            Ok(added) => {
                let mut state = self.state();
                state
                    .board
                    .claims
                    .entry(task.to_owned())
                    .or_default()
                    .extend(added);
            }
            Err(error) => {
                tracing::warn!(task, code = %error.code, "could not keep what a task claimed");
            }
        }
    }

    /// Delivers what the plan says: digests, the answer a task waits for, and 駕駛員's news.
    async fn deliver_plan(
        self: &Arc<Self>,
        context: &Context,
        author: &Party,
        record: &CrewPostRecord,
        plan: &Plan,
        extra: &Extra,
    ) -> Vec<Reached> {
        let mut reached = Vec::new();
        let mut settled = Vec::new();
        for (task, name, placed) in &plan.tasks {
            let when = match placed {
                Placement::Digest { when, .. } => {
                    self.into_digest(task, record).await;
                    if *when == ReadWhen::Later {
                        settled.push((task.clone(), name.clone()));
                    }
                    *when
                }
                Placement::WakesWait => {
                    self.answer_came(task, record).await;
                    ReadWhen::GoesOn
                }
                Placement::PassUp { .. } => ReadWhen::PassedUp,
                Placement::NotSent => continue,
            };
            reached.push(Reached {
                task: Some(task.clone()),
                is_person: false,
                name: name.clone(),
                when,
            });
        }
        let from_name = super::text::author_name(record);
        let paths = super::record::paths_of(record);
        let (news, wakes) = match &plan.lead {
            Some(ToLead::PassedUp { why, meant_for }) => {
                let meant_for_name = meant_for.as_ref().and_then(|task| {
                    plan.tasks
                        .iter()
                        .find(|(id, ..)| id == task)
                        .map(|(_, name, _)| name.clone())
                });
                let news = BoardNews::PassedUp {
                    thread: record.thread.clone(),
                    post: record.id.clone(),
                    why: *why,
                    from: author.task().map(str::to_owned),
                    from_name,
                    meant_for: meant_for.clone(),
                    meant_for_name,
                    text: record.text.clone(),
                    paths,
                    from_text: record.from_text,
                };
                (Some(news), true)
            }
            Some(ToLead::Answered) => {
                let news = BoardNews::Answered {
                    thread: record.thread.clone(),
                    post: record.id.clone(),
                    by: author.task().map(str::to_owned),
                    by_name: from_name,
                    text: record.text.clone(),
                };
                (Some(news), true)
            }
            Some(ToLead::Line { owners_left }) => {
                let news = BoardNews::Warned {
                    thread: record.thread.clone(),
                    post: record.id.clone(),
                    from: author.task().map(str::to_owned),
                    from_name,
                    text: record.text.clone(),
                    paths,
                    owners_left: *owners_left,
                    from_text: record.from_text,
                };
                (Some(news), false)
            }
            None => (None, false),
        };
        if let Some(news) = news {
            let when = if matches!(news, BoardNews::PassedUp { .. }) {
                ReadWhen::PassedUp
            } else {
                ReadWhen::OnTheBoard
            };
            self.tell(&context.goal, News::Board { board: news }, wakes)
                .await;
            if wakes {
                self.board_turn(&context.goal).await;
            }
            reached.push(Reached {
                task: None,
                is_person: false,
                name: "pilot".to_owned(),
                when,
            });
        }
        if record.kind == word(&CrewPostKind::Warning) && !settled.is_empty() {
            let news = BoardNews::WarnedSettled {
                thread: record.thread.clone(),
                tasks: settled.iter().map(|(task, _)| task.clone()).collect(),
                names: settled.iter().map(|(_, name)| name.clone()).collect(),
            };
            self.tell(&context.goal, News::Board { board: news }, false)
                .await;
        }
        if let Some(line) = &extra.for_lead {
            let news = BoardNews::Line { text: line.clone() };
            self.tell(&context.goal, News::Board { board: news }, false)
                .await;
        }
        if plan.is_to_person {
            reached.push(Reached {
                task: None,
                is_person: true,
                name: "you".to_owned(),
                when: ReadWhen::OnTheBoard,
            });
        }
        reached
    }
}

/// What the post changes of its thread, from how the thread is then: a decision settles it
/// whatever it is in, anything else moves it only while nobody settled it.
fn change_of(plan: &Plan, author: &Party, kind: CrewPostKind) -> CrewThreadChange {
    let only_from = if kind == CrewPostKind::Decision {
        Vec::new()
    } else {
        [
            CrewThreadState::Open,
            CrewThreadState::Answered,
            CrewThreadState::WithLead,
        ]
        .iter()
        .map(word)
        .collect()
    };
    CrewThreadChange {
        state: plan.thread_state.map(|state| word(&state)),
        only_from,
        passed_up: plan.passed_up.map(|why| why.map(|why| word(&why))),
        is_for_you: plan.is_for_you,
        can_wake: plan.can_wake.clone(),
        member_posts: if author.is_member() {
            CrewMemberPosts::AddOne
        } else {
            CrewMemberPosts::Keep
        },
    }
}

/// How far the post got to each recipient as it is kept: 駕駛員's news is on its way, the answer
/// a task waits for is read only once the message that wakes it is kept.
fn deliveries_of(
    plan: &Plan,
    post: &str,
    lead_name: Option<String>,
    now: Timestamp,
) -> Vec<CrewDeliveryRecord> {
    let delivery = |recipient: &str, name: Option<String>, stage: &str| CrewDeliveryRecord {
        post: post.to_owned(),
        recipient: recipient.to_owned(),
        name,
        stage: stage.to_owned(),
        changed_at: now,
    };
    let mut deliveries: Vec<CrewDeliveryRecord> = plan
        .tasks
        .iter()
        .filter_map(|(task, name, placed)| {
            let stage = match placed {
                Placement::Digest {
                    stage: Stage::Later,
                    ..
                } => "later",
                Placement::Digest { .. } | Placement::WakesWait => "pending",
                Placement::PassUp { .. } => "withdrawn",
                Placement::NotSent => return None,
            };
            Some(delivery(task, Some(name.clone()), stage))
        })
        .collect();
    if plan.lead.is_some() {
        deliveries.push(delivery(LEAD, lead_name, "delivered"));
    }
    if plan.is_to_person {
        deliveries.push(delivery(YOU, None, "pending"));
    }
    deliveries
}
