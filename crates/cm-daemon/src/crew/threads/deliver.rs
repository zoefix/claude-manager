//! The board's own delivery class (〈送達〉): where a post goes for a task in each state, the one
//! digest it joins, and what reading it changes. Nothing here lets a task that waits, asks,
//! stopped or is done go on, or ends what it waits for; only the answer it waits for with
//! `wait{answer}` does (`answer.rs`).

use std::sync::Arc;

use cm_proto::{CrewCondition, CrewPostKind, CrewPostStage, CrewTaskState, CrewWaitReason};
use cm_store::CrewPostRecord;
use jiff::Timestamp;

use super::ReadWhen;
use super::record::{Party, kind_of, stage_word};
use super::text;
use crate::crew::Crew;
use crate::crew::board::{BoardMark, DigestPost, Stage, Task, Unread};

/// Where a post goes for one task, as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    /// Into its digest: `Held` is read as it works or starts, `Later` when it goes on.
    Digest { stage: Stage, when: ReadWhen },
    /// The answer its `wait{answer}` waits for: it goes on with it now.
    WakesWait,
    /// A member's question it cannot answer now goes to 駕駛員; `can_wake`: it is done or
    /// stopped, and the person may wake it to answer.
    PassUp { can_wake: bool },
    /// It is closed: nothing goes to it.
    NotSent,
}

/// What the scheduler says it waits for, when it says.
fn waits_for(task: &Task) -> Option<CrewWaitReason> {
    task.live.wait.as_ref().map(|wait| wait.reason)
}

/// Whether a task that waits cannot answer before someone else acts: it never started, waits for
/// a task it depends on, rests, cannot be used, or everything is paused.
fn cannot_answer(task: &Task, is_unavailable: bool) -> bool {
    task.started_at.is_none()
        || is_unavailable
        || matches!(
            waits_for(task),
            Some(CrewWaitReason::Dependency | CrewWaitReason::Resting | CrewWaitReason::Paused)
        )
}

/// Whether the task waits with `wait{answer}` for the answer in `thread`.
pub(super) fn awaits(task: &Task, thread: &str) -> bool {
    task.state == CrewTaskState::Waiting
        && task.live.hold.as_ref().is_some_and(|hold| {
            matches!(&hold.condition, CrewCondition::Answer { thread: awaited, .. } if awaited == thread)
        })
}

/// The table of 〈送達〉 for one task. `is_member_question`: a question a member asked, which
/// goes to 駕駛員 when this task cannot answer; `is_awaited`: the answer its wait is for.
pub(super) fn place(
    task: &Task,
    kind: CrewPostKind,
    is_member_question: bool,
    is_awaited: bool,
    is_live: bool,
    is_unavailable: bool,
) -> Placement {
    let later = |when| Placement::Digest {
        stage: Stage::Later,
        when,
    };
    if task.state == CrewTaskState::Closed || task.is_read_only {
        return Placement::NotSent;
    }
    // Being merged or closed, it goes on with nothing: waking it to answer is no choice.
    if task.live.is_closing {
        return if is_member_question {
            Placement::PassUp { can_wake: false }
        } else {
            later(ReadWhen::Later)
        };
    }
    match task.state {
        CrewTaskState::Working => {
            let when = match task.usable_run() {
                Some(run) if run.is_started && (is_live || !run.is_in_turn) => ReadWhen::NextStep,
                Some(run) if run.is_started => ReadWhen::TurnEnd,
                _ => ReadWhen::AtStart,
            };
            Placement::Digest {
                stage: Stage::Held,
                when,
            }
        }
        CrewTaskState::Asking => later(ReadWhen::AfterItsAnswer),
        CrewTaskState::Stopped | CrewTaskState::Done | CrewTaskState::Closed => {
            if is_member_question {
                Placement::PassUp { can_wake: true }
            } else {
                later(ReadWhen::Later)
            }
        }
        CrewTaskState::Waiting => {
            if is_awaited && matches!(kind, CrewPostKind::Answer | CrewPostKind::Decision) {
                Placement::WakesWait
            } else if is_member_question && cannot_answer(task, is_unavailable) {
                Placement::PassUp { can_wake: false }
            } else {
                Placement::Digest {
                    stage: Stage::Held,
                    when: ReadWhen::AtStart,
                }
            }
        }
    }
}

/// The stage a digest has for a task in its state now.
pub(super) fn digest_stage(task: &Task) -> Stage {
    match task.state {
        CrewTaskState::Working | CrewTaskState::Waiting if !task.live.is_closing => Stage::Held,
        _ => Stage::Later,
    }
}

/// Adds a post to the task's open digest, or begins one after everything else it has unread.
/// Past the digest's cap the post waits on the board: the digest says how many more there are,
/// and they come in the next one.
pub(super) fn join_digest(task: &mut Task, post: &CrewPostRecord, from: &str) {
    let stage = digest_stage(task);
    let one = DigestPost {
        id: post.id.clone(),
        text: text::block(post, from),
        blocks: super::blocks(kind_of(post)),
    };
    if let Some(open) = task.open_digest() {
        let Some(board) = open.board.as_mut() else {
            return;
        };
        if board.has(&post.id) {
            return;
        }
        board.blocks |= one.blocks;
        if board.more.is_empty() && text::fits(board, &one.text) {
            board.posts.push(one);
        } else {
            board.more.push(one);
        }
        open.text = text::digest(board);
        if open.stage != Stage::Deferred {
            open.stage = stage;
        }
        return;
    }
    let board = BoardMark {
        blocks: one.blocks,
        posts: vec![one],
        more: Vec::new(),
    };
    push_digest(task, board, stage);
}

