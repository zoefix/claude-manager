//! Tasks that are not closed, as the crew holds them (`docs/crew.md`〈規則〉): what is kept of
//! each, and what only lives while the daemon does.

pub(super) mod record;
pub(super) mod state;
pub(super) mod view;

use cm_proto::chat::ChatRef;
use cm_proto::{
    CrewActivity, CrewChanges, CrewClosed, CrewCondition, CrewHandIn, CrewMember, CrewOutcome,
    CrewQuestion, CrewQuestionTo, CrewReview, CrewSpeaker, CrewStanding, CrewStop, CrewTaskState,
    CrewToolCall, CrewVariant, CrewWait, CrewWorkspace, TeamMemberRef,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::engine::Input;

/// Whether the person is to decide it: put to them, or a command put to 駕駛員 and passed on.
pub(super) fn is_for_person(question: &CrewQuestion) -> bool {
    question.to == CrewQuestionTo::You || question.passed_on.is_some()
}

#[derive(Debug, Clone)]
pub(super) struct Task {
    pub(super) seq: i64,
    pub(super) id: String,
    pub(super) goal: String,
    pub(super) project: String,
    pub(super) title: String,
    pub(super) reference: Option<String>,
    /// The card's id, kept when the card goes.
    pub(super) member: Option<String>,
    pub(super) member_name: String,
    pub(super) worker: TeamMemberRef,
    pub(super) worker_name: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) tier: Option<String>,
    pub(super) state: CrewTaskState,
    pub(super) rank: i64,
    pub(super) question: Option<CrewQuestion>,
    pub(super) stop: Option<CrewStop>,
    pub(super) outcome: Option<CrewOutcome>,
    pub(super) summary: Option<String>,
    pub(super) closed: Option<CrewClosed>,
    pub(super) changes: Option<CrewChanges>,
    pub(super) depends_on: Vec<String>,
    pub(super) uses: Vec<String>,
    pub(super) workspace: CrewWorkspace,
    pub(super) branch: Option<String>,
    pub(super) base: Option<String>,
    pub(super) worktree: Option<String>,
    pub(super) session: Option<String>,
    pub(super) has_transcript: bool,
    pub(super) is_read_only: bool,
    pub(super) created_at: Timestamp,
    pub(super) started_at: Option<Timestamp>,
    pub(super) settled_at: Option<Timestamp>,
    pub(super) since: Timestamp,
    /// Path prefixes it is meant to change.
    pub(super) scope: Vec<String>,
    pub(super) variant: Option<CrewVariant>,
    pub(super) forked_from: Option<String>,
    /// It reviews another task.
    pub(super) review: Option<CrewReview>,
    /// Where its latest report said the work stands.
    pub(super) standing: Option<CrewStanding>,
    pub(super) hand_in: Option<CrewHandIn>,
    /// Who verifies it and how far that got; none for tasks of before.
    pub(super) verification: Option<crate::crew::review::Verify>,
    pub(super) live: Live,
}

