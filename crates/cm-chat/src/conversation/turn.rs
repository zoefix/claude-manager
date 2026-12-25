//! Turns: their start, their end with what they changed and took, and the end of the whole
//! conversation, as `endTurn` and `fallBack` in the desktop's `chatModel.ts`.

use cm_chat_proto::Timestamp;
use cm_chat_proto::{
    CardState, ChatEndReason, ChatEventBody, FileChange, ItemBody, ToolState, TurnEndReason,
    TurnTokens, notice,
};
use serde_json::Value;

use super::items::Entry;
use super::limit::params_of;
use super::tasks::{TaskKind, TaskState};
use super::{Conversation, Phase, new_item};
use crate::translate::turn_ended;
use crate::wire::BridgeEvent;

const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
/// What is said of a turn that Claude Code cut short when none followed: like an answer that
/// broke off, it may well go on in a while.
const NOT_GONE_ON: &str = "Claude Code cut the turn short by itself and did not go on";

#[derive(Debug, Clone, Default)]
pub(super) struct Turn {
    pub(super) is_running: bool,
    /// A prompt was handed to the CLI and its turn has not started yet.
    pub(super) is_awaiting: bool,
    /// That prompt came from the queue: the row the CLI reports for it says so.
    pub(super) is_queued_handover: bool,
    pub(super) started_at: Option<Timestamp>,
    /// Output tokens of the turn's finished requests.
    pub(super) tokens: u64,
    pub(super) has_unseen_end: bool,
    /// The last turn ended in an error.
    pub(super) has_failed: bool,
    /// What the conversation ran on ended under the last turn, not by the person's leaving, and
    /// none began since.
    pub(super) was_cut_off: bool,
    /// How a turn that Claude Code cut short is told to have ended, should no other follow it.
    cut_short: Option<Box<BridgeEvent>>,
}

impl Turn {
    /// It runs, or was cut short and the one that goes on with it did not start yet.
    pub(super) fn is_unfinished(&self) -> bool {
        self.is_running || self.cut_short.is_some()
    }

    /// What the conversation runs on ended: a turn that runs goes no further.
    pub(super) fn cut_off(&mut self) {
        self.was_cut_off |= self.is_unfinished();
    }

    /// `/clear`: the conversation that goes on has none behind it.
    pub(super) fn cleared(&mut self) {
        self.is_running = false;
        self.was_cut_off = false;
        self.cut_short = None;
    }
}

pub(crate) fn millis_between(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from(to.as_millisecond() - from.as_millisecond()).unwrap_or(0)
}

fn input_path(input: Option<&Value>) -> Option<String> {
    ["file_path", "notebook_path"].into_iter().find_map(|key| {
        input?
            .get(key)?
            .as_str()
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
    })
}

/// One file's change, merged into what the turn already changed of it.
pub(crate) fn note_change(files: &mut Vec<FileChange>, change: FileChange) {
    match files.iter_mut().find(|file| file.path == change.path) {
        Some(file) => {
            file.added = file.added.saturating_add(change.added);
            file.removed = file.removed.saturating_add(change.removed);
            file.is_created |= change.is_created;
        }
        None => files.push(change),
    }
}

impl Conversation {
    pub(super) fn on_turn_start(&mut self, session: Option<&str>) {
        if let Some(session) = session
            && !self.is_named
        {
            self.chat.session = session.to_ascii_lowercase();
            self.is_named = true;
            self.alias = None;
        }
        self.turn.is_running = true;
        self.menu_gone();
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        self.delivery.unrecorded.turn_started();
        self.turn.started_at = Some(self.now);
        self.turn.tokens = 0;
        self.turn.has_unseen_end = false;
        self.turn.has_failed = false;
        self.turn.was_cut_off = false;
        self.turn.cut_short = None;
        self.desktop_mut().turn_started();
        self.reach_turn_started();
    }

    /// The files this turn's finished edits wrote, its own subagents' included, in order.
    fn turn_files(&self) -> Vec<FileChange> {
        let mut changes = Vec::new();
        for entry in self.items.iter().rev() {
            let call = match &entry.item.body {
                ItemBody::User { .. } | ItemBody::TurnEnd { .. } => break,
                ItemBody::Tool(call) => call,
                _ => continue,
            };
            let agent = self
                .tasks
                .list()
                .iter()
                .find(|task| task.kind == TaskKind::Agent && task.id == call.call);
            for step in agent.into_iter().flat_map(|task| task.steps.iter().rev()) {
                let path = input_path(Some(&step.input));
                if EDIT_TOOLS.contains(&step.tool.as_str()) && step.state == ToolState::Done {
                    changes.extend(path.map(|path| FileChange {
                        path,
                        added: 0,
                        removed: 0,
                        is_created: false,
                    }));
                }
            }
            if !EDIT_TOOLS.contains(&call.name.as_str()) || call.state != ToolState::Done {
                continue;
            }
            let change = call.file_change.clone().or_else(|| {
                input_path(call.input.as_ref()).map(|path| FileChange {
                    path,
                    added: 0,
                    removed: 0,
                    is_created: false,
                })
            });
            changes.extend(change);
        }
        let mut files = Vec::new();
        for change in changes.into_iter().rev() {
            note_change(&mut files, change);
        }
        files
    }

