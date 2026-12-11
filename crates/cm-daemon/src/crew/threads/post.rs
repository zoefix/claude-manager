//! Posting on a goal's board (〈貼文種類與收件人〉, 〈防吵與預算〉): who may post what, to whom it
//! goes, and the limits; then it is kept and delivered by the board's own class (`deliver.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{
    ApiError, CrewBoardMode, CrewPassUp, CrewPostFact, CrewPostKind, CrewTaskState,
    CrewThreadState, MAX_CREW_POST_CHARS, MAX_CREW_POST_NAMED, MAX_CREW_POST_RECIPIENTS,
    TeamMemberRef,
};
use cm_store::{CrewDeliveryRecord, CrewPathKind, CrewPostRecord, CrewThreadRecord};
use jiff::Timestamp;

use super::deliver::{Placement, awaits, place};
use super::limits;
use super::record::{LEAD, Party, YOU, kind_of, paths_json, set_passed_up, set_state, state_of};
use super::route::{self, Paths};
use super::{BoardNews, NewPost, Posted, Reached, ReadWhen, SystemPost};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::{json, word};
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::goals::goal_not_found;
use crate::crew::news::News;
use crate::crew::persist::{refused, task_not_found};

/// Most words of a post kept, in bytes: 2,000 characters of any script fit.
const MAX_TEXT_BYTES: usize = 8 * 1024;

/// What goes with a post besides what its author gave.
#[derive(Debug, Clone, Default)]
pub(super) struct Extra {
    pub(super) fact: Option<CrewPostFact>,
    pub(super) for_lead: Option<String>,
}

/// The goal a post is for, and its author, as they are now.
struct Context {
    goal: String,
    project: String,
    /// Where paths may be given in full: the goal's folders and the author's worktree.
    roots: Vec<String>,
    repository: Option<PathBuf>,
    /// As it works now: `lead_only` while the hour's budget is used.
    mode: CrewBoardMode,
    is_braked: bool,
    author: Option<Task>,
    lead_name: Option<String>,
}

/// What 駕駛員 gets of a post.
#[derive(Debug, Clone)]
enum ToLead {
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

/// Where a post goes.
#[derive(Debug, Default)]
struct Plan {
    tasks: Vec<(String, String, Placement)>,
    lead: Option<ToLead>,
    is_to_person: bool,
    thread_state: Option<CrewThreadState>,
    passed_up: Option<CrewPassUp>,
    is_for_you: Option<bool>,
    can_wake: Option<Option<String>>,
    /// A question to a task: its recipient's time starts.
    is_timed: bool,
    notes: Vec<String>,
}

/// What is said for a recipient as `to` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Named {
    Task(String),
    Lead,
    You,
}

impl Crew {
    pub(super) async fn post_as_member(
        self: &Arc<Self>,
        task: &str,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.check()?;
        let goal = {
            let state = self.state();
            let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
            if found.state == CrewTaskState::Closed || found.is_read_only {
                return Err(refused(&Refused("the task is closed")));
            }
            found.goal.clone()
        };
        self.post_in(&goal, Party::Task(task.to_owned()), post, Extra::default())
            .await
    }

    pub(super) async fn post_as(
        self: &Arc<Self>,
        goal: &str,
        poster: super::Poster,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.check()?;
        let author = match poster {
            super::Poster::Lead => Party::Lead,
            super::Poster::Person => Party::You,
        };
        self.post_in(goal, author, post, Extra::default()).await
    }

    pub(super) async fn post_from_system(
        self: &Arc<Self>,
        system: SystemPost,
    ) -> Result<Option<Posted>, ApiError> {
        if !self.state().goals.contains_key(&system.goal) {
            return Err(goal_not_found(&system.goal));
        }
        if let Some(key) = system.once.clone() {
            let goal = system.goal.clone();
            let is_new = self
                .store
                .call(move |store| store.mark_crew_board_once(&goal, &key, Timestamp::now()))
                .await?;
            if !is_new {
                return Ok(None);
            }
        }
        let post = NewPost {
            kind: CrewPostKind::System,
            text: system.text,
            to: system.to,
            is_to_lead: false,
            is_to_all: false,
            paths: system.paths,
            thread: system.thread,
        };
        let extra = Extra {
            fact: system.fact,
            for_lead: system.for_lead,
        };
        self.post_in(&system.goal, Party::System, post, extra)
            .await
            .map(Some)
    }

