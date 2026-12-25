//! The end of a turn: what it was read for, and what comes next. A member that says nothing is
//! asked once, then stopped (`docs/crew.md`〈失敗〉, 安靜).

use std::sync::Arc;

use cm_proto::{
    CrewActivityKind, CrewEventKind, CrewOutcome, CrewQuestionTo, CrewSpeaker, CrewStop,
    CrewStopCause, CrewStopReason, CrewTaskState, TeamMemberRef,
};

use super::posts;
use super::report::{self, Said};
use crate::crew::Crew;
use crate::crew::board::state::Event;
use crate::crew::board::{Stage, Task};
use crate::crew::engine::{Input, Message, OPEN_FILES_DETAIL, cause_of};
use crate::crew::notices::Turned;
use crate::crew::prompt;

/// Most of a turn's last words kept.
const MAX_WORDS_BYTES: usize = 8 * 1024;

/// What the end of a turn leads to.
enum Then {
    /// Messages it has not read are its next turn; `is_board`: only the board's digest, which
    /// costs a turn of the board's.
    Deliver {
        is_board: bool,
    },
    /// The run has messages it reads next by itself.
    Nothing,
    Settle {
        outcome: CrewOutcome,
        is_news: bool,
    },
    Nudge,
    Quiet,
    /// The task needs nothing more of the run.
    Rest,
}

/// `is_braked`: the goal's board used its turns for the hour, so a digest of warnings waits.
fn then(task: &Task, is_braked: bool) -> Then {
    let has = |stage| {
        task.live
            .unread
            .iter()
            .any(|message| message.stage == stage)
    };
    let is_working = task.state == CrewTaskState::Working;
    // The board never makes a task that does not work go on (`threads`).
    let held_board = |blocking: bool| {
        is_working
            && task.live.unread.iter().any(|message| {
                message.stage == Stage::Held
                    && message.board.is_some()
                    && (!blocking || message.blocks())
            })
    };
    let has_message = task
        .live
        .unread
        .iter()
        .any(|message| message.stage == Stage::Held && message.board.is_none());
    if has_message && task.state != CrewTaskState::Closed {
        return Then::Deliver { is_board: false };
    }
    if held_board(true) {
        return Then::Deliver { is_board: true };
    }
    if has(Stage::Sent) || has(Stage::InPrompt) {
        return Then::Nothing;
    }
    if !is_working {
        return Then::Rest;
    }
    match task.live.reported {
        Some(reported) => Then::Settle {
            outcome: reported.outcome,
            is_news: reported.is_news,
        },
        // What it cannot read while it works, it reads as this turn ends.
        None if held_board(false) && !is_braked => Then::Deliver { is_board: true },
        None if task.live.is_nudged => Then::Quiet,
        None => Then::Nudge,
    }
}

/// What the turn came to, for the count of turns that get nowhere; `None` when it does not
/// go on working.
fn progress_of(then: &Then, has_reported: bool) -> Option<Turned> {
    match then {
        Then::Settle { .. } => Some(Turned::Reported),
        Then::Deliver { .. } | Then::Nothing | Then::Nudge if has_reported => {
            Some(Turned::Reported)
        }
        Then::Deliver { .. } | Then::Nothing | Then::Nudge => Some(Turned::Went),
        Then::Rest | Then::Quiet => None,
    }
}

impl Crew {
    pub(super) async fn turn_ended(self: &Arc<Self>, id: &str, run: u64, text: Option<String>) {
        self.edit_run(id, run, |run| run.is_in_turn = false);
        self.worked(id);
        if let Some(text) = &text {
            let words = crate::team::live::bound::text(text, MAX_WORDS_BYTES);
            self.edit(id, |task| task.live.last_words = Some(words));
        }
        self.save_turn(id);
        // Board posts in its words come out before its report is read in them.
        let written = text
            .as_deref()
            .filter(|_| self.posts_in_words(id))
            .map(posts::read);
        let words = written
            .as_ref()
            .map(|read| read.rest.as_str())
            .or(text.as_deref());
        let said = words.and_then(report::read);
        if let Some(written) = &written {
            let besides = match said {
                Some(Said::Report(_)) => posts::Besides::Report,
                Some(Said::Ask(_)) => posts::Besides::Ask,
                _ => posts::Besides::Nothing,
            };
            self.post_written(id, written, besides).await;
        }
        let is_unread = said == Some(Said::Unread);
        if let Some(said) = said {
            self.said_in_words(id, said).await;
        }
        let is_braked = self.is_board_braked_for(id);
        let Some((then, has_reported)) = self.edit(id, |task| {
            (then(task, is_braked), task.live.reported.is_some())
        }) else {
            return;
        };
        self.notice_turn(id, progress_of(&then, has_reported));
        match then {
            Then::Deliver { is_board } => {
                if is_board {
                    self.board_turn_of(id).await;
                }
                self.go_on_with_messages(id).await;
            }
            Then::Nothing => {}
            Then::Rest => self.settle_run(id),
            Then::Settle { outcome, is_news } => self.settle(id, outcome, is_news).await,
            Then::Nudge => self.nudge(id, run, is_unread).await,
            Then::Quiet => {
                let detail = text.map(|text| crate::team::stream::clean(&text, 300));
                self.stopped(id, CrewStopReason::Quiet, detail).await;
                self.tell_to_end(id);
            }
        }
        self.count_changes(id);
    }

