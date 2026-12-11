//! Where a post goes (〈貼文種類與收件人〉): the one named, the owners of its paths, the other
//! side of its thread, or 駕駛員; and how its thread stands after it.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewBoardMode, CrewPassUp, CrewPostKind, CrewPostStage, CrewThreadState,
    MAX_CREW_THREAD_MEMBER_POSTS,
};
use cm_store::{CrewDeliveryRecord, CrewPostRecord, CrewThreadRecord};

use super::NewPost;
use super::deliver::{Placement, awaits};
use super::post::{Context, Named};
use super::record::{Party, kind_of, stage_word, state_of};
use super::route::Paths;
use super::spread::tasks_of;
use crate::crew::Crew;
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::invalid;
use crate::crew::persist::refused;

/// What 駕駛員 gets of a post.
#[derive(Debug, Clone)]
pub(super) enum ToLead {
    /// Its to answer or decide: it wakes.
    PassedUp {
        why: CrewPassUp,
        meant_for: Option<String>,
    },
    /// The answer to its own question: it wakes.
    Answered,
    /// A line with its next news.
    Line { owners_left: usize },
}

/// Where a post goes, and what it changes of its thread (`None`: nothing).
#[derive(Debug, Default)]
pub(super) struct Plan {
    pub(super) tasks: Vec<(String, String, Placement)>,
    pub(super) lead: Option<ToLead>,
    pub(super) is_to_person: bool,
    pub(super) thread_state: Option<CrewThreadState>,
    pub(super) passed_up: Option<Option<CrewPassUp>>,
    pub(super) is_for_you: Option<bool>,
    pub(super) can_wake: Option<Option<String>>,
    /// A member's question to a task: its recipient's time starts.
    pub(super) is_timed: bool,
    pub(super) notes: Vec<String>,
}

impl Plan {
    /// The thread is settled by this post: nobody waits for anybody in it.
    pub(super) fn settles(&mut self, state: CrewThreadState) {
        self.thread_state = Some(state);
        self.passed_up = Some(None);
        self.is_for_you = Some(false);
        self.can_wake = Some(None);
    }
}

/// A thread as a plan reads it.
pub(super) struct Thread<'a> {
    pub(super) record: Option<&'a CrewThreadRecord>,
    pub(super) posts: Vec<CrewPostRecord>,
    pub(super) deliveries: Vec<CrewDeliveryRecord>,
}

impl Crew {
    /// Who gets the post, and how the thread stands after it.
    pub(super) async fn plan(
        self: &Arc<Self>,
        context: &Context,
        author: &Party,
        post: &NewPost,
        named: &[Named],
        paths: &Paths,
        thread: Option<&CrewThreadRecord>,
    ) -> Result<Plan, ApiError> {
        let (posts, deliveries) = match thread {
            Some(thread) => {
                let id = thread.id.clone();
                self.store
                    .call(move |store| {
                        Ok((
                            store.crew_thread_posts(&id)?,
                            store.crew_thread_deliveries(&id)?,
                        ))
                    })
                    .await?
            }
            None => (Vec::new(), Vec::new()),
        };
        let thread = Thread {
            record: thread,
            posts,
            deliveries,
        };
        let mut plan = Plan::default();
        let is_member = author.is_member();
        // The thread had 4 members' posts and is 駕駛員's: what members say goes there.
        let is_passed_long = thread.record.is_some_and(|thread| {
            state_of(thread) == CrewThreadState::WithLead
                && thread.passed_up.as_deref() == Some("too_long")
        });
        let is_too_long = is_member
            && (is_passed_long
                || thread.record.is_some_and(|thread| {
                    thread.member_posts as usize >= MAX_CREW_THREAD_MEMBER_POSTS
                }));
        let is_lead_only = is_member && context.mode == CrewBoardMode::LeadOnly;
        if is_lead_only && context.is_braked {
            plan.notes.push(
                "the board used its turns for this hour: members' posts reach the pilot only \
                 until the hour ends"
                    .to_owned(),
            );
        }
        match post.kind {
            CrewPostKind::Claim => plan.thread_state = Some(CrewThreadState::Open),
            CrewPostKind::System => {
                for task in tasks_of(named) {
                    self.add_task(&mut plan, &task, post.kind, false, None);
                }
            }
            CrewPostKind::Question if is_too_long => {
                pass_up(&mut plan, CrewPassUp::TooLong, None, None);
            }
            CrewPostKind::Question if is_lead_only => {
                pass_up(&mut plan, CrewPassUp::LeadOnly, None, None);
            }
            CrewPostKind::Question => {
                self.plan_question(&mut plan, context, author, named, paths, &thread)
                    .await?;
            }
            CrewPostKind::Answer => {
                let limits = (is_too_long, is_passed_long, is_lead_only);
                self.plan_answer(&mut plan, author, &thread, limits).await?;
            }
            CrewPostKind::Warning if is_too_long => {
                if is_passed_long {
                    plan.lead = Some(ToLead::Line { owners_left: 0 });
                } else {
                    pass_up(&mut plan, CrewPassUp::TooLong, None, None);
                }
            }
            CrewPostKind::Warning if is_lead_only => {
                plan.lead = Some(ToLead::Line { owners_left: 0 });
            }
            CrewPostKind::Warning | CrewPostKind::Decision => {
                self.plan_spread(&mut plan, context, author, post, named, paths, &thread)
                    .await;
            }
        }
        Ok(plan)
    }