    async fn post_in(
        self: &Arc<Self>,
        goal: &str,
        author: Party,
        post: NewPost,
        extra: Extra,
    ) -> Result<Posted, ApiError> {
        let now = Timestamp::now();
        let context = self.context(goal, &author)?;
        may_post(&author, post.kind, post.is_to_all, &context)?;
        let text = words(&author, post.kind, &post.text)?;
        let paths = route::normal(&post.paths, &context.roots, context.repository.as_deref());
        if post.kind == CrewPostKind::Claim && paths.kept.is_empty() {
            return Err(invalid(
                "paths",
                "empty",
                "a claim names the paths it will change, relative to the repository",
            ));
        }
        let thread = self.thread_for(&context, &author, &post).await?;
        let recent = self.recent_posts(&context, &author, now).await?;
        let said = limits::Said {
            author: &author,
            kind: post.kind,
            text: &text,
            thread: post.thread.as_deref(),
        };
        if let Some(earlier) = limits::duplicate(&recent, &said, now) {
            return self.repeated(&context, earlier).await;
        }
        if let Party::Task(task) = &author {
            limits::within(&recent, post.kind, paths.kept.len(), now)?;
            if post.kind == CrewPostKind::Question {
                let wanted = task.clone();
                let asked = self
                    .store
                    .call(move |store| store.crew_asked_questions(&wanted))
                    .await?;
                limits::open_questions(asked.len())?;
            }
        }
        let named = self.names(&context, &author, &post)?;
        let mut plan = self
            .plan(&context, &author, &post, &named, &paths, thread.as_ref())
            .await?;
        let mut notes = paths.notes.clone();
        notes.append(&mut plan.notes);
        plan.notes = notes;
        self.carry_out(context, author, post, text, paths, thread, plan, extra, now)
            .await
    }