    /// Settles what is still open of the agent's: running calls become `calls`, waiting cards
    /// and those being carried out `cards`.
    fn settle_open_items(&mut self, calls: ToolState, cards: &CardState) {
        let open: Vec<String> = self
            .items
            .iter()
            .filter(|entry| match &entry.item.body {
                ItemBody::Tool(call) => call.state == ToolState::Running,
                ItemBody::Card(_) => {
                    (entry.is_waiting_card() && !entry.is_own) || entry.is_starting_card()
                }
                _ => false,
            })
            .map(|entry| entry.item.id.clone())
            .collect();
        let now = self.now;
        for id in open {
            self.change_item(&id, |entry| match &mut entry.item.body {
                ItemBody::Tool(call) => {
                    call.state = calls;
                    call.ended_at = Some(now);
                }
                ItemBody::Card(card) => card.state = cards.clone(),
                _ => {}
            });
        }
    }

    /// Whether it was stopped.
    pub(super) fn end_turn(&mut self, event: &BridgeEvent) -> bool {
        let Some(ending) = turn_ended(event) else {
            return false;
        };
        self.close_block();
        let files = self.turn_files();
        let ran_for = self
            .turn
            .started_at
            .map(|started| u32::try_from(millis_between(started, self.now)).unwrap_or(u32::MAX));
        let counted = (self.turn.tokens > 0).then_some(TurnTokens {
            input: 0,
            output: self.turn.tokens,
            cache_read: 0,
            cache_write: 0,
        });
        let is_stopped = ending.reason == TurnEndReason::Stopped;
        let foreground = if is_stopped {
            TaskState::Stopped
        } else {
            TaskState::Failed
        };
        let now = self.now;
        self.tasks_mut().settle_foreground(foreground, now);
        self.turn.is_running = false;
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        self.turn.started_at = None;
        self.settle_open_items(ending.open_calls, &ending.open_cards);
        let limit = (ending.reason == TurnEndReason::Error)
            .then(|| self.limit_in(event))
            .flatten();
        if let Some(mut body) = ending.notice {
            if let ItemBody::Notice { code, params } = &mut body {
                let tasks = self.tasks.running_count();
                if is_stopped && self.reach.is_interrupting() {
                    notice::TURN_STOPPED_FOR_PERSON.clone_into(code);
                } else if is_stopped && tasks > 0 {
                    params.insert(notice::TASKS.to_owned(), tasks.to_string());
                }
                params.extend(limit.iter().flat_map(params_of));
            }
            let id = self.next_item_id("notice");
            self.add_item(Entry::new(new_item(id, body)));
        }
        let end = match ending.end {
            ItemBody::TurnEnd {
                reason,
                duration_ms,
                tokens,
                cost_usd,
                ..
            } => ItemBody::TurnEnd {
                reason,
                files,
                duration_ms: duration_ms.or(ran_for),
                tokens: tokens.or(counted),
                cost_usd,
            },
            other => other,
        };
        let id = self.next_item_id("summary");
        self.add_item(Entry::new(new_item(id, end)));
        self.turn.has_unseen_end = true;
        self.turn.has_failed = ending.reason == TurnEndReason::Error;
        self.follow_limit(ending.reason, limit);
        self.check_plan_follow();
        self.ultracode_turn_ended();
        is_stopped
    }

    /// Claude Code cut the turn short by itself: the next one, which follows at once, answers what
    /// this one was to. Until it starts the conversation is busy, and no end is told.
    pub(super) fn turn_cut_short(&mut self, event: &BridgeEvent) {
        self.close_block();
        let now = self.now;
        self.tasks_mut().settle_foreground(TaskState::Stopped, now);
        self.settle_open_items(ToolState::Stopped, &CardState::Cancelled);
        self.turn.is_running = false;
        self.turn.is_queued_handover = false;
        self.turn.started_at = None;
        self.note_handover();
        let mut end = event.clone();
        if let BridgeEvent::TurnEnd { reason, detail, .. } = &mut end {
            "error".clone_into(reason);
            NOT_GONE_ON.clone_into(detail);
        }
        self.turn.cut_short = Some(Box::new(end));
    }

    /// No turn followed one that was cut short, and nothing is on its way that starts one.
    pub(super) fn settle_cut_short(&mut self) {
        if !self.is_busy()
            && let Some(end) = self.turn.cut_short.take()
        {
            self.end_turn(&end);
        }
    }

    /// The conversation can no longer be followed: what was open is settled, cards as `cards`.
    pub(super) fn fall_back(&mut self, reason: ChatEndReason, cards: CardState) {
        if self.is_ended() {
            return;
        }
        self.close_block();
        self.settle_open_items(ToolState::Error, &cards);
        self.cancel_own_cards();
        let now = self.now;
        self.tasks_mut().settle_all(now);
        self.turn = super::turn::Turn {
            has_failed: self.turn.has_failed,
            was_cut_off: self.turn.was_cut_off,
            ..Turn::default()
        };
        self.set_attention(None);
        self.end_desktop_switches();
        self.relaunch = None;
        self.is_dialog_waiting = false;
        self.trust = None;
        self.forget_menu();
        self.abandon_delivery();
        self.abandon_reach();
        self.controls.end_switches();
        self.wanted.ask_again();
        self.plan_follow = None;
        self.timers.cancel_all();
        self.phase = Phase::Ended(reason);
        // The end is the log's last word: how the conversation stands comes before it.
        self.refresh();
        self.emit(ChatEventBody::Ended { reason });
    }

    pub(super) fn ready_timed_out(&mut self) {
        if self.phase == Phase::Starting {
            self.fall_back(
                ChatEndReason::Failed,
                CardState::InTerminal { is_expired: false },
            );
            self.request(super::Request::CloseBridge);
        }
    }
}