    async fn plan_question(
        self: &Arc<Self>,
        plan: &mut Plan,
        context: &Context,
        author: &Party,
        named: &[Named],
        paths: &Paths,
        thread: &Thread<'_>,
    ) -> Result<(), ApiError> {
        let is_member = author.is_member();
        let to = match named.first() {
            Some(one) => one.clone(),
            None => match the_other(author, &thread.posts, &thread.deliveries) {
                Some(other) => other,
                None => {
                    let owners = self
                        .find_owners(&context.goal, author.task(), &paths.routed)
                        .await;
                    match owners.into_iter().next() {
                        Some(owner) => Named::Task(owner),
                        // Nobody found by its paths, or only accounts it may not cross into:
                        // 駕駛員 is asked.
                        None if is_member && !paths.routed.is_empty() => {
                            plan.notes.push(
                                "no task of the goal was found for those paths: the pilot was \
                                 asked instead"
                                    .to_owned(),
                            );
                            plan.thread_state = Some(CrewThreadState::Open);
                            pass_up(plan, CrewPassUp::CannotAnswer, None, None);
                            return Ok(());
                        }
                        None if is_member => {
                            return Err(invalid(
                                "to",
                                "no_owner",
                                "name the task to ask (board op peers lists them), give the \
                                 paths the question is about, or ask the pilot",
                            ));
                        }
                        None => return Err(invalid("to", "missing", "name the task to ask")),
                    }
                }
            },
        };
        plan.thread_state = Some(CrewThreadState::Open);
        plan.passed_up = Some(None);
        match to {
            Named::Lead => pass_up(plan, CrewPassUp::Named, None, None),
            Named::You => {
                plan.is_to_person = true;
                plan.is_for_you = Some(true);
            }
            Named::Task(task) => {
                match self.add_task(plan, &task, CrewPostKind::Question, is_member, None) {
                    Some(Placement::PassUp { can_wake }) => {
                        let wake = can_wake.then(|| task.clone());
                        pass_up(plan, CrewPassUp::CannotAnswer, Some(task), wake);
                    }
                    Some(Placement::NotSent) | None if is_member => {
                        pass_up(plan, CrewPassUp::CannotAnswer, Some(task), None);
                    }
                    Some(Placement::NotSent) | None => {
                        return Err(refused(&Refused("that task is closed")));
                    }
                    // Only a member's question goes up when nobody answers it.
                    Some(_) => plan.is_timed = is_member,
                }
            }
        }
        Ok(())
    }