/// What of a task only lives while the daemon does.
#[derive(Debug, Clone, Default)]
pub(super) struct Live {
    pub(super) run: Option<Run>,
    /// Whose sign-in its conversation last worked with: it goes on with that.
    pub(super) last: Option<super::workers::SignIn>,
    pub(super) activity: Option<CrewActivity>,
    pub(super) wait: Option<CrewWait>,
    /// 駕駛員 was told that nothing it waits for will come by itself.
    pub(super) is_told_stuck: bool,
    /// Messages not read yet, oldest first.
    pub(super) unread: Vec<Unread>,
    /// It reported and settles once its turn ends with nothing unread; a report it made before
    /// the person spoke to it again is no news.
    pub(super) reported: Option<Reported>,
    /// The store holds `reported` too, for a daemon that starts again.
    pub(super) is_report_kept: bool,
    pub(super) is_nudged: bool,
    /// It is being merged or closed: it starts nothing, and a message waits for how that ends.
    pub(super) is_closing: bool,
    /// Its program asked in its own way and holds its question open, until the answer, which
    /// goes in bare, was read.
    pub(super) is_held_open: bool,
    /// What holds its conversation in Claude Code's terminal, as its run said last.
    pub(in crate::crew) held: Option<crate::crew::engine::TerminalHold>,
    /// That answer's message, and its words for a program that asks nothing any more.
    pub(super) held_answer: Option<(String, String)>,
    /// What it last said, for 駕駛員.
    pub(super) last_words: Option<String>,
    /// The model and effort its program last said it works with.
    pub(super) said: Said,
    /// Transient errors, and failed starts, since a turn last ended or it last stopped.
    pub(super) transients: u32,
    pub(super) failed_starts: u32,
    /// Those failed starts whose program did not get ready in time.
    pub(super) not_ready: u32,
    /// Starts that took too long in a busy Linux, none of those failed ones.
    pub(super) busy_starts: u32,
    /// Its stop as the store holds it, when a later version noted more there than this one reads.
    pub(super) stop_as_kept: Option<String>,
    /// How often its changes were to be counted, and which of those counts they are of.
    pub(super) counts: u64,
    pub(super) counted: u64,
    /// It goes on after a failed run, as it was.
    pub(super) is_retry: bool,
    /// When a failed run is tried again.
    pub(super) retry_at: Option<Instant>,
    /// Set while it waits for an external condition: the scheduler holds it.
    pub(super) hold: Option<Hold>,
    /// No chat host of the crew's was free: it waits for one.
    pub(super) is_chat_busy: bool,
    pub(super) last_tool: Option<CrewToolCall>,
    pub(super) last_output_at: Option<Timestamp>,
    /// Its place in the queue for a build slot.
    pub(super) build_queue: Option<u32>,
    /// Its sandbox lets it write less than it should.
    pub(super) is_restricted: bool,
    /// Its program said it runs its commands in no sandbox: only then may it start a job, which
    /// runs outside any.
    pub(super) is_unsandboxed: bool,
    /// Open tasks whose scope overlaps its own.
    pub(super) overlaps: Vec<String>,
    /// Files it changed outside its scope.
    pub(super) outside_scope: Vec<String>,
    /// 駕駛員 merged it where the project asks before handing in: it waits for the person.
    pub(in crate::crew) hand_in_ask: Option<super::handin::HandInAsk>,
    /// Commands it asked to run that left it unanswered, newest last: the id and the command.
    pub(super) asked: Vec<(String, String)>,
    /// Commands approved for the rest of the task, trimmed, and by whom.
    pub(super) allowed: Vec<(String, CrewSpeaker)>,
    /// What of the board its conversation was last told (`prompt::board_brief`): a resume
    /// tells it again only once that changed.
    pub(super) briefed: Option<u64>,
    /// The subagents its program started, while the daemon lives.
    pub(super) agents: super::run::Agents,
}

/// An external condition a task waits for (`waits`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hold {
    pub(super) watch: String,
    pub(super) condition: CrewCondition,
    pub(super) deadline: Timestamp,
}

/// What a program said of how it works; either may be unsaid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Said {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) struct Reported {
    pub(super) outcome: CrewOutcome,
    pub(super) is_news: bool,
}

/// One run of an engine on the task.
#[derive(Debug, Clone)]
pub(super) struct Run {
    pub(super) id: u64,
    pub(super) input: mpsc::Sender<Input>,
    pub(super) began: Instant,
    /// Whose limits and troubles are its.
    pub(super) sign_in: super::workers::SignIn,
    /// Its program is up.
    pub(super) is_started: bool,
    /// Its conversation took in what the run began with.
    pub(super) is_accepted: bool,
    /// Its new conversation, the task's once it took that in: before, there is nothing to resume.
    pub(super) session: Option<String>,
    pub(super) is_in_turn: bool,
    /// It was told to end.
    pub(super) is_ending: bool,
    /// Another member goes on with the task, in a conversation of its own.
    pub(super) is_replaced: bool,
    pub(super) is_watched: bool,
    /// Since when the task needs nothing more of it.
    pub(super) settled: Option<Instant>,
    pub(super) chat: Option<ChatRef>,
    pub(super) host: Option<String>,
    /// Its supervisor looks at the task again.
    pub(super) poke: std::sync::Arc<tokio::sync::Notify>,
}

