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
mod carry;
mod checks;
mod deliver;
mod dues;
mod held;
mod know;
mod limits;
mod marks;
mod plan;
mod post;
mod record;
mod route;
mod settle;
mod spread;
#[cfg(test)]
mod tests;
mod text;
mod types;
mod view;

use std::sync::Arc;

pub(in crate::crew) use self::held::Held;
pub(in crate::crew) use self::text::{DIGEST_HEADER, for_lines as digest_for_lines};
pub(crate) use self::types::*;

use cm_proto::{ApiError, CrewBoard, CrewBoardFilter, CrewPost, CrewSettleTo, CrewThread};

use super::Crew;

impl Crew {
    // ---- Members (`board{op: peers | post | read}`; `wait{answer}` is `WaitArgs::answer`) ----

    /// A member's post. Refused with reasons: the board off, limits, a secret, a member's
    /// `decision` or `is_to_all`, a thread that is not the goal's.
    pub(crate) async fn board_post(
        self: &Arc<Self>,
        task: &str,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.post_as_member(task, post, false).await
    }

    /// A post a member without MCP wrote as a `CM-POST` line, read out of its last message
    /// (agent D): a `warning` or an `answer` only, refused otherwise (`kind`, `from_text`); else
    /// as [`Self::board_post`]. It is kept and shown as read out of text.
    pub(crate) async fn board_post_from_text(
        self: &Arc<Self>,
        task: &str,
        post: NewPost,
    ) -> Result<Posted, ApiError> {
        self.post_as_member(task, post, true).await
    }

    /// A member's `read`: at most [`MAX_READ_POSTS`] posts or [`MAX_READ_BYTES`]; `Unread`
    /// counts what it gives as read. Refused while the board is off.
    pub(crate) async fn board_read(
        self: &Arc<Self>,
        task: &str,
        query: ReadQuery,
    ) -> Result<ReadPage, ApiError> {
        self.read_as(Reader::Task(task.to_owned()), query).await
    }

    /// The goal's other open tasks, as a member sees them (`peers`); refused while the board
    /// is off.
    pub(crate) fn board_peers(&self, task: &str) -> Result<Vec<Teammate>, ApiError> {
        self.board_is_on_for(task)?;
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

    /// A thread as the person opens it: what was on its way to them in it is read.
    pub(crate) async fn board_thread(&self, thread: &str) -> Result<CrewThread, ApiError> {
        self.open_thread(thread).await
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

    /// The goal's threads that are 駕駛員's or the person's to settle, the latest changed first,
    /// at most 50 (the handover page and the open list).
    pub(in crate::crew) fn board_passed_threads(&self, goal: &str) -> Vec<CrewThread> {
        self.passed_up(goal)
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