    /// An answer goes to whoever asked. Past the thread's limit or while the board is 駕駛員's
    /// only, a member's answer goes to 駕駛員 instead, but for one the asker waits for, and for
    /// 駕駛員's own question.
    async fn plan_answer(
        self: &Arc<Self>,
        plan: &mut Plan,
        author: &Party,
        thread: &Thread<'_>,
        (is_too_long, is_passed_long, is_lead_only): (bool, bool, bool),
    ) -> Result<(), ApiError> {
        let Some(question) = thread
            .posts
            .iter()
            .rev()
            .find(|post| {
                kind_of(post) == CrewPostKind::Question && Party::author_of(post) != *author
            })
            .cloned()
        else {
            return Err(invalid(
                "thread",
                "no_question",
                "the thread has no question to answer",
            ));
        };
        if let Party::Task(task) = author {
            // Asked in this thread, whatever became of that since.
            let was_asked = thread.deliveries.iter().any(|delivery| {
                delivery.recipient == *task
                    && thread.posts.iter().any(|post| {
                        post.id == delivery.post && kind_of(post) == CrewPostKind::Question
                    })
            });
            if !was_asked {
                return Err(refused(&Refused(
                    "only the one asked, the pilot or the person answers a question; post a \
                     warning if you know something",
                )));
            }
        }
        let asker = Party::author_of(&question);
        let is_awaited = match &asker {
            Party::Task(asker) => self
                .state()
                .tasks
                .get(asker)
                .is_some_and(|found| awaits(found, &question.thread)),
            _ => false,
        };
        let is_held_back = (is_too_long || is_lead_only) && !is_awaited && asker != Party::Lead;
        if is_held_back {
            if is_too_long && !is_passed_long {
                pass_up(plan, CrewPassUp::TooLong, None, None);
            } else if is_too_long {
                plan.lead = Some(ToLead::Line { owners_left: 0 });
            } else {
                plan.lead = Some(ToLead::Line { owners_left: 0 });
                plan.thread_state = Some(CrewThreadState::WithLead);
                plan.passed_up = Some(Some(CrewPassUp::LeadOnly));
            }
            return Ok(());
        }
        if !is_too_long {
            plan.settles(CrewThreadState::Answered);
        }
        match asker {
            Party::Task(asker) => {
                let awaited = question.thread.clone();
                self.add_task(plan, &asker, CrewPostKind::Answer, false, Some(&awaited));
            }
            Party::Lead => plan.lead = Some(ToLead::Answered),
            Party::You => plan.is_to_person = true,
            Party::System => {}
        }
        Ok(())
    }
}

/// The question goes to 駕駛員: it wakes it, and the thread is its own until it settles it.
fn pass_up(plan: &mut Plan, why: CrewPassUp, meant_for: Option<String>, can_wake: Option<String>) {
    plan.lead = Some(ToLead::PassedUp { why, meant_for });
    plan.thread_state = Some(CrewThreadState::WithLead);
    plan.passed_up = Some(Some(why));
    plan.can_wake = Some(can_wake);
    plan.is_timed = false;
    let note = match why {
        CrewPassUp::Named => return,
        CrewPassUp::CannotAnswer => "the task asked cannot answer now: the pilot was asked instead",
        CrewPassUp::TooLong => {
            "the thread has had 4 posts of members: it went to the pilot, and your posts in it \
             reach the pilot only until it decides or opens it again"
        }
        CrewPassUp::LeadOnly => "the board reaches the pilot only: it was asked instead",
        _ => "it went to the pilot",
    };
    plan.notes.push(note.to_owned());
}

/// In a thread, the one a follow-up question is for: the other side of its first question.
fn the_other(
    author: &Party,
    posts: &[CrewPostRecord],
    deliveries: &[CrewDeliveryRecord],
) -> Option<Named> {
    let first = posts.first()?;
    let opener = Party::author_of(first);
    if opener != *author {
        return Some(named_of(opener));
    }
    // The opener asks again: the one its first post went to (駕駛員 once it went up), else
    // whoever else wrote in it.
    let withdrawn = stage_word(CrewPostStage::Withdrawn);
    deliveries
        .iter()
        .filter(|delivery| delivery.post == first.id && delivery.stage != withdrawn)
        .map(|delivery| Party::from_key(&delivery.recipient))
        .find(|party| party != author && *party != Party::You)
        .or_else(|| {
            posts
                .iter()
                .map(Party::author_of)
                .find(|party| party != author && *party != Party::System)
        })
        .map(named_of)
}

fn named_of(party: Party) -> Named {
    match party {
        Party::Task(task) => Named::Task(task),
        Party::You => Named::You,
        Party::Lead | Party::System => Named::Lead,
    }
}