/// A new digest of posts, as many as fit; the others wait for the next one.
fn push_digest(task: &mut Task, mut board: BoardMark, stage: Stage) {
    for post in std::mem::take(&mut board.posts) {
        if board.posts.is_empty() || (board.more.is_empty() && text::fits(&board, &post.text)) {
            board.posts.push(post);
        } else {
            board.more.push(post);
        }
    }
    board.blocks = board
        .posts
        .iter()
        .chain(&board.more)
        .any(|post| post.blocks);
    task.live.unread.push(Unread {
        id: crate::team::live::token("b"),
        from: cm_proto::CrewSpeaker::Member,
        text: text::digest(&board),
        has_images: false,
        stage,
        board: Some(board),
    });
}

/// Takes posts out of the task's digests that were not given to its run yet; whether any was
/// there. What is left decides whether a digest still blocks.
pub(super) fn leave_digest(task: &mut Task, posts: &[String]) -> bool {
    let mut is_taken = false;
    for unread in &mut task.live.unread {
        let Some(board) = unread.board.as_mut() else {
            continue;
        };
        if matches!(unread.stage, Stage::Sent | Stage::InPrompt) {
            continue;
        }
        if board.take(posts) {
            is_taken = true;
            unread.text = text::digest(board);
        }
    }
    task.live
        .unread
        .retain(|unread| unread.board.as_ref().is_none_or(|board| !board.is_empty()));
    is_taken
}

impl Crew {
    /// Puts the post into the task's digest and lets a run that can read it now have it.
    pub(super) async fn into_digest(self: &Arc<Self>, task: &str, post: &CrewPostRecord) {
        let from = text::author_name(post);
        let is_in = self.edit(task, |task| {
            join_digest(task, post, &from);
            task.state == CrewTaskState::Working
        });
        if is_in == Some(true) {
            self.give_digest(task).await;
        }
        self.publish_task(task);
    }

    /// A working task's run reads its digest at its next step, or begins its next turn with it
    /// when it is between turns; one that reads only between turns gets it as its turn ends.
    async fn give_digest(self: &Arc<Self>, task: &str) {
        let between = self.edit(task, |task| {
            let run = task.usable_run()?;
            run.is_started.then_some(!run.is_in_turn)
        });
        let Some(Some(is_between)) = between else {
            return;
        };
        if is_between {
            let is_braked = self.is_board_braked_for(task);
            let blocks = self.edit(task, |task| {
                task.open_digest()
                    .and_then(|digest| digest.board.as_ref().map(|board| board.blocks))
            });
            if is_braked && blocks.flatten() != Some(true) {
                return;
            }
            self.board_turn_of(task).await;
        }
        self.deliver_held(task, is_between).await;
    }

    /// The member read a digest: its posts are read, and what it had no room for comes next.
    pub(in crate::crew) async fn digest_read(&self, task: &str, digest: &BoardMark) {
        let posts: Vec<String> = digest.posts.iter().map(|post| post.id.clone()).collect();
        if !digest.more.is_empty() {
            let next = BoardMark {
                posts: digest.more.clone(),
                more: Vec::new(),
                blocks: false,
            };
            let is_working = self.edit(task, |found| {
                let stage = digest_stage(found);
                push_digest(found, next, stage);
                found.state == CrewTaskState::Working
            });
            if is_working == Some(true) {
                self.deliver_held(task, false).await;
            }
        }
        self.move_stages(
            task,
            posts,
            &["pending", "delivered", "later"],
            CrewPostStage::Read,
        )
        .await;
    }

    /// A digest went into a run.
    pub(in crate::crew) async fn digest_given(&self, task: &str, digest: &BoardMark) {
        let posts: Vec<String> = digest.posts.iter().map(|post| post.id.clone()).collect();
        self.move_stages(task, posts, &["pending", "later"], CrewPostStage::Delivered)
            .await;
    }

    pub(super) async fn move_stages(
        &self,
        recipient: &str,
        posts: Vec<String>,
        from: &'static [&'static str],
        to: CrewPostStage,
    ) {
        if posts.is_empty() {
            return;
        }
        let (key, word) = (recipient.to_owned(), stage_word(to));
        let wanted = posts.clone();
        let moved = self
            .store
            .call(move |store| {
                let moved =
                    store.move_crew_deliveries(&key, &wanted, from, &word, Timestamp::now())?;
                let threads: Vec<String> = wanted
                    .iter()
                    .filter_map(|post| store.crew_post(post).ok().flatten())
                    .map(|post| post.thread)
                    .collect();
                Ok((moved, threads))
            })
            .await;
        match moved {
            Ok((count, threads)) if count > 0 => {
                self.refresh_marks(&[recipient.to_owned()]).await;
                self.board_changed(&threads).await;
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(code = %error.code, "could not keep how far board posts got");
            }
        }
    }

    /// Builds again, as the crew is read, the digests of what is still on its way to tasks.
    pub(super) async fn restore_digests(&self) -> Result<(), cm_proto::ApiError> {
        let waiting = self
            .store
            .call(|store| store.crew_all_waiting_deliveries())
            .await?;
        let mut state = self.state();
        for (delivery, post) in waiting {
            let Party::Task(id) = Party::from_key(&delivery.recipient) else {
                continue;
            };
            let Some(task) = state.tasks.get_mut(&id) else {
                continue;
            };
            let from = text::author_name(&post);
            join_digest(task, &post, &from);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "deliver_tests.rs"]
mod tests;
