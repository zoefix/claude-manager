//! What the conversation says: its events, its turns' ends, and its program ending by itself.

use cm_model::Provider;
use cm_proto::chat::{ChatControls, ChatEndReason, ChatEventBody, ChatRef, ItemBody, notice};
use cm_proto::{ChatHostEndedBy, CrewProblem, CrewQuestionTo};
use jiff::Timestamp;
use tokio::sync::broadcast::error::TryRecvError;
use tokio::time::Instant;

use super::super::super::{End, Output, ends, quota};
use super::super::launch::{did_not_start, unfit};
use super::super::turns::{Failure, Happened, TurnEnded};
use super::super::{codex, sent};
use super::{Run, SETTLE, is_turn, not_ready};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::{RunnerEvent, RunnerStatus};
use crate::crew::lead::code_mode::is_refusal;
use crate::engines::standing::problem_of;
use crate::mcp::session::is_tools_late;
use crate::team::watchdog::Quiet;

const ACCOUNT_STOPPED: &str = "its account stopped";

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
            RunnerEvent::Named { chat, .. } => {
                self.renamed(chat.clone()).await;
                None
            }
            RunnerEvent::AppRequest(_) => None,
        }
    }

    /// `/clear` in the conversation: it goes on as another. Or Codex named it, which went by a
    /// stand-in: there is a record of it only once it took something in, which says its session.
    async fn renamed(&mut self, chat: ChatRef) {
        if self.chat == chat {
            return;
        }
        self.launched.chat.hidden.add_member(&chat.session);
        // It goes on all the same: the log says when it could not be kept.
        let _ = self
            .accounts
            .keep_session(&self.spec.task, &chat.session)
            .await;
        self.chat = chat.clone();
        if self.provider == Provider::Codex && !self.has_session {
            return;
        }
        self.has_session = true;
        self.say(Output::Session(chat.session)).await;
    }

    /// Codex's own is read with its account's (`crate::codex`), whoever works in it.
    async fn usage(&mut self) {
        if self.provider == Provider::Codex {
            return;
        }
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
        if let ChatEventBody::ItemChanged { item } = body
            && self.waits_for.as_ref() == Some(&item.id)
            && matches!(item.body, ItemBody::Assistant { .. })
        {
            self.plan_is_left().await;
            return None;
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
                    self.say(Output::Needs {
                        kind,
                        text,
                        options: Vec::new(),
                    })
                    .await;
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
                self.goes_on().await;
                None
            }
            Happened::TurnEnded(ended) => self.turn_ended(ended).await,
            Happened::Other => None,
        }
    }

    /// What it asked is settled.
    async fn goes_on(&mut self) {
        if let Some((kind, text)) = self.turns.steps.turn_began() {
            self.say(Output::Activity { kind, text }).await;
        }
    }

    /// Codex's plan stands as words again: the person put its card away and is about to say how
    /// to go on, or said something instead.
    async fn plan_is_left(&mut self) {
        self.waits_for = None;
        self.is_stopped_by_hand |= !self.is_turn_on;
        self.goes_on().await;
    }

    /// The model and effort its program says it works with, once it says a model.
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
            TurnEnded::Failed(failure) if !(was_interrupted && failure.words.is_empty()) => {
                return Some(match self.provider {
                    Provider::Claude => self.claude_failed(&failure),
                    Provider::Codex => {
                        let codex = self.accounts.codex();
                        let quota = codex.and_then(|codex| codex.quota(self.account));
                        codex::of_turn(&failure, quota.as_ref())
                    }
                });
            }
            TurnEnded::Done(words) => {
                // Codex says such a thing as an error, never as an answer.
                if self.provider == Provider::Claude
                    && let Some(end) = ends::of_answer(&words)
                {
                    return Some(end);
                }
                self.turn_over = Some((Instant::now() + SETTLE, Some(words)));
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

    fn claude_failed(&self, failure: &Failure) -> End {
        match ends::of_turn(&failure.words) {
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
        }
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
        // What waits starts the next turn once it goes in, as the person's yes to a plan does;
        // whoever stopped it by hand is about to say how to go on.
        let is_settled = is_queue_empty
            && self.held.is_empty()
            && !self.waits_on_card()
            && !(self.is_stopped_by_hand && self.is_watched);
        if !is_settled {
            self.turn_over = Some((Instant::now() + SETTLE, words));
            return None;
        }
        self.is_stopped_by_hand = false;
        self.take_sent(|_| true).await;
        self.say_over(words).await;
        None
    }

    async fn say_over(&mut self, words: Option<String>) {
        let text = words.filter(|words| !words.trim().is_empty());
        self.say(Output::TurnEnded { text }).await;
    }

    pub(super) async fn status(&mut self, now: &RunnerStatus) -> Option<End> {
        // A conversation Codex named went by no name its chain would hold.
        let goes_on = now.chain.contains(&self.chat) || self.provider == Provider::Codex;
        if now.chat != self.chat && goes_on {
            self.renamed(now.chat.clone()).await;
        }
        if now.ended.is_some() {
            return Some(self.ended_by_itself().await);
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
        self.is_turn_on = is_turn(self.provider, now.status.state);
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

    /// Claude Code would not resume the conversation, or asks first, for Code Mode.
    pub(in crate::crew::engine::account) fn is_kept_by_code_mode(&self) -> bool {
        let status = self.launched.live.runner.status().borrow().clone();
        self.provider == Provider::Claude
            && !self.went_live
            && (status.stuck == Some(ClaudeStuck::CodeMode)
                || status.last_words.as_deref().is_some_and(is_refusal))
    }

    /// Its program ended without being asked to. What it told until then comes first.
    pub(super) async fn ended_by_itself(&mut self) -> End {
        match self.last_told().await {
            Some(end) => end,
            None => self.why_it_ended(),
        }
    }

    /// Takes in the events still unread, which the word of its end overtakes. A turn it was
    /// through with is said then: nothing can follow it any more, however short ago it ended.
    async fn last_told(&mut self) -> Option<End> {
        while let Some(events) = &mut self.events {
            match events.try_recv() {
                Ok(event) => {
                    if let Some(end) = self.runner_event(&event).await {
                        return Some(end);
                    }
                }
                // Another turn may have begun in what fell behind.
                Err(TryRecvError::Lagged(_)) => self.turn_over = None,
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        let is_through = !self.turns.is_on
            && !self.waits_on_card()
            && !(self.is_stopped_by_hand && self.is_watched);
        if is_through && let Some((_, words @ Some(_))) = self.turn_over.take() {
            self.say_over(words).await;
        }
        None
    }

    /// As far as anybody knows.
    fn why_it_ended(&self) -> End {
        let status = self.launched.live.runner.status().borrow().clone();
        if self.provider == Provider::Codex {
            // What the server still ran of it stops as the conversation is let go.
            return self.codex_ended(&status);
        }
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
            return unfit(Provider::Claude, problem);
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
                detail: ACCOUNT_STOPPED.into(),
            };
        }
        // Also one that was only started again: it goes on where it was once they are there.
        let host = &self.launched.live.host;
        if let Some(error) = host.terminal_failure().filter(is_tools_late) {
            return End::CannotStart {
                detail: error.message,
            };
        }
        if self.went_live {
            return End::Exited {
                detail: "Claude Code ended".into(),
            };
        }
        // Nothing was started, so its terminal has no words of it. There is none at all when the
        // account's disk went away meanwhile: its bridge, which opens first, met that.
        let failure = host.terminal_failure().or_else(|| host.bridge_failure());
        did_not_start(failure, "Claude Code did not start")
    }

    fn codex_ended(&self, status: &RunnerStatus) -> End {
        if self.is_stopping() {
            return End::Exited {
                detail: ACCOUNT_STOPPED.into(),
            };
        }
        let failure = self.launched.live.host.bridge_failure();
        let codex = self.accounts.codex();
        let account = codex.and_then(|codex| codex.status(self.account));
        codex::of_ended(status, failure, account.as_ref(), self.went_live)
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
