//! 協作討論板 (`docs/crew-board.md`): one board per goal, where members ask, answer, warn and
//! claim, 駕駛員 and the person decide, and the daemon says facts (`system`). Information moves
//! sideways; decisions go up. The daemon works out every recipient, brake and budget from facts;
//! nothing here assigns, moves, approves or merges.
//!
//! A board post has its own delivery class (〈送達〉): it never lets a parked task go on by itself
//! and never ends what a task waits for, except the answer it waits for with `wait{answer}`.
//! Each task has at most one board digest waiting for it, which new posts join; it is an
//! [`Unread`](super::board::Unread) marked as the board's, outside the cap on unread messages and
//! after 駕駛員's and the person's words. Posts are kept in the board's tables only, never in a
//! task's history.
//!
//! The API below is what the tools (`board`, `wait{answer}`, the lead's `board`), the app's
//! `crew.board*` calls, the news and the prompts use. It answers in cm-proto's board types. Every
//! text a model or person wrote comes back as data, never framed as instructions; callers put it
//! inside their own boundaries.

mod answer;
mod budget;
mod deliver;
mod know;
mod limits;
mod post;
mod record;
mod route;
mod settle;
#[cfg(test)]
mod tests;
mod text;
mod view;

use std::collections::HashMap;
use std::sync::Arc;

pub(in crate::crew) use self::text::DIGEST_HEADER;

use cm_proto::{
    ApiError, CrewBoard, CrewBoardFilter, CrewPassUp, CrewPost, CrewPostKind, CrewSettleTo,
    CrewTaskBoard, CrewThread,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Crew;

/// What `read` gives at most at once.
pub(crate) const MAX_READ_POSTS: usize = 10;
pub(crate) const MAX_READ_BYTES: usize = 8 * 1024;
/// The size of the teammates list and of the goal's decisions in a member's messages.
pub(crate) const MAX_TEAMMATES_BYTES: usize = 1536;
pub(crate) const MAX_DECISIONS_BYTES: usize = 2048;

/// Whether a recipient must read a post of this kind before its report settles and before it is
/// merged: questions, answers and decisions; never warnings, claims or Claude Manager's own.
pub(crate) fn blocks(kind: CrewPostKind) -> bool {
    matches!(
        kind,
        CrewPostKind::Question | CrewPostKind::Answer | CrewPostKind::Decision
    )
}

/// A post as a member or 駕駛員 gives it (the `board` tools). `to` is as it was said: a task id,
/// or a card's name when one open task of the goal has it; `is_to_lead` asks 駕駛員, `is_to_all`
/// (駕駛員 and the person only) is every open task of the goal.
#[derive(Debug, Clone)]
pub(crate) struct NewPost {
    pub(crate) kind: CrewPostKind,
    pub(crate) text: String,
    pub(crate) to: Vec<String>,
    pub(crate) is_to_lead: bool,
    pub(crate) is_to_all: bool,
    /// Relative to the repository, the goal's folder in full, or the member's own worktree in
    /// full.
    pub(crate) paths: Vec<String>,
    /// The thread it joins; `None` opens one (a question, a warning, a decision, a claim). An
    /// answer always joins one.
    pub(crate) thread: Option<String>,
}

impl From<cm_proto::PostCrewBoard> for NewPost {
    fn from(post: cm_proto::PostCrewBoard) -> Self {
        Self {
            kind: post.kind,
            text: post.text,
            to: post.to,
            is_to_lead: post.is_to_lead,
            is_to_all: post.is_to_all,
            paths: post.paths,
            thread: post.thread,
        }
    }
}

/// A `system` post (agent D: merge impact, overlaps). Said once for its `once` key in the goal.
/// With no `to` it is only on the board: nobody gets it, no digest changes.
#[derive(Debug, Clone)]
pub(crate) struct SystemPost {
    pub(crate) goal: String,
    /// Task ids; closed ones are left out.
    pub(crate) to: Vec<String>,
    pub(crate) paths: Vec<String>,
    /// Claude Manager's English words; what others wrote in it went through `not_a_notice`.
    pub(crate) text: String,
    pub(crate) fact: Option<cm_proto::CrewPostFact>,
    /// Such as `overlap:<a>:<b>` or `merged:<task>:<to>`; `None` is said every time.
    pub(crate) once: Option<String>,
    /// A thread of the goal to join (a review's rounds); an unknown one, or another goal's,
    /// opens a new thread.
    pub(crate) thread: Option<String>,
    /// The line 駕駛員 gets with its next news (never waking), when any.
    pub(crate) for_lead: Option<String>,
}

/// When one recipient reads a post (〈送達〉's table), for the poster's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReadWhen {
    /// At its next step: it works and reads while it works.
    NextStep,
    /// When this turn ends.
    TurnEnd,
    /// It waits for this very answer and goes on with it now.
    GoesOn,
    /// When it next starts, or wakes from what it waits for.
    AtStart,
    /// After the answer to its own question.
    AfterItsAnswer,
    /// When it goes on, which this does not make it do.
    Later,
    /// The question went to 駕駛員 instead.
    PassedUp,
    /// 駕駛員 or the person reads it on the board.
    OnTheBoard,
}

