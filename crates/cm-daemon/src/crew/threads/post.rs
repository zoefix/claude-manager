//! Posting on a goal's board (〈貼文種類與收件人〉, 〈防吵與預算〉): who may post what and the
//! limits. Each author's posts go one at a time, so a limit holds however many calls come at
//! once. Where a post goes is `plan.rs`; keeping and delivering it is `carry.rs`.

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{
    ApiError, CrewBoardMode, CrewPostFact, CrewPostKind, CrewTaskState, CrewThreadState,
};
use cm_store::{CrewPostRecord, CrewThreadRecord};
use jiff::Timestamp;

use super::checks::{checked_paths, may_post, said_before, words};
use super::limits;
use super::record::{Party, state_of};
use super::route;
use super::{NewPost, Posted, SystemPost};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::invalid;
use crate::crew::goals::goal_not_found;
use crate::crew::persist::{refused, task_not_found};

/// What goes with a post besides what its author gave.
#[derive(Debug, Clone, Default)]
pub(super) struct Extra {
    pub(super) fact: Option<CrewPostFact>,
    pub(super) for_lead: Option<String>,
    /// Said once in the goal: kept only when that key was not said before.
    pub(super) once: Option<String>,
    /// A member without MCP wrote it as a `CM-POST` line.
    pub(super) from_text: bool,
}

/// The goal a post is for, and its author, as they are now.
pub(super) struct Context {
    pub(super) goal: String,
    /// Where paths may be given in full: the goal's folders and the author's worktree.
    pub(super) roots: Vec<String>,
    pub(super) repository: Option<PathBuf>,
    /// The project's setting.
    pub(super) setting: CrewBoardMode,
    /// As it works now: `lead_only` while the hour's budget is used.
    pub(super) mode: CrewBoardMode,
    pub(super) is_braked: bool,
    pub(super) author: Option<Task>,
    pub(super) lead_name: Option<String>,
}

/// A recipient as `to` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Named {
    Task(String),
    Lead,
    You,
}

impl Crew {
    /// `from_text`: read out of a `CM-POST` line; only a warning or an answer.
    pub(super) async fn post_as_member(
        self: &Arc<Self>,
        task: &str,
        post: NewPost,
        from_text: bool,
    ) -> Result<Posted, ApiError> {
        if from_text && !matches!(post.kind, CrewPostKind::Warning | CrewPostKind::Answer) {
            return Err(invalid(
                "kind",
                "from_text",
                "a CM-POST line is a warning or an answer",
            ));
        }
        self.check()?;
        let goal = {
            let state = self.state();
            let found = state.tasks.get(task).ok_or_else(|| task_not_found(task))?;
            if found.state == CrewTaskState::Closed || found.is_read_only {
                return Err(refused(&Refused("the task is closed")));
            }
            found.goal.clone()
        };
        let extra = Extra {
            from_text,
            ..Extra::default()
        };
        let posted = self
            .post_in(&goal, Party::Task(task.to_owned()), post, extra)
            .await?;
        posted.ok_or_else(said_before)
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
        let posted = self.post_in(goal, author, post, Extra::default()).await?;
        posted.ok_or_else(said_before)
    }

    pub(super) async fn post_from_system(
        self: &Arc<Self>,
        system: SystemPost,
    ) -> Result<Option<Posted>, ApiError> {
        if !self.state().goals.contains_key(&system.goal) {
            return Err(goal_not_found(&system.goal));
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
            once: system.once,
            from_text: false,
        };
        self.post_in(&system.goal, Party::System, post, extra).await
    }

    /// `None`: its `once` key was said before, and nothing was kept.
    async fn post_in(
        self: &Arc<Self>,
        goal: &str,
        author: Party,
        post: NewPost,
        extra: Extra,
    ) -> Result<Option<Posted>, ApiError> {
        let key = match &author {
            Party::Task(task) => task.clone(),
            other => format!("{}:{goal}", other.author_word()),
        };
        let lock = self.lock_of(&key);
        let _held = lock.lock().await;
        let now = Timestamp::now();
        let context = self.context(goal, &author)?;
        may_post(&author, &post, &context)?;
        let text = words(&author, post.kind, &post.text)?;
        let paths = route::normal(&post.paths, &context.roots, context.repository.as_deref());
        checked_paths(&post, &paths)?;
        let thread = self.thread_for(&context, &author, &post).await?;
        let recent = self.recent_posts(&context, &author, now).await?;
        let said = limits::Said {
            author: &author,
            kind: post.kind,
            text: &text,
            thread: post.thread.as_deref(),
        };
        if let Some(earlier) = limits::duplicate(&recent, &said, now) {
            return self.repeated(earlier).await.map(Some);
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
        let setting = state
            .project(&found.project)
            .map_or(CrewBoardMode::On, |project| project.view.board);
        let goal_id = found.id.clone();
        let repository = PathBuf::from(found.repository.as_deref().unwrap_or(&found.folder));
        drop(state);
        Ok(Context {
            mode: self.board_mode(&goal_id),
            is_braked: self.is_braked(&goal_id),
            lead_name: self.lead_name_of(&goal_id),
            goal: goal_id,
            roots,
            repository: Some(repository),
            setting,
            author: author_task,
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
        let is_decision = post.kind == CrewPostKind::Decision;
        match state_of(&found) {
            _ if *author == Party::System => Ok(Some(found)),
            CrewThreadState::Closed => Err(refused(&Refused(
                "the thread is closed: open a new one, or ask the pilot to open it again",
            ))),
            // A new decision replaces the one that stands.
            CrewThreadState::Decided if is_decision => Ok(Some(found)),
            CrewThreadState::Decided => Err(refused(&Refused(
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
    async fn repeated(&self, earlier: CrewPostRecord) -> Result<Posted, ApiError> {
        let thread = self.view_thread(&earlier.thread).await?;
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
}
