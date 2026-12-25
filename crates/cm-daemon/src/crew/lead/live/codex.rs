//! How a run ends where the lead is an account's Codex: judged as a member's is
//! (`engine::account::codex`).

use cm_proto::{CrewProblem, TeamHandoverCause};
use jiff::Timestamp;

use super::super::limits::Trouble;
use super::{Follow, Next};
use crate::chat::handle::ClaudeStuck;
use crate::codex::CodexAccounts;
use crate::crew::engine::{End, account_codex};
use crate::mcp::session::is_tools_late;

impl Follow<'_> {
    /// The conversation ended without the daemon ending it: its account's Codex did not open it,
    /// or cannot be reached any more. As with Claude Code, only a limit, a sign-in that ended or a
    /// conversation that never got going moves the goal on; else it waits idle on this lead.
    pub(super) async fn codex_ended(&mut self) -> Next {
        let was_on = self.is_turn_on;
        let account = self.started.lead.account;
        let Some(daemon) = self.daemon() else {
            return Next::End;
        };
        let conversation = self.started.live.runner.status().borrow().clone();
        let failure = self.started.live.host.bridge_failure();
        // No other lead would have them sooner.
        if failure.as_ref().is_some_and(is_tools_late) && !self.is_stopping(&daemon) {
            return self.not_ready(ClaudeStuck::NoTools).await;
        }
        self.carry_waiting().await;
        self.end().await;
        if self.is_stopping(&daemon) {
            return self.ended_with_account();
        }
        let codex = daemon.codex.status(account);
        let end = account_codex::of_ended(&conversation, failure, codex.as_ref(), self.went_live);
        let goal = &self.slot.goal;
        let (problem, detail) = match end {
            End::Limit { until, .. } => {
                let trouble = Trouble::Limit(TeamHandoverCause::UsageLimit);
                return self.leave_for(trouble, until, was_on).await;
            }
            End::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            } => return self.leave_for(Trouble::SignedOut, None, was_on).await,
            // Its own trouble, not its lead's: `missing` has a new one go on.
            End::ConversationGone { .. } if self.started.is_resumed => {
                tracing::warn!(goal, instance = %account, "an account's Codex found no record of a goal's conversation");
                self.slot.found_no_record(&self.chat.session);
                return Next::Again(self.started.handover.take());
            }
            End::Unavailable { problem, detail } => (Some(problem), detail),
            End::CannotStart { detail }
            | End::ConversationGone { detail }
            | End::Refused { detail }
            | End::Transient { detail }
            | End::Anew { detail }
            | End::Exited { detail }
                if !self.went_live =>
            {
                (None, detail)
            }
            _ => {
                if was_on {
                    tracing::warn!(goal, instance = %account, "a goal's conversation ended during a turn; it waits on its lead");
                }
                return Next::Idle;
            }
        };
        if problem.is_some() {
            let worker = self.started.lead.worker();
            self.leads.core.observed(&worker, None, None, problem);
        }
        self.leads
            .book
            .unavailable(self.key(), Some(detail), Timestamp::now());
        tracing::warn!(goal, instance = %account, went_live = self.went_live, "a goal's conversation cannot go on with its account's Codex");
        self.leave(TeamHandoverCause::Unavailable, was_on).await
    }

    /// Its lead is passed over for `trouble`, and the next one takes the goal.
    async fn leave_for(&self, trouble: Trouble, until: Option<Timestamp>, was_on: bool) -> Next {
        self.pass_over(trouble, until);
        self.leave(trouble.cause(), was_on).await
    }

    /// The run is over already: the next lead takes the goal.
    async fn leave(&self, cause: TeamHandoverCause, was_on: bool) -> Next {
        let handover = self.handover(cause, was_on);
        self.keep_note(&handover).await;
        Next::Switch(handover)
    }
}