/// One recipient a post reached, and when it reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reached {
    /// A task id; `None`: 駕駛員 (or the person, with `is_person`).
    pub(crate) task: Option<String>,
    pub(crate) is_person: bool,
    /// The card's name, `pilot` or `you`.
    pub(crate) name: String,
    pub(crate) when: ReadWhen,
}

/// What became of a post, for the tool's or the app's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Posted {
    pub(crate) post: String,
    /// The thread as it is now, with the post.
    pub(crate) thread: CrewThread,
    pub(crate) reached: Vec<Reached>,
    /// English lines for the poster: refused paths and why, owners kept for 駕駛員 only, the
    /// thread handed to 駕駛員, the board 駕駛員's only for the rest of the hour.
    pub(crate) notes: Vec<String>,
    /// The same words from the same author within 30 minutes: nothing was sent again.
    pub(crate) is_duplicate: bool,
}

/// What `read` looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadQuery {
    /// What waits for the reader; reading it counts as read.
    Unread,
    Thread(String),
    /// Words in posts and paths of the goal's board, newest first.
    Search(String),
    /// 駕駛員's: the threads passed up to it that it has not settled.
    Passed,
}

/// What `read` gives: posts oldest first, and how many more there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadPage {
    pub(crate) posts: Vec<CrewPost>,
    pub(crate) more: usize,
}

/// A teammate, as a member's messages and `board{op: peers}` list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Teammate {
    pub(crate) task: String,
    pub(crate) title: String,
    pub(crate) card: String,
    /// The task's state word: `waiting`, `working`, ….
    pub(crate) state: String,
    /// What `start` declared.
    pub(crate) scope: Vec<String>,
    pub(crate) claims: Vec<String>,
}

/// What a finished predecessor hands a task that depended on it (〈成員知道的事〉).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Handoff {
    pub(crate) task: String,
    pub(crate) title: String,
    pub(crate) card: String,
    /// Its report's conclusion, else its summary.
    pub(crate) conclusion: Option<String>,
    /// At most 20 files it changed; `more_files` says how many were left out.
    pub(crate) files: Vec<String>,
    pub(crate) more_files: usize,
    /// The words of the warnings it posted.
    pub(crate) warnings: Vec<String>,
}

/// A question to the task that it has not answered (`report`'s answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Owed {
    pub(crate) post: String,
    pub(crate) thread: String,
    pub(crate) from_name: String,
    pub(crate) text: String,
}

/// What `report`'s answer tells a member of the board (〈等回覆〉, 〈系統主動提醒〉 1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReportNotes {
    pub(crate) owed: Vec<Owed>,
    /// Files the goal's branch changed since the task's start that it changed too, which its
    /// branch has not taken in yet.
    pub(crate) behind: Vec<String>,
}

/// A thread that waits for the person: the inbox's `thread` kind (〈介面〉 等你決定).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PersonThread {
    pub(crate) thread: String,
    pub(crate) goal: String,
    /// The task that opened it, when a member did.
    pub(crate) task: Option<String>,
    /// Its opening post's words, at most 500 characters.
    pub(crate) text: String,
    /// Since when it waits for the person.
    pub(crate) at: Timestamp,
}