#[derive(Debug, Clone)]
pub(super) struct Unread {
    pub(super) id: String,
    pub(super) from: CrewSpeaker,
    pub(super) text: String,
    pub(super) has_images: bool,
    pub(super) stage: Stage,
    /// A board digest's (`threads`): never more than one waits for a task, outside the cap on
    /// messages and after them; its `text` is complete and framed.
    pub(in crate::crew) board: Option<BoardMark>,
}

impl Unread {
    /// Whether it must be read before its task's report settles or it is merged: a message, or
    /// a digest with a question, answer or decision in it.
    pub(super) fn blocks(&self) -> bool {
        self.board.as_ref().is_none_or(|board| board.blocks)
    }

    /// A digest the board may still add to: not given to a run yet.
    pub(in crate::crew) fn is_open_digest(&self) -> bool {
        self.board.is_some() && matches!(self.stage, Stage::Held | Stage::Later | Stage::Deferred)
    }
}

/// What a board digest holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::crew) struct BoardMark {
    /// Its posts, oldest first, with their words as the digest gives them.
    pub(in crate::crew) posts: Vec<DigestPost>,
    /// Posts it had no room for: still on their way, in the next digest once this one is read.
    pub(in crate::crew) more: Vec<DigestPost>,
    /// One of them is a question, an answer or a decision.
    pub(in crate::crew) blocks: bool,
}

/// One post of a digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct DigestPost {
    pub(in crate::crew) id: String,
    /// Its block: its own boundary, who wrote it, its words.
    pub(in crate::crew) text: String,
    pub(in crate::crew) blocks: bool,
}

impl BoardMark {
    /// Whether it holds the post, given or still to come.
    pub(in crate::crew) fn has(&self, post: &str) -> bool {
        self.posts
            .iter()
            .chain(&self.more)
            .any(|found| found.id == post)
    }

    /// Takes the posts out; whether any was there. What it holds still decides whether it
    /// blocks.
    pub(in crate::crew) fn take(&mut self, posts: &[String]) -> bool {
        let before = self.posts.len() + self.more.len();
        self.posts.retain(|found| !posts.contains(&found.id));
        self.more.retain(|found| !posts.contains(&found.id));
        self.blocks = self
            .posts
            .iter()
            .chain(&self.more)
            .any(|found| found.blocks);
        before != self.posts.len() + self.more.len()
    }

    pub(in crate::crew) fn is_empty(&self) -> bool {
        self.posts.is_empty() && self.more.is_empty()
    }
}

/// How far a message got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// The crew holds it.
    Held,
    /// Its run begins with it.
    InPrompt,
    /// Given to the run, which has not read it.
    Sent,
    /// The run would not read it: the next run starts with it.
    Deferred,
    /// Kept for when the task goes on, which it neither starts nor holds up: left for a task
    /// that does not work, or 駕駛員's words to one that asks, read after the answer.
    Later,
}

/// Commands asked earlier that are remembered, of one task.
const MAX_ASKED: usize = 8;
/// Commands one task may have approved for the rest of it.
const MAX_ALLOWED: usize = 32;

impl Live {
    /// Earlier failures no longer count: whatever fails next is the first again.
    pub(super) fn forget_failures(&mut self) {
        self.transients = 0;
        self.failed_starts = 0;
        self.not_ready = 0;
        self.busy_starts = 0;
    }
}

impl Task {
    /// `card`'s from now on, with what of a model and an effort it is given, in a conversation of
    /// its own: what was done is in the branch and the report.
    pub(super) fn hand_to(
        &mut self,
        card: CrewMember,
        model: Option<String>,
        effort: Option<String>,
        tier: Option<String>,
    ) {
        self.member = Some(card.id);
        self.member_name = card.name;
        self.worker_name = card.worker_name;
        self.model = model;
        self.effort = effort;
        self.tier = tier.or(card.tier);
        self.session = None;
        if let Some(run) = &mut self.live.run {
            run.is_replaced = true;
        }
        self.worker = card.worker;
        // Only the accounts' conversations are limited, so an agent has none to wait for.
        if matches!(self.worker, TeamMemberRef::Agent(_)) {
            self.live.is_chat_busy = false;
        }
        self.live.said = Said::default();
        self.live.reported = None;
        self.live.forget_failures();
    }

    /// The question of that id, while it waits for its answer.
    pub(super) fn open_question(&self, id: &str) -> Option<&CrewQuestion> {
        self.question.as_ref().filter(|question| question.id == id)
    }

