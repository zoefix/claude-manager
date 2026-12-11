//! What the conversation says: its events, its turns' ends, and its program ending by itself.

use cm_proto::chat::{
    ChatControls, ChatEndReason, ChatEventBody, ChatNeed, ChatRef, ItemBody, notice,
};
use cm_proto::{ChatHostEndedBy, CrewProblem, CrewQuestionKind, CrewQuestionTo};
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::super::{End, Output, ends, quota};
use super::super::launch::unfit;
use super::super::sent;
use super::super::turns::{Happened, TurnEnded};
use super::{Run, SETTLE, is_turn, not_ready};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::{RunnerEvent, RunnerStatus};
use crate::crew::lead::code_mode::is_refusal;
use crate::engines::standing::problem_of;
use crate::team::watchdog::Quiet;

/// In place of a card, for what Claude Code asks in its terminal.
const IN_TERMINAL: &str = "terminal";

impl Run<'_> {
    pub(super) async fn runner_event(&mut self, event: &RunnerEvent) -> Option<End> {
        match event {
            RunnerEvent::Events { events, .. } => {
                if self.quiet.heard() {
                    self.say(Output::Heard).await;
                }
                for event in events.iter() {
                    if let Some((_, seq)) = &mut self.next_seq {
                        if event.seq < *seq {
                            continue;
                        }
                        *seq = event.seq + 1;
                    }
                    if let Some(end) = self.happened(&event.body).await {
                        return Some(end);
                    }
                }
                self.pause_if_free().await;
                None
            }
            RunnerEvent::Succeeded { next, .. } => {
                self.next_seq = None;
                self.renamed(next.clone()).await;
                None
            }
            RunnerEvent::DesktopChanged => {
                self.usage().await;
                self.agents().await;
                None
            }
            RunnerEvent::Named { .. } | RunnerEvent::AppRequest(_) => None,
        }
    }

    /// `/clear` in the conversation: it goes on as another.
    async fn renamed(&mut self, chat: ChatRef) {
        if self.chat == chat {
            return;
        }
        self.launched.chat.hidden.add_member(&chat.session);
        // It goes on all the same: the log says when it could not be kept.
        let _ = self
            .accounts
            .keep_session(&self.spec.goal, &chat.session)
            .await;
        self.chat = chat.clone();
        self.has_session = true;
        self.say(Output::Session(chat.session)).await;
    }

    async fn usage(&mut self) {
        let Ok(desktop) = self.launched.live.runner.desktop().await else {
            return;
        };
        let limits = desktop
            .usage
            .map(|usage| usage.rate_limits)
            .unwrap_or_default();
        if limits.is_empty() || limits == self.limits {
            return;
        }
        let readings = limits.iter().map(quota::of_session).collect();
        self.limits = limits;
        self.say(Output::Quota(readings)).await;
    }

    pub(super) async fn happened(&mut self, body: &ChatEventBody) -> Option<End> {
        if let ChatEventBody::QueueChanged { queue } = body {
            return self.queue_changed(queue).await;
        }
        if let ChatEventBody::ControlsChanged { controls } = body {
            self.controls(controls).await;
            return None;
        }
        if let ChatEventBody::ItemAdded { item } = body
            && let ItemBody::Notice { code, .. } = &item.body
        {
            self.is_picture_refused |= code == notice::IMAGE_FAILED;
        }
        match self.turns.event(body) {
            Happened::Activity((kind, text)) => {
                if !self.waits() {
                    self.say(Output::Activity { kind, text }).await;
                }
                None
            }
            Happened::Row {
                text,
                is_cut,
                is_automatic,
            } => {
                let (taken, person) = sent::take(&mut self.sent, &text, is_cut);
                for sent in taken {
                    self.taken(sent).await;
                }
                if let Some(text) = person.filter(|_| !is_automatic) {
                    self.say(Output::PersonSpoke { text }).await;
                }
                None
            }
            Happened::Asked(question) => {
                if self.asked.as_ref() != Some(&question) {
                    let (text, options) = (question.text.clone(), question.options.clone());
                    self.asked = Some(question);
                    self.say(Output::Asked {
                        text,
                        options,
                        to: CrewQuestionTo::Lead,
                        is_open: true,
                    })
                    .await;
                }
                None
            }
            Happened::Waits { card, kind, text } => {
                if self.waits_for.as_ref() != Some(&card) {
                    self.waits_for = Some(card);
                    self.say(Output::Needs { kind, text }).await;
                }
                None
            }
            Happened::Answered(card) => {
                if self.asked.as_ref().is_some_and(|asked| asked.card == card) {
                    self.asked = None;
                } else if self.waits_for.as_ref() == Some(&card) {
                    self.waits_for = None;
                } else {
                    return None;
                }
                if let Some((kind, text)) = self.turns.steps.turn_began() {
                    self.say(Output::Activity { kind, text }).await;
                }
                None
            }
            Happened::TurnEnded(ended) => self.turn_ended(ended).await,
            Happened::Other => None,
        }
    }

    /// The model and effort Claude Code says it works with, once it says a model.
    pub(super) async fn controls(&mut self, controls: &ChatControls) {
        if controls.model.is_none() {
            return;
        }
        let now = (controls.model.clone(), controls.effort.clone());
        if now == self.settings {
            return;
        }
        self.settings = now.clone();
        let (model, effort) = now;
        self.say(Output::Settings { model, effort }).await;
    }

    async fn turn_ended(&mut self, ended: TurnEnded) -> Option<End> {
        self.turn_runs();
        self.is_in_turn = false;
        self.asked = None;
        self.waits_for = None;
        self.interrupt_until = None;
        let was_interrupted = std::mem::take(&mut self.is_interrupted);
        match ended {
            TurnEnded::Failed(said) if !(was_interrupted && said.is_empty()) => {
                let end = match ends::of_turn(&said) {
                    End::Limit {
                        until: None,
                        detail,
                    } => End::Limit {
                        until: (!self.launched.live.host.is_second_sign_in())
                            // The account's readings are Claude Code's own sign-in's.
                            .then(|| self.accounts.limited_until(self.account, Timestamp::now()))
                            .flatten(),
                        detail,
                    },
                    end => end,
                };
                return Some(end);
            }
            TurnEnded::Done(words) => {
                if let Some(end) = ends::of_answer(&words) {
                    return Some(end);
                }
                let words = Some(words).filter(|words| !words.trim().is_empty());
                self.turn_over = Some((Instant::now() + SETTLE, words));
            }
            TurnEnded::Failed(_) | TurnEnded::Stopped => {
                self.is_stopped_by_hand = !was_interrupted;
                self.turn_over = Some((Instant::now() + SETTLE, None));
            }
        }
        if self.pause_at.is_some() {
            return Some(End::Paused);
        }
        None
    }

    /// The settled end of a turn: nothing began the next meanwhile, and nothing waits to.
    pub(super) async fn turn_is_over(&mut self) -> Option<End> {
        let (_, words) = self.turn_over.take()?;
        if self.is_turn_on {
            return None;
        }
        let is_queue_empty = self
            .launched
            .live
            .runner
            .waiting()
            .await
            .is_ok_and(|waiting| waiting.is_empty());
        // What waits starts the next turn once it goes in; whoever stopped it by hand is about
        // to say how to go on.
        let is_settled =
            is_queue_empty && self.held.is_empty() && !(self.is_stopped_by_hand && self.is_watched);
        if !is_settled {
            self.turn_over = Some((Instant::now() + SETTLE, words));
            return None;
        }
        self.is_stopped_by_hand = false;
        self.take_sent(|_| true).await;
        self.say(Output::TurnEnded { text: words }).await;
        None
    }

    pub(super) async fn status(&mut self, now: &RunnerStatus) -> Option<End> {
        if now.chat != self.chat && now.chain.contains(&self.chat) {
            self.renamed(now.chat.clone()).await;
        }
        if now.ended.is_some() {
            return Some(self.ended_by_itself());
        }
        if !now.is_linked
            && let Some(stuck) = now.stuck
        {
            return Some(not_ready(stuck));
        }
        self.went_live |= now.is_linked;
        self.terminal_need(now.status.need.as_ref()).await;
        match now.status.turn_started_at {
            Some(began) => self.turn_runs_since(began),
            None => self.is_in_turn = false,
        }
        let was_on = self.is_turn_on;
        self.is_turn_on = is_turn(now.status.state);
        if self.is_turn_on && !was_on {
            self.quiet = Quiet::new();
            if self.went_live {
                self.turn_over = None;
                self.is_stopped_by_hand = false;
                if let Some((kind, text)) = self.turns.steps.turn_began() {
                    self.say(Output::Activity { kind, text }).await;
                }
            }
        }
        None
    }

    /// Claude Code waits in its terminal for what the conversation cannot show: only the person
    /// can answer it there.
    async fn terminal_need(&mut self, need: Option<&ChatNeed>) {
        let is_in_terminal = matches!(need, Some(ChatNeed::Terminal { .. }));
        let was = self.waits_for.as_deref() == Some(IN_TERMINAL);
        if is_in_terminal && self.waits_for.is_none() {
            self.waits_for = Some(IN_TERMINAL.to_owned());
            self.say(Output::Needs {
                kind: CrewQuestionKind::Terminal,
                text: "Claude Code waits for an answer in its terminal. Open the conversation's \
                       terminal to give it."
                    .into(),
            })
            .await;
        } else if was && !is_in_terminal {
            self.waits_for = None;
            self.quiet = Quiet::new();
            if self.is_turn_on
                && let Some((kind, text)) = self.turns.steps.turn_began()
            {
                self.say(Output::Activity { kind, text }).await;
            }
        }
    }

    /// Claude Code would not resume the conversation, or asks first, for Code Mode.
    pub(in crate::crew::engine::account) fn is_kept_by_code_mode(&self) -> bool {
        let status = self.launched.live.runner.status().borrow().clone();
        !self.went_live
            && (status.stuck == Some(ClaudeStuck::CodeMode)
                || status.last_words.as_deref().is_some_and(is_refusal))
    }

    /// Its program ended without being asked to.
    pub(super) fn ended_by_itself(&mut self) -> End {
        let status = self.launched.live.runner.status().borrow().clone();
        if let Some(words) = &status.last_words {
            if self.is_kept_by_code_mode() {
                return End::CannotStart {
                    detail: words.clone(),
                };
            }
            return ends::of_exit("before it was ready", words, self.went_live);
        }
        let refused = status.refused.and_then(problem_of);
        if let Some(problem) =
            refused.or_else(|| self.accounts.trouble(self.account, self.spec.engine))
        {
            return unfit(problem);
        }
        if status.ended == Some(ChatEndReason::Unsupported) {
            return End::Unavailable {
                problem: CrewProblem::CannotStart,
                detail: "this account's Claude Code is a version Claude Manager cannot follow; \
                         update it"
                    .into(),
            };
        }
        if self.is_stopping() {
            return End::Exited {
                detail: "its account stopped".into(),
            };
        }
        if self.went_live {
            End::Exited {
                detail: "Claude Code ended".into(),
            }
        } else {
            End::CannotStart {
                detail: "Claude Code did not start".into(),
            }
        }
    }

    fn is_stopping(&self) -> bool {
        let tap = self.launched.live.host.tap.subscribe().borrow().clone();
        tap.is_account_stopping
            || matches!(
                tap.ended,
                Some(ChatHostEndedBy::InstanceStopping | ChatHostEndedBy::DaemonRestarted)
            )
            || self.accounts.is_stopping(self.account)
    }
}