/// What 駕駛員 hears of the board (`News::Board`, worded by the news layer). Only
/// [`BoardNews::PassedUp`] and [`BoardNews::Answered`] wake it; the others go with its next
/// news.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "board", rename_all = "snake_case")]
pub(crate) enum BoardNews {
    /// A question that is 駕駛員's to answer. Wakes it.
    PassedUp {
        thread: String,
        post: String,
        why: CrewPassUp,
        /// Who asked: the task, when a member did.
        from: Option<String>,
        from_name: String,
        /// The task it was meant for, when one was.
        meant_for: Option<String>,
        meant_for_name: Option<String>,
        text: String,
        paths: Vec<String>,
    },
    /// A member's post that reached 駕駛員 only: a warning in `lead_only`, a post in a thread
    /// with 駕駛員, a warning with more owners than it may reach.
    Warned {
        thread: String,
        post: String,
        from: Option<String>,
        from_name: String,
        text: String,
        paths: Vec<String>,
        /// Owners found by its paths that it did not go to: past 6.
        owners_left: usize,
    },
    /// An answer to a question 駕駛員 asked on the board. Wakes it: it asked because it needs it.
    Answered {
        thread: String,
        post: String,
        /// The task that answered, when a member did.
        by: Option<String>,
        by_name: String,
        text: String,
    },
    /// A warning reached tasks that are done or stopped: they read it if they go on.
    WarnedSettled {
        thread: String,
        tasks: Vec<String>,
        names: Vec<String>,
    },
    /// The goal used its hour's board turns: members' posts go to 駕駛員 only until `until`.
    Braked { turns: u32, until: Timestamp },
    /// A `system` post's line for 駕駛員.
    Line { text: String },
}

impl Crew {
    // ---- Members (`board{op: peers | post | read}`; `wait{answer}` is `WaitArgs::answer`) ----

    /// A member's post. Refused with reasons: the board off, limits, a secret, a member's
    /// `decision` or `is_to_all`, a thread that is not the goal's.
    pub(crate) async fn board_post(
        self: &Arc<Self>,
        task: &str,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.post_as_member(task, post).await
    }

    /// A member's `read`: at most [`MAX_READ_POSTS`] posts or [`MAX_READ_BYTES`]; `Unread`
    /// counts what it gives as read.
    pub(crate) async fn board_read(
        self: &Arc<Self>,
        task: &str,
        query: ReadQuery,
    ) -> Result<ReadPage, ApiError> {
        self.read_as(Reader::Task(task.to_owned()), query).await
    }

    /// The goal's other open tasks, as a member sees them (`peers`).
    pub(crate) fn board_peers(&self, task: &str) -> Result<Vec<Teammate>, ApiError> {
        self.teammates(task)
    }

    // ---- 駕駛員 (`board{op: read | post | settle}`) ----

    pub(crate) async fn lead_board_read(
        self: &Arc<Self>,
        goal: &str,
        query: ReadQuery,
    ) -> Result<ReadPage, ApiError> {
        self.read_as(Reader::Lead(goal.to_owned()), query).await
    }

    pub(crate) async fn lead_board_post(
        self: &Arc<Self>,
        goal: &str,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.post_as(goal, Poster::Lead, post).await
    }

    /// Decides, closes, opens or (the person only) passes up a thread of the goal; a decision's
    /// `text` is pinned and goes to the thread's people, or to every open task of the goal when
    /// the thread was for all. `goal` is checked when given (駕駛員's own); the person's calls
    /// give `None`.
    pub(crate) async fn board_settle(
        self: &Arc<Self>,
        goal: Option<&str>,
        thread: &str,
        to: CrewSettleTo,
        text: Option<String>,
        by: Settler,
    ) -> Result<CrewThread, ApiError> {
        self.settle_thread(goal, thread, to, text, by).await
    }

    // ---- The person (`crew.board`, `crew.thread`, `crew.boardPost`, `crew.boardSettle`,
    // `crew.boardWake`) ----

    pub(crate) async fn board_page(
        &self,
        goal: &str,
        filter: CrewBoardFilter,
        after: Option<&str>,
    ) -> Result<CrewBoard, ApiError> {
        self.view_board(goal, filter, after).await
    }

    pub(crate) async fn board_thread(&self, thread: &str) -> Result<CrewThread, ApiError> {
        self.view_thread(thread).await
    }

    pub(crate) async fn person_board_post(
        self: &Arc<Self>,
        post: cm_proto::PostCrewBoard,
    ) -> Result<CrewThread, ApiError> {
        let goal = post.goal.clone();
        let posted = self.post_as(&goal, Poster::Person, post.into()).await?;
        Ok(posted.thread)
    }

    /// 「叫醒它回答」: the question passed up from a done or stopped task goes back to that task,
    /// which goes on to answer it; the one time the board wakes a task by itself.
    pub(crate) async fn board_wake(self: &Arc<Self>, thread: &str) -> Result<CrewThread, ApiError> {
        self.wake_to_answer(thread).await
    }

    // ---- The daemon (agent D) ----

    /// A `system` post; `Ok(None)` when its `once` key was said already in the goal.
    pub(crate) async fn post_system(
        self: &Arc<Self>,
        post: SystemPost,
    ) -> Result<Option<Posted>, ApiError> {
        self.post_from_system(post).await
    }