    fn context(&self, goal: &str, author: &Party) -> Result<Context, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        if found.is_archived {
            return Err(refused(&Refused(
                "the goal is archived: its board takes no posts",
            )));
        }
        let project = state.project(&found.project);
        let author_task = match author {
            Party::Task(task) => Some(
                state
                    .tasks
                    .get(task)
                    .cloned()
                    .ok_or_else(|| task_not_found(task))?,
            ),
            _ => None,
        };
        let mut roots: Vec<String> = [&found.repository, &found.worktree]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        roots.push(found.folder.clone());
        if let Some(worktree) = author_task.as_ref().and_then(|task| task.worktree.clone()) {
            roots.push(worktree);
        }
        let lead_name = project.and_then(|project| {
            project
                .view
                .members
                .iter()
                .find(|member| {
                    member.is_lead
                        && matches!(member.worker, TeamMemberRef::Account(account) if Some(account) == found.lead)
                })
                .map(|member| member.name.clone())
        });
        let goal_id = found.id.clone();
        let repository = PathBuf::from(found.repository.as_deref().unwrap_or(&found.folder));
        let project_id = found.project.clone();
        drop(state);
        Ok(Context {
            mode: self.board_mode(&goal_id),
            is_braked: self.is_braked(&goal_id),
            goal: goal_id,
            project: project_id,
            roots,
            repository: Some(repository),
            author: author_task,
            lead_name,
        })
    }

    /// The thread a post joins, when it names one.
    async fn thread_for(
        &self,
        context: &Context,
        author: &Party,
        post: &NewPost,
    ) -> Result<Option<CrewThreadRecord>, ApiError> {
        let Some(id) = post.thread.clone().filter(|id| !id.trim().is_empty()) else {
            if post.kind == CrewPostKind::Answer {
                return Err(invalid(
                    "thread",
                    "missing",
                    "an answer goes in the thread of the question it answers",
                ));
            }
            return Ok(None);
        };
        let found = self.store.call(move |store| store.crew_thread(&id)).await?;
        let found = found.filter(|thread| thread.goal == context.goal);
        let Some(found) = found else {
            // Claude Manager's own words open a thread of their own instead.
            if *author == Party::System {
                return Ok(None);
            }
            return Err(invalid(
                "thread",
                "unknown",
                "the goal's board has no such thread: board op read lists them",
            ));
        };
        match state_of(&found) {
            CrewThreadState::Closed if *author != Party::System => Err(refused(&Refused(
                "the thread is closed: open a new one, or ask the pilot to open it again",
            ))),
            CrewThreadState::Decided if *author != Party::System => Err(refused(&Refused(
                "the thread is decided: the decision stands; open a new thread if something \
                 changed",
            ))),
            _ => Ok(Some(found)),
        }
    }

    async fn recent_posts(
        &self,
        context: &Context,
        author: &Party,
        now: Timestamp,
    ) -> Result<Vec<CrewPostRecord>, ApiError> {
        let since = now
            .checked_sub(limits::RATE_WINDOW)
            .unwrap_or(Timestamp::UNIX_EPOCH);
        let (goal, task) = (context.goal.clone(), author.task().map(str::to_owned));
        let recent = self
            .store
            .call(move |store| match task {
                Some(task) => store.crew_task_posts_since(&task, since),
                None => store.crew_goal_posts_since(&goal, since),
            })
            .await?;
        Ok(recent)
    }

    /// A post said again: nothing is sent, the thread is shown as it is.
    async fn repeated(
        &self,
        context: &Context,
        earlier: CrewPostRecord,
    ) -> Result<Posted, ApiError> {
        let thread = self.thread_of(&context.project, &earlier.thread).await?;
        Ok(Posted {
            post: earlier.id,
            thread,
            reached: Vec::new(),
            notes: vec![
                "you said the same within the last 30 minutes: it was not sent again".to_owned(),
            ],
            is_duplicate: true,
        })
    }

    /// The recipients `to` and `is_to_lead` name, each once.
    fn names(
        &self,
        context: &Context,
        author: &Party,
        post: &NewPost,
    ) -> Result<Vec<Named>, ApiError> {
        let mut named = Vec::new();
        if *author == Party::System {
            // Claude Manager's own facts leave out who is gone.
            let state = self.state();
            for task in &post.to {
                let is_there = state.tasks.get(task).is_some_and(|found| {
                    found.goal == context.goal && found.state != CrewTaskState::Closed
                });
                let one = Named::Task(task.clone());
                if is_there && !named.contains(&one) {
                    named.push(one);
                }
            }
            return Ok(named);
        }
        if post.is_to_lead {
            named.push(Named::Lead);
        }
        for said in &post.to {
            let said = said.trim();
            let lower = said.to_lowercase();
            let one = match lower.as_str() {
                "" => continue,
                "pilot" | "lead" | "駕駛員" | "驾驶员" => Named::Lead,
                "you" | "person" | "user" => Named::You,
                _ => Named::Task(self.named_task(&context.goal, said)?),
            };
            if !named.contains(&one) {
                named.push(one);
            }
        }
        if author.is_member() && named.contains(&Named::You) {
            return Err(invalid(
                "to",
                "person",
                "members ask the person with ask (to: you), not on the board",
            ));
        }
        if let Some(task) = author.task()
            && named.contains(&Named::Task(task.to_owned()))
        {
            return Err(invalid("to", "self", "a post is not for its own author"));
        }
        let tasks = named
            .iter()
            .filter(|one| matches!(one, Named::Task(_)))
            .count();
        if post.kind == CrewPostKind::Warning && tasks > MAX_CREW_POST_NAMED {
            return Err(invalid(
                "to",
                "too_many",
                format!(
                    "a warning names at most {MAX_CREW_POST_NAMED} tasks; the owners of its \
                     paths are found by themselves"
                ),
            ));
        }
        if post.kind == CrewPostKind::Question && named.len() > 1 {
            return Err(invalid(
                "to",
                "too_many",
                "a question goes to exactly one: one task, or the pilot",
            ));
        }
        Ok(named)
    }

    /// Who gets the post, and how the thread stands after it.
    async fn plan(
        self: &Arc<Self>,
        context: &Context,
        author: &Party,
        post: &NewPost,
        named: &[Named],
        paths: &Paths,
        thread: Option<&CrewThreadRecord>,
    ) -> Result<Plan, ApiError> {
        let kind = post.kind;
        let mut plan = Plan::default();
        let is_member = author.is_member();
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
        let is_too_long = is_member
            && thread.is_some_and(|thread| {
                thread.member_posts as usize >= cm_proto::MAX_CREW_THREAD_MEMBER_POSTS
                    || (state_of(thread) == CrewThreadState::WithLead
                        && thread.passed_up.as_deref() == Some("too_long"))
            });
        let is_lead_only = is_member && context.mode == CrewBoardMode::LeadOnly;
        if is_lead_only && context.is_braked {
            plan.notes.push(
                "the board used its turns for this hour: members' posts reach the pilot only \
                 until the hour ends"
                    .to_owned(),
            );
        }
        match kind {
            CrewPostKind::Claim => {
                plan.thread_state = Some(CrewThreadState::Open);
            }
            CrewPostKind::System => {
                for task in named.iter().filter_map(|one| match one {
                    Named::Task(task) => Some(task.clone()),
                    _ => None,
                }) {
                    self.add_task(&mut plan, &task, kind, false, None);
                }
            }
            CrewPostKind::Question if is_lead_only || is_too_long => {
                let why = if is_too_long {
                    CrewPassUp::TooLong
                } else {
                    CrewPassUp::LeadOnly
                };
                pass_up(&mut plan, why, None, None);
            }
            CrewPostKind::Question => {
                let to = match named.first() {
                    Some(one) => one.clone(),
                    None => match the_other(author, &posts, &deliveries) {
                        Some(other) => other,
                        None => {
                            let owners = self
                                .find_owners(&context.goal, author.task(), &paths.routed)
                                .await;
                            match owners.into_iter().next() {
                                Some(owner) => Named::Task(owner),
                                None if is_member => {
                                    return Err(invalid(
                                        "to",
                                        "no_owner",
                                        "no task of the goal works on those paths: name the \
                                         task to ask (board op peers lists them), or ask the \
                                         pilot",
                                    ));
                                }
                                None => {
                                    return Err(invalid("to", "missing", "name the task to ask"));
                                }
                            }
                        }
                    },
                };
                plan.thread_state = Some(CrewThreadState::Open);
                plan.passed_up = None;
                match to {
                    Named::Lead => pass_up(&mut plan, CrewPassUp::Named, None, None),
                    Named::You => {
                        plan.is_to_person = true;
                        plan.is_for_you = Some(true);
                    }
                    Named::Task(task) => {
                        let placed = self.add_task(&mut plan, &task, kind, is_member, None);
                        match placed {
                            Some(Placement::PassUp { can_wake }) => {
                                let wake = can_wake.then(|| task.clone());
                                pass_up(&mut plan, CrewPassUp::CannotAnswer, Some(task), wake);
                            }
                            Some(Placement::NotSent) | None => {
                                if is_member {
                                    pass_up(&mut plan, CrewPassUp::CannotAnswer, Some(task), None);
                                } else {
                                    return Err(refused(&Refused("that task is closed")));
                                }
                            }
                            // Only a member's question goes up when nobody answers it.
                            Some(_) => plan.is_timed = is_member,
                        }
                    }
                }
            }
            CrewPostKind::Answer => {
                let Some(question) = posts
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
                    // Asked in this thread, whatever became of it since.
                    let questions: Vec<String> = posts
                        .iter()
                        .filter(|post| kind_of(post) == CrewPostKind::Question)
                        .map(|post| post.id.clone())
                        .collect();
                    let (thread_id, me) = (question.thread.clone(), task.clone());
                    let was_asked = self
                        .store
                        .call(move |store| {
                            Ok(store
                                .crew_thread_deliveries(&thread_id)?
                                .iter()
                                .any(|delivery| {
                                    delivery.recipient == me && questions.contains(&delivery.post)
                                }))
                        })
                        .await?;
                    if !was_asked {
                        return Err(refused(&Refused(
                            "only the one asked, the pilot or the person answers a question; \
                             post a warning if you know something",
                        )));
                    }
                }
                if is_too_long {
                    pass_up(&mut plan, CrewPassUp::TooLong, None, None);
                } else if is_lead_only {
                    plan.lead = Some(ToLead::Line { owners_left: 0 });
                    plan.thread_state = Some(CrewThreadState::WithLead);
                    plan.passed_up = Some(CrewPassUp::LeadOnly);
                } else {
                    plan.thread_state = Some(CrewThreadState::Answered);
                    plan.passed_up = None;
                    plan.is_for_you = Some(false);
                    plan.can_wake = Some(None);
                    match Party::author_of(&question) {
                        Party::Task(asker) => {
                            let thread_id = question.thread.clone();
                            self.add_task(&mut plan, &asker, kind, false, Some(&thread_id));
                        }
                        Party::Lead => plan.lead = Some(ToLead::Answered),
                        Party::You => plan.is_to_person = true,
                        Party::System => {}
                    }
                }
            }
            CrewPostKind::Warning if is_too_long => {
                pass_up(&mut plan, CrewPassUp::TooLong, None, None);
            }
            CrewPostKind::Warning if is_lead_only => {
                plan.lead = Some(ToLead::Line { owners_left: 0 });
            }
            CrewPostKind::Warning | CrewPostKind::Decision => {
                let mut tasks: Vec<String> = named
                    .iter()
                    .filter_map(|one| match one {
                        Named::Task(task) => Some(task.clone()),
                        _ => None,
                    })
                    .collect();
                if named.contains(&Named::Lead) {
                    plan.lead = Some(ToLead::Line { owners_left: 0 });
                }
                if named.contains(&Named::You) {
                    plan.is_to_person = true;
                }
                let is_to_everyone = post.is_to_all
                    || (kind == CrewPostKind::Decision && named.is_empty() && thread.is_none());
                if is_to_everyone {
                    tasks = self.open_tasks_of(&context.goal);
                } else if kind == CrewPostKind::Warning {
                    if let Some(opener) = thread.and_then(|_| posts.first()).map(Party::author_of)
                        && let Party::Task(opener) = opener
                        && Some(opener.as_str()) != author.task()
                        && !tasks.contains(&opener)
                    {
                        tasks.push(opener);
                    }
                    let owners: Vec<String> = self
                        .find_owners(&context.goal, author.task(), &paths.routed)
                        .await
                        .into_iter()
                        .filter(|owner| !tasks.contains(owner))
                        .collect();
                    if tasks.len() + owners.len() > MAX_CREW_POST_RECIPIENTS {
                        plan.notes.push(format!(
                            "{} tasks work on those paths, too many to send it to: the pilot \
                             was told instead",
                            owners.len()
                        ));
                        plan.lead = Some(ToLead::Line {
                            owners_left: owners.len(),
                        });
                    } else {
                        tasks.extend(owners);
                    }
                    if tasks.is_empty() && plan.lead.is_none() && !plan.is_to_person {
                        plan.notes.push(
                            "no task works on those paths: the pilot was told instead".to_owned(),
                        );
                        plan.lead = Some(ToLead::Line { owners_left: 0 });
                    }
                }
                // A decision in its thread answers what someone there waits for.
                let awaited = thread
                    .filter(|_| kind == CrewPostKind::Decision)
                    .map(|thread| thread.id.as_str());
                for task in &tasks {
                    self.add_task(&mut plan, task, kind, false, awaited);
                }
                if kind == CrewPostKind::Decision {
                    plan.thread_state = Some(CrewThreadState::Decided);
                    plan.passed_up = None;
                    plan.is_for_you = Some(false);
                    plan.can_wake = Some(None);
                } else if thread.is_none() {
                    plan.thread_state = Some(CrewThreadState::Open);
                }
            }
        }
        Ok(plan)
    }

    /// Adds the task with where the post goes for it; `None` when it is not the goal's.
    fn add_task(
        &self,
        plan: &mut Plan,
        task: &str,
        kind: CrewPostKind,
        is_member_question: bool,
        awaited_in: Option<&str>,
    ) -> Option<Placement> {
        let state = self.state();
        let found = state.tasks.get(task)?;
        let is_awaited = awaited_in.is_some_and(|thread| awaits(found, thread));
        let placed = place(
            found,
            kind,
            is_member_question,
            is_awaited,
            self.is_live(&found.worker),
            false,
        );
        plan.tasks
            .push((task.to_owned(), found.member_name.clone(), placed));
        Some(placed)
    }

    fn open_tasks_of(&self, goal: &str) -> Vec<String> {
        self.state()
            .tasks
            .values()
            .filter(|task| {
                task.goal == goal && task.state != CrewTaskState::Closed && !task.is_read_only
            })
            .map(|task| task.id.clone())
            .collect()
    }

    #[expect(clippy::too_many_arguments, reason = "one step of one post")]
    async fn carry_out(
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
    ) -> Result<Posted, ApiError> {
        let post_id = crate::team::live::token("p");
        let mut thread = thread.unwrap_or_else(|| CrewThreadRecord {
            id: crate::team::live::token("h"),
            goal: context.goal.clone(),
            kind: word(&post.kind),
            state: word(&CrewThreadState::Open),
            passed_up: None,
            is_for_you: false,
            can_wake: None,
            member_posts: 0,
            created_at: now,
            updated_at: now,
        });
        thread.updated_at = now;
        if author.is_member() {
            thread.member_posts = thread.member_posts.saturating_add(1);
        }
        if let Some(state) = plan.thread_state {
            set_state(&mut thread, state);
        }
        if plan.thread_state.is_some() || plan.passed_up.is_some() {
            set_passed_up(&mut thread, plan.passed_up);
        }
        if let Some(is_for_you) = plan.is_for_you {
            thread.is_for_you = is_for_you;
        }
        if let Some(can_wake) = &plan.can_wake {
            thread.can_wake.clone_from(can_wake);
        }
        let (author_member, author_name) = match &context.author {
            Some(task) => (task.member.clone(), Some(task.member_name.clone())),
            None if author == Party::Lead => (None, context.lead_name.clone()),
            None => (None, None),
        };
        let record = CrewPostRecord {
            seq: 0,
            id: post_id.clone(),
            thread: thread.id.clone(),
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
            due_left: plan.is_timed.then_some(super::answer::UNANSWERED_MS),
            created_at: now,
        };
        let mut deliveries = Vec::new();
        for (task, name, placed) in &plan.tasks {
            let stage = match placed {
                Placement::Digest {
                    stage: crate::crew::board::Stage::Later,
                    ..
                } => "later",
                Placement::Digest { .. } => "pending",
                // It reads it in the message that wakes it.
                Placement::WakesWait => "read",
                Placement::PassUp { .. } => "withdrawn",
                Placement::NotSent => continue,
            };
            deliveries.push(delivery(&post_id, task, Some(name.clone()), stage, now));
        }
        if plan.lead.is_some() {
            deliveries.push(delivery(
                &post_id,
                LEAD,
                context.lead_name.clone(),
                "pending",
                now,
            ));
        }
        if plan.is_to_person {
            deliveries.push(delivery(&post_id, YOU, None, "pending", now));
        }
        let kept = (thread.clone(), record.clone(), deliveries);
        self.store
            .call(move |store| store.add_crew_post(&kept.0, &kept.1, &kept.2))
            .await?;
        if post.kind == CrewPostKind::Claim
            && let Some(task) = author.task()
        {
            let (wanted, claimed) = (task.to_owned(), paths.kept.clone());
            let added = self
                .store
                .call(move |store| {
                    store.add_crew_task_paths(&wanted, CrewPathKind::Claimed, &claimed)
                })
                .await;
            match added {
                Ok(added) => {
                    let mut state = self.state();
                    let claims = state.board.claims.entry(task.to_owned()).or_default();
                    claims.extend(added);
                }
                Err(error) => {
                    tracing::warn!(task, code = %error.code, "could not keep what a task claimed");
                }
            }
        }
        if !matches!(post.kind, CrewPostKind::Question | CrewPostKind::Claim)
            && plan
                .thread_state
                .is_some_and(|state| state != CrewThreadState::Open)
        {
            self.end_dues(&thread.id).await;
        }
        let reached = self
            .deliver_plan(&context, &author, &record, &plan, &extra)
            .await;
        let mut touched: Vec<String> = plan.tasks.iter().map(|(task, ..)| task.clone()).collect();
        touched.extend(author.task().map(str::to_owned));
        self.refresh_marks(&touched).await;
        self.refresh_waiting(&context.goal).await;
        let view = self.thread_of(&context.project, &thread.id).await?;
        self.publish_threads(&context.goal, vec![view.clone()]);
        Ok(Posted {
            post: post_id,
            thread: view,
            reached,
            notes: plan.notes,
            is_duplicate: false,
        })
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
        match &plan.lead {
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
                };
                self.tell(&context.goal, News::Board { board: news }, true)
                    .await;
                self.board_turn(&context.goal).await;
                reached.push(lead_reached(ReadWhen::PassedUp));
            }
            Some(ToLead::Answered) => {
                let news = BoardNews::Answered {
                    thread: record.thread.clone(),
                    post: record.id.clone(),
                    by: author.task().map(str::to_owned),
                    by_name: from_name,
                    text: record.text.clone(),
                };
                self.tell(&context.goal, News::Board { board: news }, true)
                    .await;
                self.board_turn(&context.goal).await;
                reached.push(lead_reached(ReadWhen::OnTheBoard));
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
                };
                self.tell(&context.goal, News::Board { board: news }, false)
                    .await;
                reached.push(lead_reached(ReadWhen::OnTheBoard));
            }
            None => {}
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