    /// The open question that asks again, as a new one, for the command an earlier question of
    /// that id asked and nobody answered.
    pub(super) fn asked_again(&self, id: &str) -> Option<&CrewQuestion> {
        let question = self.question.as_ref()?;
        let command = question.command.as_deref()?;
        let is_same = self
            .live
            .asked
            .iter()
            .any(|(earlier, asked)| earlier == id && asked == command);
        is_same.then_some(question)
    }

    /// A command question leaves it unanswered: an answer to it may still count for the same
    /// command asked again.
    pub(super) fn remember_asked(&mut self, question: &CrewQuestion) {
        if let Some(command) = &question.command {
            self.live.asked.retain(|(id, _)| *id != question.id);
            self.live.asked.push((question.id.clone(), command.clone()));
            let over = self.live.asked.len().saturating_sub(MAX_ASKED);
            self.live.asked.drain(..over);
        }
    }

    /// The command was answered: no earlier question of it counts any more.
    pub(super) fn forget_asked(&mut self, command: &str) {
        self.live.asked.retain(|(_, asked)| asked != command);
    }

    /// Who approved `command` for the rest of the task, if anyone did. Only that very command
    /// counts: a blank inside it may be part of what it names, such as a path in quotes.
    pub(super) fn allowed_by(&self, command: &str) -> Option<CrewSpeaker> {
        let command = command.trim();
        self.live
            .allowed
            .iter()
            .find(|(allowed, _)| allowed == command)
            .map(|(_, by)| *by)
    }

    /// `command` is approved for the rest of the task, the oldest such forgotten past the most.
    pub(super) fn allow(&mut self, command: &str, by: CrewSpeaker) {
        let command = command.trim();
        self.live.allowed.retain(|(allowed, _)| allowed != command);
        self.live.allowed.push((command.to_owned(), by));
        let over = self.live.allowed.len().saturating_sub(MAX_ALLOWED);
        self.live.allowed.drain(..over);
    }

    /// Messages kept for later are read once it goes on.
    pub(super) fn take_up_later(&mut self) {
        for message in &mut self.live.unread {
            if message.stage == Stage::Later {
                message.stage = Stage::Held;
            }
        }
    }

    /// The run under way, unless it was told to end.
    pub(super) fn usable_run(&self) -> Option<&Run> {
        self.live.run.as_ref().filter(|run| !run.is_ending)
    }

    /// Messages it is to read before it may be merged: not those kept for when it goes on, nor
    /// board digests of warnings and Claude Manager's own posts.
    pub(super) fn has_unread(&self) -> bool {
        self.live
            .unread
            .iter()
            .any(|message| message.stage != Stage::Later && message.blocks())
    }

    /// Messages that come before it may settle: one that asks reads what was kept for after
    /// its answer first. A board digest holds it up only with a question, answer or decision.
    pub(super) fn blocks_settling(&self) -> bool {
        self.live.unread.iter().any(|message| {
            message.blocks()
                && match message.stage {
                    Stage::Deferred => false,
                    Stage::Later => self.state == CrewTaskState::Asking,
                    Stage::Held | Stage::InPrompt | Stage::Sent => true,
                }
        })
    }

    /// Adds a message of the person's, 駕駛員's or Claude Manager's own: before the board
    /// digest that waits, which comes after them.
    pub(super) fn push_message(&mut self, message: Unread) {
        let at = self
            .live
            .unread
            .iter()
            .position(Unread::is_open_digest)
            .unwrap_or(self.live.unread.len());
        self.live.unread.insert(at, message);
    }

    /// The board digest that waits for it, while one does.
    pub(in crate::crew) fn open_digest(&mut self) -> Option<&mut Unread> {
        self.live
            .unread
            .iter_mut()
            .find(|unread| unread.is_open_digest())
    }

    /// A task that stops, is done, asks or closes reads what the board sent it once it goes
    /// on, and not before (〈送達〉).
    pub(super) fn shelve_board(&mut self) {
        for unread in &mut self.live.unread {
            if unread.board.is_some() && matches!(unread.stage, Stage::Held | Stage::Deferred) {
                unread.stage = Stage::Later;
            }
        }
    }
}