    // ---- What members are told (prompts, first and resumed messages) ----

    /// The teammates list for a member's first or resumed message, at most 1.5 KB of plain
    /// lines (names and titles are others' words); empty when it has none or the board is off.
    pub(crate) fn teammates_text(&self, task: &str) -> String {
        self.teammates_words(task)
    }

    /// The goal's pinned decisions for a member's messages, at most 2 KB (titles only past it);
    /// newest first.
    pub(crate) fn decisions_text(&self, goal: &str) -> String {
        self.decisions_words(goal)
    }

    /// The goal's pinned decisions, newest first.
    pub(crate) fn board_decisions(&self, goal: &str) -> Vec<CrewPost> {
        self.pinned(goal)
    }

    /// What the task's finished predecessors (`depends_on`) leave it.
    pub(crate) async fn handoffs(&self, task: &str) -> Vec<Handoff> {
        self.handoffs_of(task).await
    }

    // ---- What `report` and `merge` answer ----

    /// Questions it owes, and goal-branch changes to its files it has not taken in.
    pub(crate) async fn report_notes(&self, task: &str) -> ReportNotes {
        self.notes_for_report(task).await
    }

    /// Warnings and `system` posts to it it has not read (`merge`'s answer lists them).
    pub(crate) async fn unread_warnings(&self, task: &str) -> Vec<CrewPost> {
        self.warnings_unread(task).await
    }
}

/// Who settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settler {
    Lead,
    Person,
}

/// Who posts, besides members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Poster {
    Lead,
    Person,
}

/// Who reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reader {
    Task(String),
    Lead(String),
}

/// What the goals' boards keep at hand, in the crew's state.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// Files read from tasks' worktrees, and when.
    changed: HashMap<String, (tokio::time::Instant, Vec<String>)>,
    /// Each open task's mark.
    marks: HashMap<String, CrewTaskBoard>,
    /// By goal: threads that wait for 駕駛員 or the person.
    waiting: HashMap<String, Vec<view::Waiting>>,
    /// By goal: what its board cost this hour.
    hours: HashMap<String, cm_store::CrewBoardHour>,
    /// By task: what it claimed.
    claims: HashMap<String, Vec<String>>,
    /// By goal: its pinned decisions, newest first.
    decisions: HashMap<String, Vec<cm_store::CrewPostRecord>>,
}

impl Held {
    /// A task's mark, while it has something to show.
    pub(in crate::crew) fn mark(&self, task: &str) -> Option<CrewTaskBoard> {
        self.marks
            .get(task)
            .filter(|mark| !mark.is_empty())
            .cloned()
    }

    /// Forgets what was kept of a task that left the crew's state.
    pub(in crate::crew) fn forget_task(&mut self, task: &str) {
        self.changed.remove(task);
        self.marks.remove(task);
        self.claims.remove(task);
    }
}

impl Crew {
    /// Reads what the boards keep, as the crew is read: digests waiting for tasks, marks,
    /// claims, decisions, threads waiting for 駕駛員 or the person, and the hours' turns.
    pub(super) async fn load_board(&self) -> Result<(), ApiError> {
        self.restore_hours().await?;
        self.restore_digests().await?;
        let (tasks, goals): (Vec<String>, Vec<String>) = {
            let state = self.state();
            (
                state.tasks.keys().cloned().collect(),
                state.goals.keys().cloned().collect(),
            )
        };
        let wanted = tasks.clone();
        let claims = self
            .store
            .call(move |store| {
                wanted
                    .into_iter()
                    .map(|task| {
                        let claimed =
                            store.crew_task_paths_of(&task, cm_store::CrewPathKind::Claimed)?;
                        Ok((task, claimed))
                    })
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        {
            let mut state = self.state();
            for (task, claimed) in claims {
                if !claimed.is_empty() {
                    state.board.claims.insert(task, claimed);
                }
            }
        }
        for goal in &goals {
            self.refresh_decisions(goal).await;
            self.refresh_waiting(goal).await;
        }
        self.refresh_marks(&tasks).await;
        Ok(())
    }

    /// The goal was archived: its threads close, and nothing waits for anyone in them.
    pub(in crate::crew) async fn board_archived(&self, goal: &str) {
        let wanted = goal.to_owned();
        let closed = self
            .store
            .call(move |store| store.close_crew_threads(&wanted, Timestamp::now()))
            .await;
        if let Err(error) = closed {
            tracing::warn!(goal, code = %error.code, "could not close an archived goal's threads");
        }
        self.refresh_waiting(goal).await;
        self.publish_budget(goal);
    }
}