/// The question goes to 駕駛員: it wakes it, and the thread is its own until it settles it.
fn pass_up(plan: &mut Plan, why: CrewPassUp, meant_for: Option<String>, can_wake: Option<String>) {
    plan.lead = Some(ToLead::PassedUp { why, meant_for });
    plan.thread_state = Some(CrewThreadState::WithLead);
    plan.passed_up = Some(why);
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
    let withdrawn = super::record::stage_word(cm_proto::CrewPostStage::Withdrawn);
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

fn lead_reached(when: ReadWhen) -> Reached {
    Reached {
        task: None,
        is_person: false,
        name: "pilot".to_owned(),
        when,
    }
}

fn delivery(
    post: &str,
    recipient: &str,
    name: Option<String>,
    stage: &str,
    now: Timestamp,
) -> CrewDeliveryRecord {
    CrewDeliveryRecord {
        post: post.to_owned(),
        recipient: recipient.to_owned(),
        name,
        stage: stage.to_owned(),
        changed_at: now,
    }
}

/// What each author may post.
fn may_post(
    author: &Party,
    kind: CrewPostKind,
    is_to_all: bool,
    context: &Context,
) -> Result<(), ApiError> {
    let is_allowed = match author {
        Party::Task(_) => matches!(
            kind,
            CrewPostKind::Question
                | CrewPostKind::Answer
                | CrewPostKind::Warning
                | CrewPostKind::Claim
        ),
        Party::Lead | Party::You => matches!(
            kind,
            CrewPostKind::Question
                | CrewPostKind::Answer
                | CrewPostKind::Warning
                | CrewPostKind::Decision
        ),
        Party::System => kind == CrewPostKind::System,
    };
    if !is_allowed {
        let why = match (author, kind) {
            (Party::Task(_), CrewPostKind::Decision) => {
                "only the pilot and the person decide: ask the pilot, or post a warning"
            }
            _ => "this kind of post is not yours to make",
        };
        return Err(invalid("kind", "not_yours", why));
    }
    if is_to_all && author.is_member() {
        return Err(invalid(
            "to",
            "all",
            "only the pilot and the person post to everyone",
        ));
    }
    if author.is_member() && context.mode == CrewBoardMode::Off {
        return Err(refused(&Refused("the project's board is off")));
    }
    Ok(())
}

/// The post's words, checked.
fn words(author: &Party, kind: CrewPostKind, text: &str) -> Result<String, ApiError> {
    let text = validate::text("text", text, MAX_TEXT_BYTES)?;
    let text = text.trim().to_owned();
    if text.is_empty() && kind != CrewPostKind::Claim {
        return Err(invalid("text", "empty", "the post is empty"));
    }
    if text.chars().count() > MAX_CREW_POST_CHARS {
        return Err(invalid(
            "text",
            "too_long",
            format!(
                "a post has at most {MAX_CREW_POST_CHARS} characters: give file:line, not long \
                 code"
            ),
        ));
    }
    if *author != Party::System {
        validate::no_secret("text", &text)?;
    }
    Ok(text)
}