    /// A report or a question in the last words of a turn, unless its tools said it already.
    async fn said_in_words(self: &Arc<Self>, id: &str, said: Said) {
        let is_open = self.edit(id, |task| {
            task.state == CrewTaskState::Working
                && !task.live.reported.is_some_and(|reported| reported.is_news)
        });
        if is_open != Some(true) {
            return;
        }
        match said {
            Said::Report(written) => {
                let _ = self.take_written_report(id, written).await;
            }
            Said::Ask(question) => {
                let _ = self
                    .take_question(id, &question, Vec::new(), CrewQuestionTo::Lead, None, None)
                    .await;
            }
            Said::Unread => {}
        }
    }

    /// Messages it has not read begin its next turn; a settled task works again.
    async fn go_on_with_messages(self: &Arc<Self>, id: &str) {
        let is_working = self.edit(id, |task| task.state == CrewTaskState::Working);
        if is_working == Some(true) {
            self.deliver_held(id, true).await;
        } else {
            // It waits for its seat like any other, which its run still going on takes.
            let _ = self.apply(id, Event::Wait).await;
            self.kick();
        }
    }

    pub(in crate::crew) async fn settle(
        self: &Arc<Self>,
        id: &str,
        outcome: CrewOutcome,
        is_news: bool,
    ) {
        if self.apply(id, Event::Report(outcome)).await.is_err() {
            return;
        }
        self.edit(id, |task| task.live.reported = None);
        self.settle_run(id);
        self.count_changes(id);
        if is_news {
            self.tell_done(id).await;
        }
        self.review_after_done(id);
        self.kick();
    }

    /// `is_unread`: its last words had a report's marker without a status that reads.
    async fn nudge(&self, id: &str, run: u64, is_unread: bool) {
        let input = self.edit(id, |task| {
            task.live.is_nudged = true;
            let is_agent = matches!(task.worker, TeamMemberRef::Agent(_));
            task.usable_run().map(|run| (run.input.clone(), is_agent))
        });
        let Some(Some((input, is_agent))) = input else {
            return;
        };
        let message = Message {
            id: crate::crew::messages::message_id(),
            from: CrewSpeaker::Lead,
            text: prompt::nudge(is_agent, is_unread),
            images: Vec::new(),
        };
        self.edit_run(id, run, |run| run.is_in_turn = true);
        let _ = input
            .send(Input::Message {
                message,
                interrupt: false,
            })
            .await;
        self.set_activity(id, CrewActivityKind::Retrying, None);
        self.note(id, CrewEventKind::Nudged, None, None).await;
    }

    /// The task stopped by itself: 駕駛員 hears of it.
    pub(in crate::crew) async fn stopped(
        self: &Arc<Self>,
        id: &str,
        reason: CrewStopReason,
        detail: Option<String>,
    ) {
        let cause = detail
            .as_deref()
            .and_then(|detail| cause_of(reason, detail));
        // What the program said does not say what to do.
        let detail = match (cause, detail) {
            (Some(CrewStopCause::OpenFiles), Some(said)) => {
                Some(format!("{OPEN_FILES_DETAIL}\n{said}"))
            }
            (_, detail) => detail,
        };
        let stop = CrewStop {
            reason,
            detail: detail.clone().filter(|detail| !detail.is_empty()),
            cause,
            plugin: None,
        };
        if self.apply(id, Event::Stop(stop)).await.is_err() {
            return;
        }
        self.edit(id, |task| task.live.reported = None);
        self.note(id, CrewEventKind::Stopped, None, detail).await;
        self.board_withdraw(id).await;
        self.tell_stopped(id).await;
        self.kick();
    }
}
